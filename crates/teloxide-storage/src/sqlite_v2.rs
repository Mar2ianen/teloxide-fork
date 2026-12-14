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
    time::Duration,
};

use futures::future::BoxFuture;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePool},
    Executor as _, Row as _,
};

use crate::{
    sqlite_path_policy::{classify_sqlite_path, SqlitePathKind},
    v2::{
        checked_instant_deadline, deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome,
        InsertOutcome, KvStorage, Lease, LeaseStorage, Observed, ScopedKey, StorageError, Version,
        VersionedStorage,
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
            // Validate representability before any write (audit B7-D02).
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            let now = now_unix_ms();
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

/// Transaction scope for [`SqliteKvStorage`]: one pooled connection held
/// under `BEGIN IMMEDIATE` for the transaction's lifetime.
pub struct SqliteTx {
    conn: std::sync::Arc<tokio::sync::Mutex<sqlx::pool::PoolConnection<sqlx::Sqlite>>>,
    finished: Arc<AtomicBool>,
}

// Dropping an unfinished transaction must never return its connection to
// the pool with the transaction still open (audit B7-D01/B7R-01): sqlx
// pool return only pings the connection. The Drop impl detaches the
// connection into a spawned rollback task, so the PoolConnection is
// released back to the pool only after ROLLBACK; without a runtime the
// connection is forgotten rather than poisoned into the pool.
impl Drop for SqliteTx {
    fn drop(&mut self) {
        if self.finished.load(Ordering::SeqCst) {
            return;
        }
        let conn = self.conn.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move {
                    let mut guard = conn.lock().await;
                    let _ = guard.execute("ROLLBACK").await;
                });
            }
            Err(_) => std::mem::forget(conn),
        }
    }
}

impl SqliteKvStorage {
    async fn begin_tx(&self) -> Result<SqliteTx, StorageError> {
        let mut last_err: Option<StorageError> = None;
        for attempt in 0..5 {
            let conn = self.pool.acquire().await.map_err(backend_err)?;
            // Guard exists BEFORE BEGIN executes: cancelling this future
            // mid-BEGIN drops the guard, whose Drop spawns the rollback
            // (audit B7R-01 follow-up, review F1).
            let tx = SqliteTx {
                conn: std::sync::Arc::new(tokio::sync::Mutex::new(conn)),
                finished: Arc::new(AtomicBool::new(false)),
            };
            let begin_result = {
                let mut guard = tx.conn.lock().await;
                guard.execute("BEGIN IMMEDIATE").await
            };
            match begin_result {
                Ok(_) => return Ok(tx),
                Err(err) => {
                    let retryable = err.to_string().contains("database is locked")
                        || err.to_string().contains("database table is locked");
                    last_err = Some(backend_err(err));
                    // BEGIN definitively failed: no transaction is open,
                    // so the connection may return to the pool clean.
                    tx.finished.store(true, Ordering::SeqCst);
                    if !retryable {
                        return Err(last_err.unwrap());
                    }
                    tokio::time::sleep(Duration::from_millis(1 << attempt.min(4))).await;
                }
            }
            // tx drops here on retry: finished=true, connection returns.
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
        Box::pin(async move {
            let mut conn = self.conn.lock().await;
            conn.execute("COMMIT").await.map_err(backend_err)?;
            self.finished.store(true, Ordering::SeqCst);
            Ok(())
        })
    }

    fn rollback(self) -> BoxFuture<'static, Result<(), StorageError>> {
        Box::pin(async move {
            let mut conn = self.conn.lock().await;
            conn.execute("ROLLBACK").await.map_err(backend_err)?;
            self.finished.store(true, Ordering::SeqCst);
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
        let conn = self.conn.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let mut guard = conn.lock().await;
            let row =
                sqlx::query("SELECT value FROM teloxide_storage_v2 WHERE scope = ? AND key = ?")
                    .bind(scope)
                    .bind(raw_key)
                    .fetch_optional(&mut **guard)
                    .await
                    .map_err(backend_err)?;
            Ok(row.and_then(|r| r.get::<Option<Vec<u8>>, _>(0)))
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let conn = self.conn.clone();
        Box::pin(async move {
            let mut guard = conn.lock().await;
            sqlx::query(
                "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, ?, ?, 1) \
                 ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, version = version \
                 + 1",
            )
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(value)
            .execute(&mut **guard)
            .await
            .map_err(backend_err)?;
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let conn = self.conn.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let mut guard = conn.lock().await;
            sqlx::query(
                "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE scope = \
                 ? AND key = ? AND value IS NOT NULL",
            )
            .bind(scope)
            .bind(raw_key)
            .execute(&mut **guard)
            .await
            .map_err(backend_err)?;
            Ok(())
        })
    }
}

impl VersionedStorage for SqliteTx {
    type Error = StorageError;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let conn = self.conn.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let mut guard = conn.lock().await;
            let row = sqlx::query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
            )
            .bind(&scope)
            .bind(&raw_key)
            .fetch_optional(&mut **guard)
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
        let conn = self.conn.clone();
        Box::pin(async move {
            for _ in 0..4 {
                let mut guard = conn.lock().await;
                let inserted = sqlx::query(
                    "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, ?, \
                     ?, 1) ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, version \
                     = teloxide_storage_v2.version + 1 WHERE teloxide_storage_v2.value IS NULL \
                     RETURNING version",
                )
                .bind(key.scope().as_str())
                .bind(key.key())
                .bind(&value)
                .fetch_optional(&mut **guard)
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
                .fetch_optional(&mut **guard)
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
        let conn = self.conn.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let mut guard = conn.lock().await;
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
                .execute(&mut **guard)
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
            .fetch_optional(&mut **guard)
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
        let conn = self.conn.clone();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let mut guard = conn.lock().await;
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
                .execute(&mut **guard)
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
            .fetch_optional(&mut **guard)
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
        let conn = self.conn.clone();
        Box::pin(async move {
            let mut guard = conn.lock().await;
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            let now = now_unix_ms();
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
            .fetch_optional(&mut **guard)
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
        let conn = self.conn.clone();
        let lease = lease.clone();
        Box::pin(async move {
            let mut guard = conn.lock().await;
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
            .execute(&mut **guard)
            .await
            .map_err(backend_err)?;
            Ok(updated.rows_affected() == 1)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let conn = self.conn.clone();
        let lease = lease.clone();
        Box::pin(async move {
            let mut guard = conn.lock().await;
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0 WHERE scope = ? AND \
                 key = ? AND fencing = ?",
            )
            .bind(lease.key().scope().as_str())
            .bind(lease.key().key())
            .bind(lease.fencing_token() as i64)
            .execute(&mut **guard)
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
        let storage = SqliteKvStorage::open(&path).await.unwrap();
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
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"maybe".to_vec()).await.unwrap();
        // Deterministic cancellation (review F3): hold the connection
        // mutex from a side task so the commit future blocks on lock
        // acquisition; the timeout then cancels it mid-flight and the
        // dropped guard must roll back before pool reuse. (A plain
        // 1 ms timeout races the COMMIT itself and may not cancel.)
        let conn = tx.conn.clone();
        let holder = tokio::spawn(async move {
            let _guard = conn.lock().await;
            tokio::time::sleep(Duration::from_millis(300)).await;
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let cancelled = tokio::time::timeout(Duration::from_millis(50), tx.commit()).await;
        assert!(cancelled.is_err(), "commit must be cancelled while blocked on the conn mutex");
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
            "cancelled commit must roll back via the guard, got {visible:?}"
        );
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
        // begin() while it retries BEGIN IMMEDIATE (audit B7R-01/F1):
        // the cancelled attempt must not leave a transaction open on
        // its connection.
        let tx1 = storage.begin().await.unwrap();
        let storage2 = storage.clone();
        let cancelled = tokio::spawn(async move { storage2.begin().await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        cancelled.abort();
        let _ = cancelled.await;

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
