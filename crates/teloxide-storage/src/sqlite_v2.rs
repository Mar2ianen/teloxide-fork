//! SQLite implementation of the Storage V2 contracts.
//!
//! Versioning model: one row per scoped key; `value IS NULL` is a tombstone
//! and `version` is a per-key monotonic counter that is never reset, which
//! gives ABA protection across delete→recreate (same principle as the
//! dialogue generation table). All conditional operations are single
//! statements, so they are atomic across connections of the pool; SQLite's
//! single-writer lock serializes competing writers.

use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use futures::future::BoxFuture;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePool},
    Row as _,
};

use crate::{
    sqlite_path_policy::{classify_sqlite_path, SqlitePathKind},
    v2::{
        deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome, InsertOutcome, KvStorage,
        Lease, LeaseStorage, Observed, ScopedKey, StorageError, Version, VersionedStorage,
    },
};

fn backend_err(err: sqlx::Error) -> StorageError {
    StorageError::Backend(Box::new(err))
}

/// SQLite-backed V2 storage (KV + versioned CAS + leases).
pub struct SqliteKvStorage {
    pool: SqlitePool,
}

impl SqliteKvStorage {
    /// Opens or creates a database at a filesystem path (same path policy
    /// as [`crate::SqliteStorage::open`], including `":memory:"`).
    pub async fn open(path: &str) -> Result<Arc<Self>, StorageError> {
        let options = match classify_sqlite_path(path.as_bytes()) {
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
        let pool = SqlitePool::connect_with(options).await.map_err(backend_err)?;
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
        Ok(Arc::new(Self { pool }))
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
        Box::pin(async move {
            let now = now_unix_ms();
            let deadline = deadline_unix_ms(now, ttl)?;
            let local_deadline = Instant::now()
                .checked_add(ttl)
                .ok_or(StorageError::Unsupported("lease ttl out of representable range"))?;
            let row = sqlx::query(
                "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms) \
                 VALUES (?, ?, 1, ?) ON CONFLICT(scope, key) DO UPDATE SET fencing = \
                 teloxide_storage_v2_leases.fencing + 1, deadline_unix_ms = \
                 excluded.deadline_unix_ms WHERE teloxide_storage_v2_leases.deadline_unix_ms <= ? \
                 RETURNING fencing",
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
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE scope = ? AND \
                 key = ? AND fencing = ? AND deadline_unix_ms > ?",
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

/// Transaction scope for [`SqliteKvStorage`]: one pooled connection held
/// under `BEGIN IMMEDIATE` for the transaction's lifetime.
pub struct SqliteTx {
    state: Arc<SqliteTxState>,
}

type NativeSqliteTx = sqlx::Transaction<'static, sqlx::Sqlite>;

struct SqliteTxState {
    closing: AtomicBool,
    native: tokio::sync::Mutex<Option<NativeSqliteTx>>,
}

const FINISHED_TX: StorageError = StorageError::Unsupported("transaction already finished");

impl SqliteTxState {
    async fn lock_active(
        &self,
    ) -> Result<tokio::sync::MutexGuard<'_, Option<NativeSqliteTx>>, StorageError> {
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

impl Drop for SqliteTx {
    fn drop(&mut self) {
        self.state.closing.store(true, Ordering::Release);
    }
}

impl SqliteKvStorage {
    async fn begin_tx(&self) -> Result<SqliteTx, StorageError> {
        let mut last_err: Option<StorageError> = None;
        for attempt in 0..5 {
            // SQLx must track this BEGIN itself so cancellation and Drop
            // queue rollback before the connection returns to the pool.
            match self.pool.begin_with("BEGIN IMMEDIATE").await {
                Ok(native) => {
                    return Ok(SqliteTx {
                        state: Arc::new(SqliteTxState {
                            closing: AtomicBool::new(false),
                            native: tokio::sync::Mutex::new(Some(native)),
                        }),
                    })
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
        Box::pin(async move {
            // Rebuild a handle on the same pool for begin_tx.
            let storage = SqliteKvStorage { pool };
            storage.begin_tx().await
        })
    }
}

impl crate::v2::Transaction for SqliteTx {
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

impl KvStorage for SqliteTx {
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
        let state = Arc::downgrade(&self.state);
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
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
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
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
        let state = Arc::downgrade(&self.state);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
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
        let state = Arc::downgrade(&self.state);
        Box::pin(async move {
            for _ in 0..4 {
                let state = state.upgrade().ok_or(FINISHED_TX)?;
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
                 VALUES (?, ?, 1, ?) ON CONFLICT(scope, key) DO UPDATE SET fencing = \
                 teloxide_storage_v2_leases.fencing + 1, deadline_unix_ms = \
                 excluded.deadline_unix_ms WHERE teloxide_storage_v2_leases.deadline_unix_ms <= ? \
                 RETURNING fencing",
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
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE scope = ? AND \
                 key = ? AND fencing = ? AND deadline_unix_ms > ?",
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
    async fn sqlite_rejects_unrepresentable_lease_ttl_without_mutating_the_row() {
        let path = temp_db_path("lease-ttl-overflow");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "ttl-overflow");
        // LeaseStorage exposes no row inspector. Read persisted state so the
        // renewal check doesn't depend on waiting for wall-clock expiry.
        let lease_row = || {
            sqlx::query_as::<_, (i64, i64)>(
                "SELECT fencing, deadline_unix_ms FROM teloxide_storage_v2_leases WHERE scope = ? \
                 AND key = ?",
            )
            .bind(k.scope().as_str())
            .bind(k.key())
            .fetch_optional(&storage.pool)
        };

        assert!(matches!(
            storage.acquire(k.clone(), Duration::MAX).await,
            Err(StorageError::Unsupported(_))
        ));
        assert_eq!(lease_row().await.unwrap(), None);

        let lease = storage.acquire(k.clone(), Duration::from_secs(60)).await.unwrap().unwrap();
        let before = lease_row().await.unwrap().expect("valid acquisition persists the lease");
        assert!(matches!(
            storage.renew(&lease, Duration::MAX).await,
            Err(StorageError::Unsupported(_))
        ));
        assert_eq!(lease_row().await.unwrap(), Some(before));
        assert!(storage.release(&lease).await.unwrap());

        storage.pool.close().await;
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
    async fn sqlite_tx_pool_reuse_does_not_wait_for_unpolled_operations() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-pool-reuse");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        drop(storage);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(SqliteConnectOptions::new().filename(&path))
            .await
            .unwrap();
        let storage = SqliteKvStorage { pool };
        let key = key("dialogue", "chat-1");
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

            // None of the escaped futures has been polled yet.
            let next = tokio::time::timeout(Duration::from_secs(2), storage.begin())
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
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_suspended_operation_is_rejected_after_transaction_closes() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-suspended-admission");
        let initial = SqliteKvStorage::open(&path).await.unwrap();
        initial.pool.close().await;
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(SqliteConnectOptions::new().filename(&path))
            .await
            .unwrap();
        let storage = SqliteKvStorage { pool };
        let key = key("dialogue", "chat-1");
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
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn sqlite_tx_second_begin_waits_for_first_commit() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-concurrent");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let tx1 = storage.begin().await.unwrap();
        let storage2 = storage.clone();
        let mut second = tokio::spawn(async move { storage2.begin().await });
        // Second BEGIN IMMEDIATE must not complete while tx1 holds the lock.
        assert!(tokio::time::timeout(Duration::from_millis(80), &mut second).await.is_err());
        tx1.commit().await.unwrap();
        let tx2 = tokio::time::timeout(Duration::from_secs(2), second)
            .await
            .expect("the second begin acquires the writer lock after commit")
            .unwrap()
            .unwrap();
        tx2.rollback().await.unwrap();
        drop(storage);
        let _ = std::fs::remove_file(&path);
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
