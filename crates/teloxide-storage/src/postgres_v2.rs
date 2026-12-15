//! PostgreSQL implementation of the Storage V2 contracts.
//!
//! Same versioning model as the SQLite backend: one row per scoped key,
//! `value IS NULL` is a tombstone, `version` is a per-key monotonic counter
//! that is never reset (ABA protection across delete→recreate). Conditional
//! operations are single statements; leases are guarded upserts whose
//! fencing counter never decreases.

use std::{sync::Arc, time::Duration};

use futures::future::BoxFuture;
use sqlx::{
    postgres::{PgPool, PgPoolOptions},
    Row as _,
};

use crate::v2::{
    checked_instant_deadline, deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome,
    InsertOutcome, KvStorage, Lease, LeaseStorage, Observed, ScopedKey, StorageError, TxState,
    Version, VersionedStorage,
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
        // Durable fencing allocator (audit hunt D6 residual): a
        // sequence whose nextval is non-transactional, so draws are
        // burned on rollback and unique across instances/processes
        // sharing this database. Seeded once at creation from the
        // leases table max so pre-sequence rows can never collide.
        sqlx::query(
            "DO $mig$ BEGIN IF to_regclass('teloxide_storage_v2_fencing_seq') IS NULL THEN CREATE \
             SEQUENCE teloxide_storage_v2_fencing_seq; PERFORM \
             setval('teloxide_storage_v2_fencing_seq', GREATEST((SELECT COALESCE(MAX(fencing), 0) \
             FROM teloxide_storage_v2_leases), 1)); END IF; END $mig$",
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
            // Validate representability before any write (audit B7-D02).
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            let now = now_unix_ms();
            // Audit hunt D6: draw fencing from the durable sequence
            // (non-transactional nextval): unique across instances
            // and burned even if this acquisition then fails.
            let fencing: i64 =
                sqlx::query_scalar("SELECT nextval('teloxide_storage_v2_fencing_seq')")
                    .fetch_one(&pool)
                    .await
                    .map_err(backend_err)?;
            let row = sqlx::query(
                "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT (scope, key) DO UPDATE SET fencing = \
                 EXCLUDED.fencing, deadline_unix_ms = EXCLUDED.deadline_unix_ms WHERE \
                 teloxide_storage_v2_leases.deadline_unix_ms <= $5 RETURNING fencing",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(fencing)
            .bind(deadline)
            .bind(now)
            .fetch_optional(&pool)
            .await
            .map_err(backend_err)?;
            let lease = row.map(|r| {
                let fencing: i64 = r.get(0);
                Lease::from_parts(key.clone(), fencing as u64, instant_deadline)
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
            let deadline = deadline_unix_ms(ttl)?;
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = $1 WHERE scope = $2 AND \
                 key = $3 AND fencing = $4 AND deadline_unix_ms > $5",
            )
            .bind(deadline)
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

/// Transaction scope for [`PostgresKvStorage`]: a native
/// `sqlx::Transaction` held in shared [`TxState`](crate::v2::TxState).
/// Dropping an unfinished transaction drops the sqlx transaction,
/// whose own Drop queues a rollback on the connection before it can
/// return to the pool (audit B7-D01/B7R-01); operations after
/// commit/rollback fail with a typed error instead of executing in
/// autocommit mode (audit B7-D03/F7).
pub struct PgTx {
    state: TxState<sqlx::Postgres>,
}

// See SqliteTx: owner drop closes admission for escaped futures (F8).
impl Drop for PgTx {
    fn drop(&mut self) {
        self.state.close();
    }
}

impl PostgresKvStorage {
    async fn begin_tx(&self) -> Result<PgTx, StorageError> {
        // `pool.begin()` runs `Transaction::begin` with open=true set
        // before BEGIN executes: failed or cancelled begins drop the
        // transaction, which queues a rollback on the connection
        // before pool reuse (audit B7-D01/B7R-01, review F1).
        let tx = self.pool.begin().await.map_err(backend_err)?;
        Ok(PgTx { state: TxState::new(tx) })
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
        Box::pin(async move {
            let tx = self.state.take().await?;
            tx.commit().await.map_err(backend_err)?;
            Ok(())
        })
    }

    fn rollback(self) -> BoxFuture<'static, Result<(), StorageError>> {
        Box::pin(async move {
            let tx = self.state.take().await?;
            tx.rollback().await.map_err(backend_err)?;
            Ok(())
        })
    }
}

impl KvStorage for PgTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: true, transactions: true }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let state = self.state.downgrade();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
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
        let state = self.state.downgrade();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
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
        let state = self.state.downgrade();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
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
        let state = self.state.downgrade();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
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
        let state = self.state.downgrade();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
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
        let state = self.state.downgrade();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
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
        let state = self.state.downgrade();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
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
        let state = self.state.downgrade();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            let now = now_unix_ms();
            // Audit hunt D6: draw fencing from the durable sequence.
            // nextval is non-transactional (gaps on rollback are
            // burned) and unique across instances/processes sharing
            // this database; executing it on the tx connection is
            // safe because the sequence state is not rolled back.
            let fencing: i64 =
                sqlx::query_scalar("SELECT nextval('teloxide_storage_v2_fencing_seq')")
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(backend_err)?;
            let row = sqlx::query(
                "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT (scope, key) DO UPDATE SET fencing = \
                 EXCLUDED.fencing, deadline_unix_ms = EXCLUDED.deadline_unix_ms WHERE \
                 teloxide_storage_v2_leases.deadline_unix_ms <= $5 RETURNING fencing",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(fencing)
            .bind(deadline)
            .bind(now)
            .fetch_optional(&mut **tx)
            .await
            .map_err(backend_err)?;
            let lease = row.map(|r| {
                let fencing: i64 = r.get(0);
                Lease::from_parts(key.clone(), fencing.max(0) as u64, instant_deadline)
            });
            Ok(lease)
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let state = self.state.downgrade();
        let lease = lease.clone();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let deadline = deadline_unix_ms(ttl)?;
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = $1 WHERE scope = $2 AND \
                 key = $3 AND fencing = $4 AND deadline_unix_ms > $5",
            )
            .bind(deadline)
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
        let state = self.state.downgrade();
        let lease = lease.clone();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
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
    async fn postgres_tx_rollback_never_reissues_fencing() {
        // Hunt D6 PG twin of the SQLite pin: a lease acquired inside a
        // rolled-back transaction must never have its fencing token
        // reissued to the next holder (the sequence draw is
        // non-transactional and database-global). Live-executed only
        // in CI, where the postgres service + CI_POSTGRES cfg are
        // provisioned; compile-verified locally.
        use crate::v2::{LeaseStorage as _, Transaction as _, TransactionalStorage as _};
        let storage = PostgresKvStorage::open(&test_url()).await.unwrap();
        let unique = format!("v2-txrollback-{}", std::process::id());
        let k = key(&unique, "job-rollback");

        let tx = storage.begin().await.unwrap();
        let rolled = tx
            .acquire(k.clone(), Duration::from_secs(30))
            .await
            .unwrap()
            .expect("tx acquire succeeds");
        tx.rollback().await.unwrap();

        let current = storage
            .acquire(k.clone(), Duration::from_secs(30))
            .await
            .unwrap()
            .expect("autocommit acquire after rollback");
        assert!(
            current.fencing_token() > rolled.fencing_token(),
            "fencing must strictly increase across rollback ({} vs {})",
            current.fencing_token(),
            rolled.fencing_token()
        );
        assert!(
            !storage.renew(&rolled, Duration::from_secs(30)).await.unwrap(),
            "stale rolled-back lease must not renew the new holder"
        );
        assert!(
            !storage.release(&rolled).await.unwrap(),
            "stale rolled-back lease must not release the new holder"
        );
        assert!(storage.renew(&current, Duration::from_secs(30)).await.unwrap());
        assert!(storage.release(&current).await.unwrap());

        // Cross-instance leg (external review REQUEST CHANGES): a
        // second opened instance on the same database must never
        // reissue the rolled-back token either — the sequence is
        // database-global, unlike the old per-instance counter.
        let other = PostgresKvStorage::open(&test_url()).await.unwrap();
        let later = other
            .acquire(k.clone(), Duration::from_secs(30))
            .await
            .unwrap()
            .expect("second instance acquires after release");
        assert!(
            later.fencing_token() > rolled.fencing_token(),
            "cross-instance fencing must strictly increase across rollback ({} vs {})",
            later.fencing_token(),
            rolled.fencing_token()
        );
        assert!(!other.renew(&rolled, Duration::from_secs(30)).await.unwrap());
        assert!(!other.release(&rolled).await.unwrap());
        assert!(other.release(&later).await.unwrap());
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
