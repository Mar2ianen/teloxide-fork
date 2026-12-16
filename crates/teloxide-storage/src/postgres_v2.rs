//! PostgreSQL implementation of the Storage V2 contracts.
//!
//! Same versioning model as the SQLite backend: one row per scoped key,
//! `value IS NULL` is a tombstone, `version` is a per-key monotonic counter
//! that is never reset (ABA protection across delete→recreate). Conditional
//! operations are single statements; leases are guarded upserts whose
//! fencing counter never decreases.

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
    Lease, LeaseStorage, Observed, ScopedKey, StorageError, Version, VersionedStorage,
};

/// PostgreSQL-backed V2 storage (KV + versioned CAS + leases).
pub struct PostgresKvStorage {
    pool: PgPool,
}

fn backend_err(err: sqlx::Error) -> StorageError {
    StorageError::Backend(Box::new(err))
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

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let pool = self.pool.clone();
        Box::pin(async move {
            let now = now_unix_ms();
            let deadline = deadline_unix_ms(now, ttl)?;
            let local_deadline = Instant::now()
                .checked_add(ttl)
                .ok_or(StorageError::Unsupported("lease ttl out of representable range"))?;
            let row = sqlx::query(
                "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms) \
                 VALUES ($1, $2, 1, $3) ON CONFLICT (scope, key) DO UPDATE SET fencing = \
                 teloxide_storage_v2_leases.fencing + 1, deadline_unix_ms = \
                 EXCLUDED.deadline_unix_ms WHERE teloxide_storage_v2_leases.deadline_unix_ms <= \
                 $4 RETURNING fencing",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(deadline)
            .bind(now)
            .fetch_optional(&pool)
            .await
            .map_err(backend_err)?;
            let lease = row.map(|r| {
                let fencing: i64 = r.get(0);
                Lease::from_parts(key.clone(), fencing as u64, local_deadline)
            });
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
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = $1 WHERE scope = $2 AND \
                 key = $3 AND fencing = $4 AND deadline_unix_ms > $5",
            )
            .bind(deadline_unix_ms(now_unix_ms(), ttl)?)
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(fencing as i64)
            .bind(now_unix_ms())
            .execute(&pool)
            .await
            .map_err(backend_err)?;
            Ok(updated.rows_affected() == 1)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let pool = self.pool.clone();
        let key = lease.key().clone();
        let fencing = lease.fencing_token();
        Box::pin(async move {
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0 WHERE scope = $1 AND \
                 key = $2 AND fencing = $3",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(fencing as i64)
            .execute(&pool)
            .await
            .map_err(backend_err)?;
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
                closing: AtomicBool::new(false),
                native: tokio::sync::Mutex::new(Some(native)),
            }),
        })
    }
}

impl crate::v2::TransactionalStorage for PostgresKvStorage {
    type Error = StorageError;
    type Tx = PgTx;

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
            let tx = state.native.lock().await.take().ok_or(FINISHED_TX)?;
            tx.commit().await.map_err(backend_err)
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
        Capabilities { versioned_cas: true, leases: true, transactions: true }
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
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            sqlx::query(
                "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE scope = \
                 $1 AND key = $2 AND value IS NOT NULL",
            )
            .bind(scope)
            .bind(raw_key)
            .execute(&mut **tx)
            .await
            .map_err(backend_err)?;
            Ok(())
        })
    }
}

impl VersionedStorage for PgTx {
    type Error = StorageError;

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
        let state = Arc::downgrade(&self.state);
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            // Bounded retry: a concurrent tombstone between the insert
            // attempt and the read-back is the only way the read-back can
            // still show absence; each retry re-runs the insert.
            for _ in 0..3 {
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
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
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
                .execute(&mut **tx)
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
            .fetch_optional(&mut **tx)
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
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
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
                .execute(&mut **tx)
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
            .fetch_optional(&mut **tx)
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

impl LeaseStorage for PgTx {
    type Error = StorageError;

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
            let now = now_unix_ms();
            let deadline = deadline_unix_ms(now, ttl)?;
            let local_deadline = Instant::now()
                .checked_add(ttl)
                .ok_or(StorageError::Unsupported("lease ttl out of representable range"))?;
            let row = sqlx::query(
                "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms) \
                 VALUES ($1, $2, 1, $3) ON CONFLICT (scope, key) DO UPDATE SET fencing = \
                 teloxide_storage_v2_leases.fencing + 1, deadline_unix_ms = \
                 EXCLUDED.deadline_unix_ms WHERE teloxide_storage_v2_leases.deadline_unix_ms <= \
                 $4 RETURNING fencing",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(deadline)
            .bind(now)
            .fetch_optional(&mut **tx)
            .await
            .map_err(backend_err)?;
            let lease = row.map(|r| {
                let fencing: i64 = r.get(0);
                Lease::from_parts(key.clone(), fencing.max(0) as u64, local_deadline)
            });
            Ok(lease)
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
