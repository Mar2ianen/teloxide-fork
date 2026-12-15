//! SQLite implementation of the Storage V2 contracts.
//!
//! Versioning model: one row per scoped key; `value IS NULL` is a tombstone
//! and `version` is a per-key monotonic counter that is never reset, which
//! gives ABA protection across delete→recreate (same principle as the
//! dialogue generation table). All conditional operations are single
//! statements, so they are atomic across connections of the pool; SQLite's
//! single-writer lock serializes competing writers.

use std::{path::Path, sync::Arc, time::Duration};

use futures::future::BoxFuture;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePool},
    Row as _,
};

use crate::{
    sqlite_path_policy::{classify_sqlite_path, SqlitePathKind},
    v2::{
        checked_instant_deadline, deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome,
        InsertOutcome, KvStorage, Lease, LeaseStorage, Observed, ScopedKey, StorageError, TxState,
        Version, VersionedStorage,
    },
};

fn backend_err(err: sqlx::Error) -> StorageError {
    StorageError::Backend(Box::new(err))
}

/// SQLite-backed V2 storage (KV + versioned CAS + leases).
pub struct SqliteKvStorage {
    pool: SqlitePool,
    /// Durable fencing allocator (audit hunt D6 residual): a
    /// separate database (sibling `<path>.fencing` file, or a private
    /// memory DB for `:memory:`) whose single-row counter is bumped
    /// in autocommit for every lease draw. Draws therefore survive
    /// transaction rollback AND are unique across independent opens
    /// of the same database — a per-instance `AtomicU64` could do
    /// neither. The allocator lives in its own file because an
    /// in-tx draw on the main database would block on the
    /// transaction's own write lock.
    allocator_pool: SqlitePool,
}

/// Draws the next fencing token from the durable allocator.
/// Tokens are burned even if the lease acquisition that follows
/// fails or its transaction rolls back; at `i64::MAX` the UPDATE
/// overflows and errors instead of silently wrapping/reusing.
async fn draw_fencing(pool: &SqlitePool) -> Result<i64, StorageError> {
    sqlx::query_scalar(
        "INSERT INTO teloxide_storage_v2_fencing_allocator (id, fencing) VALUES (1, 1) ON \
         CONFLICT(id) DO UPDATE SET fencing = fencing + 1 RETURNING fencing",
    )
    .fetch_one(pool)
    .await
    .map_err(backend_err)
}

impl SqliteKvStorage {
    /// Opens or creates a database at a filesystem path (same path policy
    /// as [`crate::SqliteStorage::open`], including `":memory:"`).
    pub async fn open(path: &str) -> Result<Arc<Self>, StorageError> {
        let kind = classify_sqlite_path(path.as_bytes());
        let options = match kind {
            SqlitePathKind::Memory => {
                "sqlite::memory:?mode=rwc".parse::<SqliteConnectOptions>().map_err(backend_err)?
            }
            SqlitePathKind::FilePrefix => SqliteConnectOptions::new()
                .create_if_missing(true)
                .filename(Path::new(".").join(path)),
            SqlitePathKind::Literal => {
                SqliteConnectOptions::new().create_if_missing(true).filename(path)
            }
        };
        let allocator_options = match kind {
            SqlitePathKind::Memory => {
                "sqlite::memory:?mode=rwc".parse::<SqliteConnectOptions>().map_err(backend_err)?
            }
            SqlitePathKind::FilePrefix => {
                // Append the suffix to the path part, before any URI query.
                let (base, query) = match path.find('?') {
                    Some(idx) => (&path[..idx], &path[idx..]),
                    None => (path, ""),
                };
                SqliteConnectOptions::new()
                    .create_if_missing(true)
                    .filename(Path::new(".").join(format!("{base}.fencing{query}")))
            }
            SqlitePathKind::Literal => SqliteConnectOptions::new()
                .create_if_missing(true)
                .filename(format!("{path}.fencing")),
        };
        let pool = SqlitePool::connect_with(options).await.map_err(backend_err)?;
        let allocator_pool =
            SqlitePool::connect_with(allocator_options).await.map_err(backend_err)?;
        Self::init_pool(pool, allocator_pool).await
    }

    async fn init_pool(
        pool: SqlitePool,
        allocator_pool: SqlitePool,
    ) -> Result<Arc<Self>, StorageError> {
        let mut migration = pool.begin().await.map_err(backend_err)?;
        sqlx::query(
            "
CREATE TABLE IF NOT EXISTS teloxide_storage_v2 (
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    value BLOB NULL,
    version INTEGER NOT NULL,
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
    fencing INTEGER NOT NULL,
    deadline_unix_ms INTEGER NOT NULL,
    PRIMARY KEY (scope, key)
);
        ",
        )
        .execute(&mut *migration)
        .await
        .map_err(backend_err)?;
        migration.commit().await.map_err(backend_err)?;
        sqlx::query(
            "
CREATE TABLE IF NOT EXISTS teloxide_storage_v2_fencing_allocator (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    fencing INTEGER NOT NULL
);
        ",
        )
        .execute(&allocator_pool)
        .await
        .map_err(backend_err)?;
        // One-time seed for databases created before the durable
        // allocator existed: start above every fencing value the
        // old per-instance counter ever wrote into lease rows.
        let existing_max: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(fencing), 0) FROM teloxide_storage_v2_leases")
                .fetch_one(&pool)
                .await
                .map_err(backend_err)?;
        sqlx::query(
            "INSERT INTO teloxide_storage_v2_fencing_allocator (id, fencing) VALUES (1, ?) ON \
             CONFLICT(id) DO NOTHING",
        )
        .bind(existing_max)
        .execute(&allocator_pool)
        .await
        .map_err(backend_err)?;
        Ok(Arc::new(Self { pool, allocator_pool }))
    }
}

impl KvStorage for SqliteKvStorage {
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
                sqlx::query("SELECT value FROM teloxide_storage_v2 WHERE scope = ? AND key = ?")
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
                "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, ?, ?, 1) \
                 ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, version = version \
                 + 1",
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
                 ? AND key = ? AND value IS NOT NULL",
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

impl VersionedStorage for SqliteKvStorage {
    type Error = StorageError;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let pool = self.pool.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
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
            // Bounded retry: a concurrent tombstone between the failed
            // insert and the read-back is the only way the read-back can
            // still show absence; each retry is a fresh conditional insert.
            for _ in 0..4 {
                let inserted = sqlx::query(
                    "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, ?, \
                     ?, 1) ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, version \
                     = teloxide_storage_v2.version + 1 WHERE teloxide_storage_v2.value IS NULL \
                     RETURNING version",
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
                    "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
                )
                .bind(key.scope().as_str())
                .bind(key.key())
                .fetch_optional(&pool)
                .await
                .map_err(backend_err)?;
                match row {
                    Some(r) => {
                        if let Some(existing) = r.get::<Option<Vec<u8>>, _>(0) {
                            let version: i64 = r.get(1);
                            return Ok(InsertOutcome::Existing {
                                value: existing,
                                version: Version::new(0, key.clone(), version.max(0) as u64),
                            });
                        }
                        // Tombstoned concurrently; retry the conditional
                        // insert.
                    }
                    None => {
                        // Row vanished mid-flight (cannot happen with
                        // tombstone removes, but stay defensive): retry.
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
                    "UPDATE teloxide_storage_v2 SET value = ?, version = version + 1 WHERE scope \
                     = ? AND key = ? AND version = ? AND value IS NOT NULL",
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
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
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
                     scope = ? AND key = ? AND version = ? AND value IS NOT NULL",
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
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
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

impl LeaseStorage for SqliteKvStorage {
    type Error = StorageError;

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let pool = self.pool.clone();
        let allocator_pool = self.allocator_pool.clone();
        Box::pin(async move {
            // Validate representability before any write (audit B7-D02).
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            let now = now_unix_ms();
            // Fencing is drawn from the durable allocator (audit hunt
            // D6): unique across instances and burned if the lease
            // write below then fails to acquire (held by another).
            let fencing = draw_fencing(&allocator_pool).await?;
            let row = sqlx::query(
                "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms) \
                 VALUES (?, ?, ?, ?) ON CONFLICT(scope, key) DO UPDATE SET fencing = \
                 excluded.fencing, deadline_unix_ms = excluded.deadline_unix_ms WHERE \
                 teloxide_storage_v2_leases.deadline_unix_ms <= ? RETURNING fencing",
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
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE scope = ? AND \
                 key = ? AND fencing = ? AND deadline_unix_ms > ?",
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
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0 WHERE scope = ? AND \
                 key = ? AND fencing = ?",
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

/// Transaction scope for [`SqliteKvStorage`]: a native
/// `sqlx::Transaction` (begun with `BEGIN IMMEDIATE`) held in shared
/// [`TxState`](crate::v2::TxState). Dropping an unfinished transaction
/// drops the sqlx transaction, whose own Drop queues a rollback on the
/// connection before it can return to the pool (audit B7-D01/B7R-01);
/// operations after commit/rollback fail with a typed error instead of
/// executing in autocommit mode (audit B7-D03/F7).
pub struct SqliteTx {
    state: TxState<sqlx::Sqlite>,
    allocator_pool: SqlitePool,
}

// Owner drop closes admission for escaped operation futures (audit
// F8): unpolled futures holding TxState clones fail typed; an
// in-flight op completes inside the transaction, and the sqlx
// Transaction rollback runs when the last state clone drops.
impl Drop for SqliteTx {
    fn drop(&mut self) {
        self.state.close();
    }
}

impl SqliteKvStorage {
    async fn begin_tx(&self) -> Result<SqliteTx, StorageError> {
        // `pool.begin_with` runs `Transaction::begin` with open=true set
        // before BEGIN executes: failed or cancelled begins drop the
        // transaction, which queues a rollback on the connection before
        // pool reuse (audit B7-D01/B7R-01, review F1).
        let mut last_err: Option<StorageError> = None;
        for attempt in 0..5 {
            match self.pool.begin_with(sqlx::AssertSqlSafe("BEGIN IMMEDIATE")).await {
                Ok(tx) => {
                    return Ok(SqliteTx {
                        state: TxState::new(tx),
                        allocator_pool: self.allocator_pool.clone(),
                    });
                }
                Err(err) => {
                    let retryable = err.to_string().contains("database is locked")
                        || err.to_string().contains("database table is locked");
                    last_err = Some(backend_err(err));
                    if !retryable {
                        return Err(last_err.unwrap());
                    }
                    tokio::time::sleep(Duration::from_millis(1 << attempt.min(4))).await;
                }
            }
        }
        Err(last_err.unwrap_or(StorageError::VersionConflict))
    }
}

impl crate::v2::TransactionalStorage for SqliteKvStorage {
    type Error = StorageError;
    type Tx = SqliteTx;

    fn begin(&self) -> BoxFuture<'static, Result<SqliteTx, StorageError>> {
        let pool = self.pool.clone();
        let allocator_pool = self.allocator_pool.clone();
        Box::pin(async move {
            // Rebuild a handle on the same pools for begin_tx.
            let storage = SqliteKvStorage { pool, allocator_pool };
            storage.begin_tx().await
        })
    }
}

impl crate::v2::Transaction for SqliteTx {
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

impl KvStorage for SqliteTx {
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
                sqlx::query("SELECT value FROM teloxide_storage_v2 WHERE scope = ? AND key = ?")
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
                "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, ?, ?, 1) \
                 ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, version = version \
                 + 1",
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
                 ? AND key = ? AND value IS NOT NULL",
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

impl VersionedStorage for SqliteTx {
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
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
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
            for _ in 0..4 {
                let state = state
                    .upgrade()
                    .ok_or(StorageError::Unsupported("transaction already finished"))?;
                let mut guard = state.lock_active().await?;
                let tx = guard.as_mut().expect("lock_active checked");
                let inserted = sqlx::query(
                    "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, ?, \
                     ?, 1) ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, version \
                     = teloxide_storage_v2.version + 1 WHERE teloxide_storage_v2.value IS NULL \
                     RETURNING version",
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
                    "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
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
                    "UPDATE teloxide_storage_v2 SET value = ?, version = version + 1 WHERE scope \
                     = ? AND key = ? AND version = ? AND value IS NOT NULL",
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
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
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
                     scope = ? AND key = ? AND version = ? AND value IS NOT NULL",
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
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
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

impl LeaseStorage for SqliteTx {
    type Error = StorageError;

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let state = self.state.downgrade();
        let allocator_pool = self.allocator_pool.clone();
        Box::pin(async move {
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            let now = now_unix_ms();
            // Audit hunt D6: draw fencing from the durable allocator
            // (separate database, autocommit) so a rollback of this
            // transaction — or a different storage instance opening
            // the same database — can never reissue the token.
            let fencing = draw_fencing(&allocator_pool).await?;
            let row = sqlx::query(
                "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms) \
                 VALUES (?, ?, ?, ?) ON CONFLICT(scope, key) DO UPDATE SET fencing = \
                 excluded.fencing, deadline_unix_ms = excluded.deadline_unix_ms WHERE \
                 teloxide_storage_v2_leases.deadline_unix_ms <= ? RETURNING fencing",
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
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE scope = ? AND \
                 key = ? AND fencing = ? AND deadline_unix_ms > ?",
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
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0 WHERE scope = ? AND \
                 key = ? AND fencing = ?",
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

    fn temp_db_path(tag: &str) -> String {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("teloxide-v2-sqlite-{tag}-{}-{n}.sqlite", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    #[tokio::test]
    async fn sqlite_insert_if_absent_exactly_one_wins() {
        let path = temp_db_path("insert");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        let first = storage.insert_if_absent(k.clone(), b"a".to_vec()).await.unwrap();
        assert!(matches!(first, InsertOutcome::Inserted));
        let second = storage.insert_if_absent(k.clone(), b"b".to_vec()).await.unwrap();
        match second {
            InsertOutcome::Existing { value, .. } => assert_eq!(value, b"a"),
            InsertOutcome::Inserted => panic!("second insert must not win"),
        }
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_stale_version_token_cannot_overwrite_delete_recreate() {
        let path = temp_db_path("aba");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"same".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        storage.remove(&k).await.unwrap();
        storage.put(k.clone(), b"same".to_vec()).await.unwrap();
        let outcome = storage.replace_if_version(&k, version, b"stale".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Changed { .. }));
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"same".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_lease_excludes_second_acquirer_and_fences_stale_holder() {
        let path = temp_db_path("lease");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "job-1");
        let first = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().is_none());
        assert!(storage.renew(&first, Duration::from_secs(5)).await.unwrap());
        assert!(storage.release(&first).await.unwrap());
        let second = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        assert!(!storage.renew(&first, Duration::from_secs(5)).await.unwrap());
        assert!(!storage.release(&first).await.unwrap());
        assert!(storage.release(&second).await.unwrap());
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_tx_commit_applies_and_rollback_discards() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-commit");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"in-tx".to_vec()).await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        tx.rollback().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));

        let tx = storage.begin().await.unwrap();
        let Observed::Present { version, .. } = tx.observe(&k).await.unwrap() else {
            panic!("expected present inside tx");
        };
        let outcome = tx.replace_if_version(&k, version, b"committed".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Applied));
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"committed".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_tx_second_begin_waits_for_first_commit() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-concurrent");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let tx1 = storage.begin().await.unwrap();
        let storage2 = storage.clone();
        let second = tokio::spawn(async move { storage2.begin().await });
        // Second BEGIN IMMEDIATE must not complete while tx1 holds the lock.
        match tokio::time::timeout(Duration::from_millis(80), second).await {
            Err(_) => {}
            Ok(res) => {
                let tx2 = res.unwrap().unwrap();
                tx2.rollback().await.unwrap();
                panic!("second begin completed while first transaction held the write lock");
            }
        }
        tx1.commit().await.unwrap();
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_dropped_tx_rolls_back_before_pool_reuse() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-drop");
        let storage = open_pool1(&path).await;
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        // Drop an unfinished transaction: its connection must not return
        // to the pool mid-transaction (audit B7-D01/B7R-01).
        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"dropped".to_vec()).await.unwrap();
        drop(tx);

        let tx = tokio::time::timeout(Duration::from_secs(5), storage.begin())
            .await
            .expect("begin after dropped tx must not stall on a poisoned connection")
            .unwrap();
        tx.put(k.clone(), b"recovered".to_vec()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"recovered".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_cancelled_commit_future_does_not_poison_pool() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-cancel-commit");
        let storage = open_pool1(&path).await;
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"maybe".to_vec()).await.unwrap();
        // Deterministic cancellation (maintainer review): a side task
        // holds the TxState mutex (signalled via oneshot, released via
        // oneshot — no sleeps), so commit() blocks on take()'s lock;
        // the timeout cancels it mid-flight. Dropping the future drops
        // the TxState; after the holder releases, the sqlx
        // Transaction's own Drop must roll back before pool reuse.
        let inner = tx.state.inner_for_test();
        let (held_tx, held_rx) = tokio::sync::oneshot::channel::<()>();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let holder = tokio::spawn(async move {
            let _guard = inner.lock().await;
            let _ = held_tx.send(());
            let _ = release_rx.await;
        });
        held_rx.await.unwrap();
        let cancelled = tokio::time::timeout(Duration::from_millis(50), tx.commit()).await;
        assert!(cancelled.is_err(), "commit must be cancelled while blocked on the state mutex");
        let _ = release_tx.send(());
        holder.await.unwrap();

        let tx = tokio::time::timeout(Duration::from_secs(5), storage.begin())
            .await
            .expect("begin after cancelled commit must not stall")
            .unwrap();
        tx.rollback().await.unwrap();
        let visible = storage.get(&k).await.unwrap();
        assert_eq!(
            visible.as_deref(),
            Some(b"base".as_slice()),
            "cancelled commit must roll back, got {visible:?}"
        );
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_op_created_before_rollback_fails_after_rollback() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-escaped-op");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        // Future created before rollback (audit B7-D03/F7): it must NOT
        // execute in autocommit mode after the transaction finishes.
        let pending = tx.put(k.clone(), b"escaped".to_vec());
        tx.rollback().await.unwrap();
        assert!(pending.await.is_err(), "op future created before rollback must fail after it");
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    async fn open_pool1(path: &str) -> std::sync::Arc<SqliteKvStorage> {
        let options = SqliteConnectOptions::new().create_if_missing(true).filename(path);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        let allocator_options =
            SqliteConnectOptions::new().create_if_missing(true).filename(format!("{path}.fencing"));
        let allocator_pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(allocator_options)
            .await
            .unwrap();
        SqliteKvStorage::init_pool(pool, allocator_pool).await.unwrap()
    }

    #[tokio::test]
    async fn sqlite_dropped_owner_fails_retained_unpolled_op() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-drop-retained-op");
        let storage = open_pool1(&path).await;
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        let pending = tx.put(k.clone(), b"escaped".to_vec());
        drop(tx);

        // F8: the retained future must fail typed, not execute after
        // the owner is gone; and once it drops, the pool-1 connection
        // is recovered (sqlx rollback on Transaction drop).
        assert!(pending.await.is_err(), "retained op after owner drop must fail typed");
        let tx = tokio::time::timeout(Duration::from_secs(5), storage.begin())
            .await
            .expect("begin after dropped owner + dropped op must recover pool")
            .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_cancelled_commit_fails_retained_unpolled_op() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-cancel-commit-retained");
        let storage = open_pool1(&path).await;
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"committed".to_vec()).await.unwrap();
        let pending = tx.put(k.clone(), b"escaped".to_vec());

        // Block commit's take() on the state mutex (oneshot-coordinated),
        // cancel it, then poll the retained op: it must fail typed.
        let inner = tx.state.inner_for_test();
        let (held_tx, held_rx) = tokio::sync::oneshot::channel::<()>();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let holder = tokio::spawn(async move {
            let _guard = inner.lock().await;
            let _ = held_tx.send(());
            let _ = release_rx.await;
        });
        held_rx.await.unwrap();
        let cancelled = tokio::time::timeout(Duration::from_millis(50), tx.commit()).await;
        assert!(cancelled.is_err(), "commit must be cancelled while blocked on take()");
        drop(release_tx);
        holder.await.unwrap();

        assert!(pending.await.is_err(), "retained op after cancelled commit must fail typed");
        let tx = tokio::time::timeout(Duration::from_secs(5), storage.begin())
            .await
            .expect("begin after cancelled commit must recover pool")
            .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_dropped_owner_releases_connection_despite_retained_op() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-drop-retained-resource");
        let storage = open_pool1(&path).await;
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        let pending = tx.put(k.clone(), b"escaped".to_vec());
        drop(tx);

        // F8 resource invariant: the unpolled retained future holds
        // only a Weak handle, so the pool-1 connection is already
        // released — a new transaction begins BEFORE the retained op
        // is polled or dropped.
        let tx2 = tokio::time::timeout(Duration::from_secs(2), storage.begin())
            .await
            .expect("begin must succeed while retained op is still alive")
            .unwrap();
        tx2.rollback().await.unwrap();

        assert!(pending.await.is_err(), "retained op after owner drop must fail typed");
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_suspended_op_fails_typed_after_owner_drop() {
        use std::future::Future as _;

        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-suspended-op");
        let storage = open_pool1(&path).await;
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        // Hold the TxState mutex externally so the op upgrades its Weak
        // handle and then suspends on the state lock (already-polled,
        // pre-admission suspension — maintainer edge case).
        let inner = tx.state.inner_for_test();
        let holder_guard = inner.lock().await;
        let mut pending = Box::pin(tx.put(k.clone(), b"escaped".to_vec()));
        let waker = futures::task::noop_waker();
        let mut cx = std::task::Context::from_waker(&waker);
        assert!(
            matches!(pending.as_mut().poll(&mut cx), std::task::Poll::Pending),
            "op must suspend on the held mutex after upgrading"
        );
        drop(tx); // owner gone while op is suspended mid-admission
        drop(holder_guard);
        drop(inner);

        // Awaiting consumes the future, releasing its upgraded handle.
        assert!(pending.await.is_err(), "suspended op must fail typed after owner drop");
        let tx2 = tokio::time::timeout(Duration::from_secs(2), storage.begin())
            .await
            .expect("begin must succeed after suspended op resolved")
            .unwrap();
        tx2.rollback().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_cancelled_begin_does_not_poison_pool() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-cancel-begin");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        // Hold the write lock with an open tx, then cancel a second
        // begin() while it is inside BEGIN IMMEDIATE retries (audit
        // B7R-01/F1): drive the future manually to a Pending point
        // (blocked in SQL execution or retry sleep — no wall-clock
        // synchronization), then drop it. The cancelled attempt must
        // not leave a transaction open on its connection.
        let tx1 = storage.begin().await.unwrap();
        let mut begin_fut = Box::pin(storage.begin());
        let waker = futures::task::noop_waker();
        let mut cx = std::task::Context::from_waker(&waker);
        let mut pendings = 0usize;
        loop {
            match std::future::Future::poll(begin_fut.as_mut(), &mut cx) {
                std::task::Poll::Ready(Ok(_tx)) => {
                    panic!("second begin completed while first tx held the write lock")
                }
                std::task::Poll::Ready(Err(err)) => {
                    panic!("second begin errored instead of pending: {err:?}")
                }
                std::task::Poll::Pending => {
                    pendings += 1;
                    if pendings >= 3 {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }
        }
        drop(begin_fut);

        tx1.rollback().await.unwrap();
        let tx = tokio::time::timeout(Duration::from_secs(5), storage.begin())
            .await
            .expect("begin after cancelled begin must not stall")
            .unwrap();
        tx.put(k.clone(), b"recovered".to_vec()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"recovered".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_absurd_lease_ttl_rejected_before_write() {
        let path = temp_db_path("lease-ttl-max");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "job-1");

        // Audit B7-D02: an unrepresentable TTL must error before any
        // mutation (no lease row, no fencing advance, no panic).
        let rejected = storage.acquire(k.clone(), Duration::MAX).await;
        assert!(rejected.is_err(), "Duration::MAX lease must be rejected pre-write");

        let first = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert_eq!(first.fencing_token(), 1, "rejected acquire must not write a lease row");

        // Renew path is validated the same way, before any UPDATE.
        assert!(storage.renew(&first, Duration::MAX).await.is_err());
        assert!(storage.renew(&first, Duration::from_secs(5)).await.unwrap());

        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_tx_rollback_never_reissues_fencing() {
        // Audit hunt D6: a lease acquired inside a transaction that
        // rolls back must never have its fencing token reissued to the
        // next holder — otherwise the escaped pre-rollback handle is
        // indistinguishable from the new holder and can renew/release
        // it. Fencing draws are monotonic across rollback.
        let path = temp_db_path("lease-tx-rollback-fencing");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "job-rollback");

        use crate::v2::{Transaction as _, TransactionalStorage as _};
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

        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_cross_instance_rollback_never_reissues_fencing() {
        // Hunt D6 residual (external review REQUEST CHANGES): fencing
        // uniqueness must hold across independent opens of the same
        // database, not only within one instance's counter. Instance
        // A draws in a rolled-back tx; instance B (fresh counter)
        // must never reissue that token, or the escaped handle can
        // renew/release B's lease.
        let path = temp_db_path("lease-tx-rollback-fencing-xinstance");
        let a = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "job-rollback-xinstance");

        use crate::v2::{Transaction as _, TransactionalStorage as _};
        let tx = a.begin().await.unwrap();
        let rolled = tx
            .acquire(k.clone(), Duration::from_secs(30))
            .await
            .unwrap()
            .expect("tx acquire succeeds");
        tx.rollback().await.unwrap();
        drop(a);

        let b = SqliteKvStorage::open(&path).await.unwrap();
        let current = b
            .acquire(k.clone(), Duration::from_secs(30))
            .await
            .unwrap()
            .expect("autocommit acquire by second instance after rollback");
        assert!(
            current.fencing_token() > rolled.fencing_token(),
            "cross-instance fencing must strictly increase across rollback ({} vs {})",
            current.fencing_token(),
            rolled.fencing_token()
        );
        assert!(
            !b.renew(&rolled, Duration::from_secs(30)).await.unwrap(),
            "stale rolled-back lease must not renew the new holder"
        );
        assert!(
            !b.release(&rolled).await.unwrap(),
            "stale rolled-back lease must not release the new holder"
        );
        assert!(b.renew(&current, Duration::from_secs(30)).await.unwrap());
        assert!(b.release(&current).await.unwrap());

        drop(b);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{path}.fencing"));
    }

    #[tokio::test]
    async fn sqlite_allocator_seeds_above_preexisting_lease_fencing() {
        // Upgrade path: a database carrying lease rows written by
        // the old per-instance counter must seed the allocator
        // above the maximum existing fencing, never reissuing it.
        let path = temp_db_path("lease-allocator-seed");
        let k = key("jobs", "job-seed");
        {
            let storage = SqliteKvStorage::open(&path).await.unwrap();
            sqlx::query(
                "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms) \
                 VALUES (?, ?, 41, 0)",
            )
            .bind(k.scope().as_str())
            .bind(k.key())
            .execute(&storage.pool)
            .await
            .unwrap();
            drop(storage);
            // Simulate a pre-allocator database: no allocator file yet
            // was created on first open above; remove its row by
            // deleting the allocator file so the reopen must seed.
            let _ = std::fs::remove_file(format!("{path}.fencing"));
        }
        let reopened = SqliteKvStorage::open(&path).await.unwrap();
        let lease = reopened.acquire(k.clone(), Duration::from_secs(30)).await.unwrap().unwrap();
        assert_eq!(lease.fencing_token(), 42, "allocator must seed above existing max fencing");
        drop(reopened);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{path}.fencing"));
    }

    #[tokio::test]
    async fn sqlite_scopes_are_isolated() {
        let path = temp_db_path("scopes");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let a = key("scope-a", "k");
        let b = key("scope-b", "k");
        storage.put(a.clone(), b"a".to_vec()).await.unwrap();
        assert_eq!(storage.get(&b).await.unwrap(), None);
        storage.put(b, b"b".to_vec()).await.unwrap();
        assert_eq!(storage.get(&a).await.unwrap().as_deref(), Some(b"a".as_slice()));
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }
}
