//! PostgreSQL implementation of the Storage V2 contracts.
//!
//! Same versioning model as the SQLite backend: one row per scoped key,
//! `value IS NULL` is a tombstone, `version` is a per-key monotonic counter
//! that is never reset (ABA protection across delete→recreate). Conditional
//! operations are single statements; leases are guarded upserts whose
//! fencing counter never decreases and is not reused after a rollback.
//! Stop pre-sequence lease writers before migrating: mixed writer versions
//! do not share the fencing allocator. PostgreSQL does not promise that
//! values observed before commit survive a server crash; external users
//! must not treat a token from an uncommitted transaction as durable.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use futures::future::BoxFuture;
use sqlx::{
    postgres::{PgPool, PgPoolOptions},
    Row as _,
};

use crate::v2::{
    deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome, InsertOutcome, KvStorage,
    Lease, LeaseStorage, Observed, ScopedKey, StorageError, TxVersions, Version, VersionedStorage,
};

/// PostgreSQL-backed V2 storage (KV + versioned CAS + leases).
pub struct PostgresKvStorage {
    pool: PgPool,
}

fn backend_err(err: sqlx::Error) -> StorageError {
    StorageError::Backend(Box::new(err))
}

// Use the two-int advisory namespace, separate from the schema's bigint lock.
// Hash collisions only serialize unrelated lease keys; they never share a row.
async fn lock_lease(db: &mut sqlx::PgConnection, key: &ScopedKey) -> Result<(), StorageError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext($2))")
        .bind(key.scope().as_str())
        .bind(key.key())
        .execute(db)
        .await
        .map_err(backend_err)?;
    Ok(())
}

async fn acquire_lease(
    db: &mut sqlx::PgConnection,
    key: ScopedKey,
    ttl: Duration,
) -> Result<Option<Lease>, StorageError> {
    // Reject invalid TTL before taking a lock in an explicit transaction.
    deadline_unix_ms(now_unix_ms(), ttl)?;
    lock_lease(db, &key).await?;
    let now = now_unix_ms();
    let deadline = deadline_unix_ms(now, ttl)?;
    let local_deadline = Instant::now()
        .checked_add(ttl)
        .ok_or(StorageError::Unsupported("lease ttl out of representable range"))?;
    // Separate statement after the lock: READ COMMITTED observes the preceding
    // owner even when this operation waited for the key's first insert.
    // At stronger configured isolation, PostgreSQL may abort an attempted
    // write on a stale snapshot; propagate its serialization error normally.
    let live: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM teloxide_storage_v2_leases WHERE scope = $1 AND key = $2 AND \
         deadline_unix_ms > $3)",
    )
    .bind(key.scope().as_str())
    .bind(key.key())
    .bind(now)
    .fetch_one(&mut *db)
    .await
    .map_err(backend_err)?;
    if live {
        return Ok(None);
    }
    let fencing: Option<i64> = sqlx::query_scalar(
        "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms)
         VALUES ($1, $2, nextval('teloxide_storage_v2_lease_fencing_v1'), $3)
         ON CONFLICT (scope, key) DO UPDATE SET fencing = EXCLUDED.fencing,
         deadline_unix_ms = EXCLUDED.deadline_unix_ms
         WHERE teloxide_storage_v2_leases.deadline_unix_ms <= $4
           AND teloxide_storage_v2_leases.fencing < EXCLUDED.fencing
         RETURNING fencing",
    )
    .bind(key.scope().as_str())
    .bind(key.key())
    .bind(deadline)
    .bind(now)
    .fetch_optional(db)
    .await
    .map_err(backend_err)?;
    // nextval is not reverted by transaction rollback.
    Ok(fencing.map(|fencing| Lease::from_parts(key, fencing as u64, local_deadline)))
}

impl PostgresKvStorage {
    /// Connects to the database at `database_url` and installs the V2 tables
    /// in one transaction.
    pub async fn open(database_url: &str) -> Result<Arc<Self>, StorageError> {
        let pool = PgPoolOptions::new().connect(database_url).await.map_err(backend_err)?;
        let mut migration = pool.begin().await.map_err(backend_err)?;
        // Serialize schema installation across concurrent open() calls:
        // two transactions racing CREATE TABLE IF NOT EXISTS can both pass
        // the existence check and one dies on pg_type_typname_nsp_index
        // (23505). The transaction-scoped advisory lock makes the second
        // migrator wait, then observe the finished schema.
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtext('teloxide-storage-v2-schema-v1')::bigint)",
        )
        .execute(&mut *migration)
        .await
        .map_err(backend_err)?;
        sqlx::query(
            "
CREATE TABLE IF NOT EXISTS teloxide_storage_v2 (
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    value BYTEA NULL,
    version BIGINT NOT NULL,
    PRIMARY KEY (scope, key)
);
        ",
        )
        .execute(&mut *migration)
        .await
        .map_err(backend_err)?;
        sqlx::query(
            "
CREATE TABLE IF NOT EXISTS teloxide_storage_v2_leases (
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    fencing BIGINT NOT NULL,
    deadline_unix_ms BIGINT NOT NULL,
    PRIMARY KEY (scope, key)
);
        ",
        )
        .execute(&mut *migration)
        .await
        .map_err(backend_err)?;
        // A one-time upgrade. Seed above all existing committed leases
        // without ever resetting a previously installed sequence on reopen.
        let installed: bool = sqlx::query_scalar(
            "SELECT to_regclass('teloxide_storage_v2_lease_fencing_v1') IS NOT NULL",
        )
        .fetch_one(&mut *migration)
        .await
        .map_err(backend_err)?;
        if !installed {
            sqlx::query("LOCK TABLE teloxide_storage_v2_leases IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *migration)
                .await
                .map_err(backend_err)?;
            sqlx::query(
                "CREATE SEQUENCE teloxide_storage_v2_lease_fencing_v1 AS BIGINT CACHE 1 NO CYCLE",
            )
            .execute(&mut *migration)
            .await
            .map_err(backend_err)?;
            sqlx::query(
                "SELECT setval('teloxide_storage_v2_lease_fencing_v1', MAX(fencing), true)
                 FROM teloxide_storage_v2_leases HAVING MAX(fencing) >= 1",
            )
            .execute(&mut *migration)
            .await
            .map_err(backend_err)?;
        }
        migration.commit().await.map_err(backend_err)?;
        Ok(Arc::new(Self { pool }))
    }
}

impl KvStorage for PostgresKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: true, transactions: true }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let pool = self.pool.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let row =
                sqlx::query("SELECT value FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2")
                    .bind(scope)
                    .bind(raw_key)
                    .fetch_optional(&pool)
                    .await
                    .map_err(backend_err)?;
            Ok(row.and_then(|r| r.get::<Option<Vec<u8>>, _>(0)))
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let pool = self.pool.clone();
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES ($1, $2, $3, \
                 1) ON CONFLICT (scope, key) DO UPDATE SET value = EXCLUDED.value, version = \
                 teloxide_storage_v2.version + 1",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(value)
            .execute(&pool)
            .await
            .map_err(backend_err)?;
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let pool = self.pool.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            // Tombstone transition only from present state; removing an
            // absent key is a no-op (matches the InMem backend).
            sqlx::query(
                "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE scope = \
                 $1 AND key = $2 AND value IS NOT NULL",
            )
            .bind(scope)
            .bind(raw_key)
            .execute(&pool)
            .await
            .map_err(backend_err)?;
            Ok(())
        })
    }
}

impl VersionedStorage for PostgresKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let pool = self.pool.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2",
            )
            .bind(&scope)
            .bind(&raw_key)
            .fetch_optional(&pool)
            .await
            .map_err(backend_err)?;
            let observed = match row {
                Some(r) => {
                    let version: i64 = r.get(1);
                    match r.get::<Option<Vec<u8>>, _>(0) {
                        Some(value) => Observed::Present {
                            value,
                            version: Version::new(0, key_owned.clone(), version.max(0) as u64),
                        },
                        None => Observed::Absent {
                            version: Version::new(0, key_owned.clone(), version.max(0) as u64),
                        },
                    }
                }
                None => Observed::Absent { version: Version::new(0, key_owned, 0) },
            };
            Ok(observed)
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let pool = self.pool.clone();
        Box::pin(async move {
            for _ in 0..4 {
                let inserted = sqlx::query(
                    "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES ($1, $2, \
                     $3, 1) ON CONFLICT (scope, key) DO UPDATE SET value = EXCLUDED.value, \
                     version = teloxide_storage_v2.version + 1 WHERE teloxide_storage_v2.value IS \
                     NULL RETURNING version",
                )
                .bind(key.scope().as_str())
                .bind(key.key())
                .bind(&value)
                .fetch_optional(&pool)
                .await
                .map_err(backend_err)?;
                if inserted.is_some() {
                    return Ok(InsertOutcome::Inserted);
                }
                let row = sqlx::query(
                    "SELECT value, version FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2",
                )
                .bind(key.scope().as_str())
                .bind(key.key())
                .fetch_optional(&pool)
                .await
                .map_err(backend_err)?;
                if let Some(r) = row {
                    if let Some(existing) = r.get::<Option<Vec<u8>>, _>(0) {
                        let version: i64 = r.get(1);
                        return Ok(InsertOutcome::Existing {
                            value: existing,
                            version: Version::new(0, key.clone(), version.max(0) as u64),
                        });
                    }
                }
            }
            Err(StorageError::VersionConflict)
        })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let pool = self.pool.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let expected_version =
                expected.counter_for(0, &key_owned).and_then(|c| i64::try_from(c).ok());
            let updated_rows = match expected_version {
                Some(expected_version) => sqlx::query(
                    "UPDATE teloxide_storage_v2 SET value = $1, version = version + 1 WHERE scope \
                     = $2 AND key = $3 AND version = $4 AND value IS NOT NULL",
                )
                .bind(&value)
                .bind(&scope)
                .bind(&raw_key)
                .bind(expected_version)
                .execute(&pool)
                .await
                .map_err(backend_err)?
                .rows_affected(),
                None => 0,
            };
            if updated_rows == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            let row = sqlx::query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2",
            )
            .bind(&scope)
            .bind(&raw_key)
            .fetch_optional(&pool)
            .await
            .map_err(backend_err)?;
            let current = row.and_then(|r| {
                r.get::<Option<Vec<u8>>, _>(0).map(|value| {
                    (value, Version::new(0, key_owned.clone(), r.get::<i64, _>(1).max(0) as u64))
                })
            });
            Ok(ConditionalOutcome::Changed { current })
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let pool = self.pool.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let expected_version =
                expected.counter_for(0, &key_owned).and_then(|c| i64::try_from(c).ok());
            let updated_rows = match expected_version {
                Some(expected_version) => sqlx::query(
                    "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE \
                     scope = $1 AND key = $2 AND version = $3 AND value IS NOT NULL",
                )
                .bind(&scope)
                .bind(&raw_key)
                .bind(expected_version)
                .execute(&pool)
                .await
                .map_err(backend_err)?
                .rows_affected(),
                None => 0,
            };
            if updated_rows == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            let row = sqlx::query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2",
            )
            .bind(&scope)
            .bind(&raw_key)
            .fetch_optional(&pool)
            .await
            .map_err(backend_err)?;
            let current = row.and_then(|r| {
                r.get::<Option<Vec<u8>>, _>(0).map(|value| {
                    (value, Version::new(0, key_owned.clone(), r.get::<i64, _>(1).max(0) as u64))
                })
            });
            Ok(ConditionalOutcome::Changed { current })
        })
    }
}

impl LeaseStorage for PostgresKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let pool = self.pool.clone();
        Box::pin(async move {
            let mut tx = pool.begin().await.map_err(backend_err)?;
            let lease = acquire_lease(&mut tx, key, ttl).await?;
            tx.commit().await.map_err(backend_err)?;
            Ok(lease)
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let pool = self.pool.clone();
        let key = lease.key().clone();
        let fencing = lease.fencing_token();
        Box::pin(async move {
            let mut tx = pool.begin().await.map_err(backend_err)?;
            lock_lease(&mut tx, &key).await?;
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = $1 WHERE scope = $2 AND \
                 key = $3 AND fencing = $4 AND deadline_unix_ms > $5",
            )
            .bind(deadline_unix_ms(now_unix_ms(), ttl)?)
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(fencing as i64)
            .bind(now_unix_ms())
            .execute(&mut *tx)
            .await
            .map_err(backend_err)?;
            tx.commit().await.map_err(backend_err)?;
            Ok(updated.rows_affected() == 1)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let pool = self.pool.clone();
        let key = lease.key().clone();
        let fencing = lease.fencing_token();
        Box::pin(async move {
            let mut tx = pool.begin().await.map_err(backend_err)?;
            lock_lease(&mut tx, &key).await?;
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0 WHERE scope = $1 AND \
                 key = $2 AND fencing = $3",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(fencing as i64)
            .execute(&mut *tx)
            .await
            .map_err(backend_err)?;
            tx.commit().await.map_err(backend_err)?;
            Ok(updated.rows_affected() == 1)
        })
    }
}

/// Transaction scope for [`PostgresKvStorage`]: one pooled connection held
/// under an open PostgreSQL transaction (default read-committed isolation).
pub struct PgTx {
    state: Arc<PgTxState>,
}

type NativePgTx = sqlx::Transaction<'static, sqlx::Postgres>;

struct PgTxState {
    versions: TxVersions,
    closing: AtomicBool,
    native: tokio::sync::Mutex<Option<NativePgTx>>,
}

const FINISHED_TX: StorageError = StorageError::Unsupported("transaction already finished");

impl PgTxState {
    async fn lock_active(
        &self,
    ) -> Result<tokio::sync::MutexGuard<'_, Option<NativePgTx>>, StorageError> {
        if self.closing.load(Ordering::Acquire) {
            return Err(FINISHED_TX);
        }
        let guard = self.native.lock().await;
        if self.closing.load(Ordering::Acquire) || guard.is_none() {
            return Err(FINISHED_TX);
        }
        Ok(guard)
    }
}

impl Drop for PgTx {
    fn drop(&mut self) {
        self.state.closing.store(true, Ordering::Release);
    }
}

impl PostgresKvStorage {
    async fn begin_tx(&self) -> Result<PgTx, StorageError> {
        // Use the driver's transaction depth and rollback guard instead of a
        // raw BEGIN, so a cancelled begin or a dropped owner cannot leave a
        // transaction open for the next borrower of this pool connection.
        let native = self.pool.begin().await.map_err(backend_err)?;
        Ok(PgTx {
            state: Arc::new(PgTxState {
                versions: TxVersions::default(),
                closing: AtomicBool::new(false),
                native: tokio::sync::Mutex::new(Some(native)),
            }),
        })
    }
}

impl crate::v2::TransactionalStorage for PostgresKvStorage {
    type Error = StorageError;
    type Tx = PgTx;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn begin(&self) -> BoxFuture<'static, Result<PgTx, StorageError>> {
        let pool = self.pool.clone();
        Box::pin(async move {
            let storage = PostgresKvStorage { pool };
            storage.begin_tx().await
        })
    }
}

impl crate::v2::Transaction for PgTx {
    type Error = StorageError;

    fn commit(self) -> BoxFuture<'static, Result<(), StorageError>> {
        let state = Arc::clone(&self.state);
        drop(self);
        Box::pin(async move {
            let mut tx = state.native.lock().await.take().ok_or(FINISHED_TX)?;
            if state.versions.has_live_provisional_version() {
                // In PostgreSQL, COMMIT of an already-aborted transaction
                // replies with a successful ROLLBACK command tag. SQLx's
                // transaction API does not expose that tag. A real statement
                // detects this prior abort; it does not confirm the commit.
                // Admission is closed, so no peer can run a statement before
                // the native, cancellation-safe commit below.
                sqlx::query("SELECT 1").execute(&mut *tx).await.map_err(backend_err)?;
            }
            tx.commit().await.map_err(backend_err)?;
            state.versions.mark_committed();
            Ok(())
        })
    }

    fn rollback(self) -> BoxFuture<'static, Result<(), StorageError>> {
        let state = Arc::clone(&self.state);
        drop(self);
        Box::pin(async move {
            let tx = state.native.lock().await.take().ok_or(FINISHED_TX)?;
            tx.rollback().await.map_err(backend_err)
        })
    }
}

impl KvStorage for PgTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: true, transactions: false }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let row =
                sqlx::query("SELECT value FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2")
                    .bind(scope)
                    .bind(raw_key)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(backend_err)?;
            Ok(row.and_then(|r| r.get::<Option<Vec<u8>>, _>(0)))
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let state = Arc::downgrade(&self.state);
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            state.versions.note_write(&key);
            sqlx::query(
                "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES ($1, $2, $3, \
                 1) ON CONFLICT (scope, key) DO UPDATE SET value = EXCLUDED.value, version = \
                 teloxide_storage_v2.version + 1",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(value)
            .execute(&mut **tx)
            .await
            .map_err(backend_err)?;
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key = key.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let newly_registered = state.versions.note_write(&key);
            let removed = sqlx::query(
                "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE scope = \
                 $1 AND key = $2 AND value IS NOT NULL",
            )
            .bind(scope)
            .bind(raw_key)
            .execute(&mut **tx)
            .await
            .map_err(backend_err)?
            .rows_affected();
            if removed == 0 {
                state.versions.clear_no_write(&key, newly_registered);
            }
            Ok(())
        })
    }
}

impl VersionedStorage for PgTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let row = sqlx::query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2",
            )
            .bind(&scope)
            .bind(&raw_key)
            .fetch_optional(&mut **tx)
            .await
            .map_err(backend_err)?;
            let observed = match row {
                Some(r) => {
                    let version: i64 = r.get(1);
                    match r.get::<Option<Vec<u8>>, _>(0) {
                        Some(value) => Observed::Present {
                            value,
                            version: state.versions.issue(
                                0,
                                key_owned.clone(),
                                version.max(0) as u64,
                            ),
                        },
                        None => Observed::Absent {
                            version: state.versions.issue(
                                0,
                                key_owned.clone(),
                                version.max(0) as u64,
                            ),
                        },
                    }
                }
                None => Observed::Absent { version: state.versions.issue(0, key_owned, 0) },
            };
            Ok(observed)
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let state = Arc::downgrade(&self.state);
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            // Bounded retry: a concurrent tombstone between the insert
            // attempt and the read-back is the only way the read-back can
            // still show absence; each retry re-runs the insert.
            for _ in 0..3 {
                let newly_registered = state.versions.note_write(&key);
                let inserted = sqlx::query(
                    "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES ($1, $2, \
                     $3, 1) ON CONFLICT (scope, key) DO UPDATE SET value = EXCLUDED.value, \
                     version = teloxide_storage_v2.version + 1 WHERE teloxide_storage_v2.value IS \
                     NULL RETURNING version",
                )
                .bind(key.scope().as_str())
                .bind(key.key())
                .bind(&value)
                .fetch_optional(&mut **tx)
                .await
                .map_err(backend_err)?;
                if inserted.is_some() {
                    return Ok(InsertOutcome::Inserted);
                }
                state.versions.clear_no_write(&key, newly_registered);
                let row = sqlx::query(
                    "SELECT value, version FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2",
                )
                .bind(key.scope().as_str())
                .bind(key.key())
                .fetch_optional(&mut **tx)
                .await
                .map_err(backend_err)?;
                if let Some(r) = row {
                    if let Some(existing) = r.get::<Option<Vec<u8>>, _>(0) {
                        let version: i64 = r.get(1);
                        return Ok(InsertOutcome::Existing {
                            value: existing,
                            version: state.versions.issue(0, key.clone(), version.max(0) as u64),
                        });
                    }
                }
            }
            Err(StorageError::VersionConflict)
        })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let expected_version = expected
                .counter_for_tx(0, &key_owned, Some(&state.versions))
                .and_then(|c| i64::try_from(c).ok());
            let newly_registered =
                expected_version.is_some() && state.versions.note_write(&key_owned);
            let updated_rows = match expected_version {
                Some(expected_version) => sqlx::query(
                    "UPDATE teloxide_storage_v2 SET value = $1, version = version + 1 WHERE scope \
                     = $2 AND key = $3 AND version = $4 AND value IS NOT NULL",
                )
                .bind(&value)
                .bind(&scope)
                .bind(&raw_key)
                .bind(expected_version)
                .execute(&mut **tx)
                .await
                .map_err(backend_err)?
                .rows_affected(),
                None => 0,
            };
            if updated_rows == 0 {
                state.versions.clear_no_write(&key_owned, newly_registered);
            }
            if updated_rows == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            let row = sqlx::query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2",
            )
            .bind(&scope)
            .bind(&raw_key)
            .fetch_optional(&mut **tx)
            .await
            .map_err(backend_err)?;
            let current = row.and_then(|r| {
                r.get::<Option<Vec<u8>>, _>(0).map(|value| {
                    (
                        value,
                        state.versions.issue(
                            0,
                            key_owned.clone(),
                            r.get::<i64, _>(1).max(0) as u64,
                        ),
                    )
                })
            });
            Ok(ConditionalOutcome::Changed { current })
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let expected_version = expected
                .counter_for_tx(0, &key_owned, Some(&state.versions))
                .and_then(|c| i64::try_from(c).ok());
            let newly_registered =
                expected_version.is_some() && state.versions.note_write(&key_owned);
            let updated_rows = match expected_version {
                Some(expected_version) => sqlx::query(
                    "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE \
                     scope = $1 AND key = $2 AND version = $3 AND value IS NOT NULL",
                )
                .bind(&scope)
                .bind(&raw_key)
                .bind(expected_version)
                .execute(&mut **tx)
                .await
                .map_err(backend_err)?
                .rows_affected(),
                None => 0,
            };
            if updated_rows == 0 {
                state.versions.clear_no_write(&key_owned, newly_registered);
            }
            if updated_rows == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            let row = sqlx::query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = $1 AND key = $2",
            )
            .bind(&scope)
            .bind(&raw_key)
            .fetch_optional(&mut **tx)
            .await
            .map_err(backend_err)?;
            let current = row.and_then(|r| {
                r.get::<Option<Vec<u8>>, _>(0).map(|value| {
                    (
                        value,
                        state.versions.issue(
                            0,
                            key_owned.clone(),
                            r.get::<i64, _>(1).max(0) as u64,
                        ),
                    )
                })
            });
            Ok(ConditionalOutcome::Changed { current })
        })
    }
}

impl LeaseStorage for PgTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let state = Arc::downgrade(&self.state);
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            acquire_lease(tx, key, ttl).await
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let state = Arc::downgrade(&self.state);
        let lease = lease.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            lock_lease(tx, lease.key()).await?;
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = $1 WHERE scope = $2 AND \
                 key = $3 AND fencing = $4 AND deadline_unix_ms > $5",
            )
            .bind(deadline_unix_ms(now_unix_ms(), ttl)?)
            .bind(lease.key().scope().as_str())
            .bind(lease.key().key())
            .bind(lease.fencing_token() as i64)
            .bind(now_unix_ms())
            .execute(&mut **tx)
            .await
            .map_err(backend_err)?;
            Ok(updated.rows_affected() == 1)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let state = Arc::downgrade(&self.state);
        let lease = lease.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            lock_lease(tx, lease.key()).await?;
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0 WHERE scope = $1 AND \
                 key = $2 AND fencing = $3",
            )
            .bind(lease.key().scope().as_str())
            .bind(lease.key().key())
            .bind(lease.fencing_token() as i64)
            .execute(&mut **tx)
            .await
            .map_err(backend_err)?;
            Ok(updated.rows_affected() == 1)
        })
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn cas_rejects_aborted_transaction_versions() {
        let storage = PostgresKvStorage::open(&test_url()).await.unwrap();
        // Keep this test isolated from other native suites on the same DB.
        let scope =
            Scope::new(&format!("v2-tx-cas-{}-{}", std::process::id(), now_unix_ms())).unwrap();
        crate::v2::transaction_version_contract(&*storage, &scope).await;
    }

    use super::*;
    use crate::v2::Scope;

    fn key(scope: &str, key: &str) -> ScopedKey {
        ScopedKey::new(Scope::new(scope).unwrap(), key).unwrap()
    }

    fn test_url() -> String {
        std::env::var("TELOXIDE_STORAGE_TEST_POSTGRES_URL").unwrap_or_else(|_| {
            "postgres://teloxide:rewrite_it_in_rust@localhost:5432/test_postgres_json".to_owned()
        })
    }

    #[tokio::test]
    async fn postgres_capability_views_match_without_connecting() {
        let pool = PgPoolOptions::new().connect_lazy("postgres://127.0.0.1:1/unused").unwrap();
        let storage = PostgresKvStorage { pool };
        crate::v2::capability_contract::assert_all_backend_views(&storage, true);
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_tx_capability_views_match() {
        use crate::v2::{capability_contract, Transaction, TransactionalStorage};

        let storage = PostgresKvStorage::open(&test_url()).await.unwrap();
        let tx = storage.begin().await.unwrap();
        capability_contract::assert_transaction_views(&tx, true);
        tx.rollback().await.unwrap();
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_lease_sequence_seeds_legacy_rows_only_once() {
        let url = test_url();
        let pool = PgPoolOptions::new().connect(&url).await.unwrap();
        // Disposable schema, so other postgres tests can run concurrently.
        let schema = "teloxide_v2_fencing_legacy_fixture";
        sqlx::query("CREATE SCHEMA teloxide_v2_fencing_legacy_fixture")
            .execute(&pool)
            .await
            .unwrap();
        let sep = if url.contains('?') { '&' } else { '?' };
        let isolated = format!("{url}{sep}options=-csearch_path%3D{schema}");
        let legacy = PgPoolOptions::new().connect(&isolated).await.unwrap();
        sqlx::query(
            "CREATE TABLE teloxide_storage_v2_leases (scope TEXT NOT NULL, key TEXT NOT NULL,
             fencing BIGINT NOT NULL, deadline_unix_ms BIGINT NOT NULL, PRIMARY KEY (scope, key))",
        )
        .execute(&legacy)
        .await
        .unwrap();
        sqlx::query("INSERT INTO teloxide_storage_v2_leases VALUES ('scope', 'chat', 1000000, 0)")
            .execute(&legacy)
            .await
            .unwrap();
        let storage = PostgresKvStorage::open(&isolated).await.unwrap();
        let ttl = Duration::from_secs(60);
        let first = storage.acquire(key("scope", "chat"), ttl).await.unwrap().unwrap();
        assert_eq!(first.fencing_token(), 1_000_001);
        assert!(storage.release(&first).await.unwrap());
        use crate::v2::{Transaction, TransactionalStorage};
        let tx = storage.begin().await.unwrap();
        let rolled_back = tx.acquire(key("scope", "chat"), ttl).await.unwrap().unwrap();
        tx.rollback().await.unwrap();

        let reopened = PostgresKvStorage::open(&isolated).await.unwrap();
        let next = reopened.acquire(key("scope", "chat"), ttl).await.unwrap().unwrap();
        assert!(next.fencing_token() > rolled_back.fencing_token());
        reopened.pool.close().await;
        storage.pool.close().await;
        legacy.close().await;
        sqlx::query("DROP SCHEMA teloxide_v2_fencing_legacy_fixture CASCADE")
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_lease_rollback_never_reissues_tokens_with_one_connection() {
        use crate::v2::{Transaction, TransactionalStorage};
        let url = test_url();
        PostgresKvStorage::open(&url).await.unwrap().pool.close().await;
        let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        let storage = PostgresKvStorage { pool };
        let ttl = Duration::from_secs(60);
        let k = key(&format!("v2-one-fence-{}", std::process::id()), "chat");
        tokio::time::timeout(Duration::from_secs(10), async {
            let tx = storage.begin().await.unwrap();
            let first = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
            assert!(tx.acquire(k.clone(), ttl).await.unwrap().is_none());
            tx.rollback().await.unwrap();

            let second = storage.acquire(k.clone(), ttl).await.unwrap().unwrap();
            assert!(second.fencing_token() > first.fencing_token());
            let tx = storage.begin().await.unwrap();
            assert!(tx.acquire(k.clone(), ttl).await.unwrap().is_none());
            assert!(tx.release(&second).await.unwrap());
            let third = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
            assert!(third.fencing_token() > second.fencing_token());
            tx.rollback().await.unwrap();

            assert!(storage.release(&second).await.unwrap());
            let fourth = storage.acquire(k, ttl).await.unwrap().unwrap();
            assert!(fourth.fencing_token() > third.fencing_token());
        })
        .await
        .expect("one pool connection must suffice for all lease operations");
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_first_lease_insert_serializes_across_connections() {
        use crate::v2::{Transaction, TransactionalStorage};
        let storage = PostgresKvStorage::open(&test_url()).await.unwrap();
        let ttl = Duration::from_secs(60);
        for commit in [false, true] {
            let k = key(&format!("v2-race-fence-{}-{commit}", std::process::id()), "chat");
            let tx = storage.begin().await.unwrap();
            let first = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
            let mut next = Box::pin(storage.acquire(k, ttl));
            assert!(futures::poll!(&mut next).is_pending());
            if commit {
                tx.commit().await.unwrap();
            } else {
                tx.rollback().await.unwrap();
            }
            let next = tokio::time::timeout(Duration::from_secs(10), next).await.unwrap().unwrap();
            if commit {
                assert!(next.is_none());
            } else {
                assert!(next.unwrap().fencing_token() > first.fencing_token());
            }
        }
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_aborted_native_transaction_never_publishes_provisional_version() {
        use crate::v2::{Transaction, TransactionalStorage};

        let storage = PostgresKvStorage::open(&test_url()).await.unwrap();
        let unique = format!("v2-aborted-cas-{}-{}", std::process::id(), now_unix_ms());
        let k = key(&unique, "draft");
        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"draft".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = tx.observe(&k).await.unwrap() else {
            panic!("expected draft");
        };

        // A regular type conversion error leaves PostgreSQL's native
        // transaction aborted until rollback, even after the statement ends.
        {
            let mut guard = tx.state.lock_active().await.unwrap();
            let native = guard.as_mut().unwrap();
            let err = sqlx::query("SELECT CAST($1 AS INTEGER)")
                .bind("not-an-integer")
                .execute(&mut **native)
                .await
                .unwrap_err();
            assert_eq!(err.as_database_error().unwrap().code().as_deref(), Some("22P02"));
        }

        let StorageError::Backend(err) = tx.commit().await.unwrap_err() else {
            panic!("expected native aborted-transaction error");
        };
        let sqlx = err.downcast_ref::<sqlx::Error>().unwrap();
        assert_eq!(sqlx.as_database_error().unwrap().code().as_deref(), Some("25P02"));
        storage.put(k.clone(), b"winner".to_vec()).await.unwrap();
        let Observed::Present { version: current, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected winner");
        };
        assert_eq!(version.counter(), current.counter());
        assert!(matches!(
            storage.replace_if_version(&k, version.clone(), b"wrong".to_vec()).await.unwrap(),
            ConditionalOutcome::Changed { .. }
        ));
        assert!(matches!(
            storage.remove_if_version(&k, version).await.unwrap(),
            ConditionalOutcome::Changed { .. }
        ));
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"winner".as_slice()));
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_tx_commit_and_rollback() {
        use crate::v2::{Transaction, TransactionalStorage};
        let storage = PostgresKvStorage::open(&test_url()).await.unwrap();
        let unique = format!("v2-tx-{}", std::process::id());
        let k = key(&unique, "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"in-tx".to_vec()).await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        tx.rollback().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"committed".to_vec()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"committed".as_slice()));
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_tx_pool_reuse_does_not_wait_for_unpolled_operations() {
        use crate::v2::{Transaction, TransactionalStorage};
        let url = test_url();
        let migration = PostgresKvStorage::open(&url).await.unwrap();
        migration.pool.close().await;
        let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        let storage = PostgresKvStorage { pool };
        let key = key(&format!("v2-tx-pool-{}", std::process::id()), "chat-1");
        storage.put(key.clone(), b"base".to_vec()).await.unwrap();

        for finish in ["drop", "rollback", "commit", "cancel-commit"] {
            let tx = storage.begin().await.unwrap();
            tx.put(key.clone(), finish.as_bytes().to_vec()).await.unwrap();
            let late_get = tx.get(&key);
            let late_put = tx.put(key.clone(), b"unexpected".to_vec());
            let late_observe = tx.observe(&key);
            match finish {
                "drop" => drop(tx),
                "rollback" => tx.rollback().await.unwrap(),
                "commit" => tx.commit().await.unwrap(),
                "cancel-commit" => drop(tx.commit()),
                _ => unreachable!(),
            }

            // Borrow the single connection before polling the escaped
            // operations: neither a leaked owner nor an open transaction
            // may affect the next borrower.
            let next = tokio::time::timeout(Duration::from_secs(3), storage.begin())
                .await
                .expect("the first transaction returned the pool's only connection")
                .unwrap();
            let expected = if matches!(finish, "commit" | "cancel-commit") {
                b"commit".as_slice()
            } else {
                b"base".as_slice()
            };
            assert_eq!(next.get(&key).await.unwrap().as_deref(), Some(expected), "{finish}");
            assert!(matches!(late_get.await, Err(StorageError::Unsupported(_))));
            assert!(matches!(late_put.await, Err(StorageError::Unsupported(_))));
            assert!(matches!(late_observe.await, Err(StorageError::Unsupported(_))));
            next.rollback().await.unwrap();
        }

        storage.pool.close().await;
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_suspended_operation_is_rejected_after_transaction_closes() {
        use crate::v2::{Transaction, TransactionalStorage};
        let url = test_url();
        let initial = PostgresKvStorage::open(&url).await.unwrap();
        initial.pool.close().await;
        let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        let storage = PostgresKvStorage { pool };
        let key = key(&format!("v2-tx-admission-{}", std::process::id()), "chat-1");
        storage.put(key.clone(), b"base".to_vec()).await.unwrap();

        for commit in [false, true] {
            let tx = storage.begin().await.unwrap();
            tx.put(key.clone(), b"owner".to_vec()).await.unwrap();

            // Hold the admission gate outside the transaction owner. The
            // operation has been polled, but has not started its SQL write.
            let state = Arc::clone(&tx.state);
            let held = state.native.lock().await;
            let mut pending = tx.put(key.clone(), b"late".to_vec());
            assert!(futures::poll!(&mut pending).is_pending());

            let finish = if commit {
                Some(tx.commit())
            } else {
                drop(tx);
                None
            };
            drop(held);
            drop(state);

            // An already-polled waiter must not acquire access after owner
            // drop or once a (still unpolled) commit has closed admission.
            assert!(matches!(pending.await, Err(StorageError::Unsupported(_))));
            if let Some(finish) = finish {
                finish.await.unwrap();
            }

            let next = tokio::time::timeout(Duration::from_secs(3), storage.begin())
                .await
                .expect("the next transaction must recover the pool's only connection")
                .unwrap();
            let expected = if commit { b"owner".as_slice() } else { b"base".as_slice() };
            assert_eq!(next.get(&key).await.unwrap().as_deref(), Some(expected));
            next.rollback().await.unwrap();
        }

        storage.pool.close().await;
    }

    #[tokio::test]
    #[cfg_attr(not(CI_POSTGRES), ignore)]
    async fn postgres_v2_contract() {
        let storage = PostgresKvStorage::open(&test_url()).await.unwrap();
        let unique = format!("v2-contract-{}", std::process::id());
        let k = key(&unique, "chat-1");

        let first = storage.insert_if_absent(k.clone(), b"a".to_vec()).await.unwrap();
        assert!(matches!(first, InsertOutcome::Inserted));
        let second = storage.insert_if_absent(k.clone(), b"b".to_vec()).await.unwrap();
        match second {
            InsertOutcome::Existing { value, .. } => assert_eq!(value, b"a"),
            InsertOutcome::Inserted => panic!("second insert must not win"),
        }

        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        storage.remove(&k).await.unwrap();
        storage.put(k.clone(), b"same".to_vec()).await.unwrap();
        let outcome = storage.replace_if_version(&k, version, b"stale".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Changed { .. }));

        let lease_key = key(&unique, "job-1");
        let first =
            storage.acquire(lease_key.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(storage
            .acquire(lease_key.clone(), Duration::from_secs(5))
            .await
            .unwrap()
            .is_none());
        assert!(storage.release(&first).await.unwrap());
    }
}
