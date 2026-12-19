//! SQLite implementation of the Storage V2 contracts.
//!
//! Versioning model: one row per scoped key; `value IS NULL` is a tombstone
//! and `version` is a per-key monotonic counter that is never reset, which
//! gives ABA protection across delete→recreate (same principle as the
//! dialogue generation table). All conditional operations are single
//! statements, so they are atomic across connections of the pool; SQLite's
//! single-writer lock serializes competing writers.
//!
//! Lease fencing ranges are reserved in a committed row of the same database
//! before opening a write transaction. Rollback undoes lease ownership and
//! deadlines, but does not restore tokens already handed to callers. Stop old
//! binaries before opening the database with this allocator. Restoring a
//! snapshot does not recover tokens issued after the snapshot; see fencing
//! requirements of the external resource before resuming after a restore.

use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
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
        Lease, LeaseStorage, Observed, ScopedKey, StorageError, TxVersions, Version,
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
    /// Opens or creates a database at a filesystem path, not a connection URL.
    ///
    /// The special path `":memory:"` opens a separate in-memory database.
    /// All other paths are literal filenames: `file:` does not enable URI
    /// mode, and percent escapes are not decoded.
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
        // The allocator lives in the same database and is seeded once from
        // all legacy lease rows (including released/expired leases).
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS teloxide_storage_v2_fencing (
                 singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                 high_water INTEGER NOT NULL CHECK (typeof(high_water) = 'integer' AND high_water \
             >= 0)
             )",
        )
        .execute(&mut *migration)
        .await
        .map_err(backend_err)?;
        sqlx::query(
            "INSERT INTO teloxide_storage_v2_fencing (singleton, high_water)
             SELECT 1, (SELECT max(0, coalesce(max(fencing), 0)) FROM teloxide_storage_v2_leases)
             WHERE NOT EXISTS (SELECT 1 FROM teloxide_storage_v2_fencing WHERE singleton = 1)",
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
            let preflight = lease_deadlines(ttl)?;
            let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(backend_err)?;
            let fencing = allocate_fencing(&mut tx, 1).await?;
            // Queueing for a pooled connection or writer lock is not part
            // of a positive acquired lease. Keep zero TTL immediately
            // expired with the original acquisition cutoff.
            let (now, deadline, local_deadline) =
                if ttl.is_zero() { preflight } else { lease_deadlines(ttl)? };
            let lease =
                acquire_with_fencing(&mut tx, key, now, deadline, local_deadline, fencing).await?;
            if lease.is_some() {
                tx.commit().await.map_err(backend_err)?;
            } else {
                tx.rollback().await.map_err(backend_err)?;
            }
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
            // Reject invalid TTLs without taking the writer lock. The
            // operation's clock sample must be taken only after admission.
            deadline_unix_ms(now_unix_ms(), ttl)?;
            let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(backend_err)?;
            let now = now_unix_ms();
            let deadline = deadline_unix_ms(now, ttl)?;
            let updated = sqlx::query(
                "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE scope = ? AND \
                 key = ? AND fencing = ? AND deadline_unix_ms > ?",
            )
            .bind(deadline)
            .bind(key.scope().as_str())
            .bind(key.key())
            .bind(fencing as i64)
            .bind(now)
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

// A write transaction owns its range only while holding the SQLite writer
// lock and only if no intervening writer has advanced the committed counter.
// 2^20 allows over a million grants per transaction and more than 8 trillion
// fresh reservations in an otherwise empty allocator. Neither counter wraps.
const FENCING_RANGE: i64 = 1 << 20;
const FENCING_EXHAUSTED: StorageError =
    StorageError::Unsupported("lease fencing token space exhausted");

async fn allocate_fencing(tx: &mut NativeSqliteTx, count: i64) -> Result<i64, StorageError> {
    sqlx::query_scalar(
        "UPDATE teloxide_storage_v2_fencing SET high_water = high_water + ?
         WHERE singleton = 1 AND high_water <= ? RETURNING high_water",
    )
    .bind(count)
    .bind(i64::MAX - count)
    .fetch_optional(&mut **tx)
    .await
    .map_err(backend_err)?
    .ok_or(FENCING_EXHAUSTED)
}

fn lease_deadlines(ttl: Duration) -> Result<(i64, i64, Instant), StorageError> {
    let now = now_unix_ms();
    let deadline = deadline_unix_ms(now, ttl)?;
    let local_deadline = Instant::now()
        .checked_add(ttl)
        .ok_or(StorageError::Unsupported("lease ttl out of representable range"))?;
    Ok((now, deadline, local_deadline))
}

async fn acquire_with_fencing(
    tx: &mut NativeSqliteTx,
    key: ScopedKey,
    now: i64,
    deadline: i64,
    local_deadline: Instant,
    fencing: i64,
) -> Result<Option<Lease>, StorageError> {
    let granted = sqlx::query_scalar::<_, i64>(
        "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms)
         VALUES (?, ?, ?, ?) ON CONFLICT(scope, key) DO UPDATE SET
         fencing = excluded.fencing, deadline_unix_ms = excluded.deadline_unix_ms
         WHERE teloxide_storage_v2_leases.deadline_unix_ms <= ?
         AND teloxide_storage_v2_leases.fencing < excluded.fencing RETURNING fencing",
    )
    .bind(key.scope().as_str())
    .bind(key.key())
    .bind(fencing)
    .bind(deadline)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(backend_err)?;
    Ok(granted.map(|fencing| Lease::from_parts(key, fencing as u64, local_deadline)))
}

async fn begin_reserved_fencing(
    pool: &SqlitePool,
    range_end: i64,
) -> Result<Option<NativeSqliteTx>, StorageError> {
    let mut native = pool.begin_with("BEGIN IMMEDIATE").await.map_err(backend_err)?;
    let current: i64 = sqlx::query_scalar(
        "SELECT high_water FROM teloxide_storage_v2_fencing WHERE singleton = 1",
    )
    .fetch_one(&mut *native)
    .await
    .map_err(backend_err)?;
    if current == range_end {
        Ok(Some(native))
    } else {
        // Another connection reserved or issued newer tokens in the gap.
        // Discard the old range rather than using it after that writer.
        native.rollback().await.map_err(backend_err)?;
        Ok(None)
    }
}

struct SqliteTxState {
    versions: TxVersions,
    closing: AtomicBool,
    native: tokio::sync::Mutex<Option<NativeSqliteTx>>,
    last_fencing: AtomicI64,
    range_end: i64,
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
        let mut last_err = StorageError::VersionConflict;
        for attempt in 0..5 {
            match self.try_begin_tx().await {
                Ok(Some(tx)) => return Ok(tx),
                Ok(None) => last_err = StorageError::VersionConflict,
                Err(StorageError::Backend(err))
                    if err.to_string().contains("database is locked")
                        || err.to_string().contains("database table is locked") =>
                {
                    last_err = StorageError::Backend(err);
                }
                Err(err) => return Err(err),
            }
            tokio::time::sleep(Duration::from_millis(1 << attempt)).await;
        }
        Err(last_err)
    }

    async fn try_begin_tx(&self) -> Result<Option<SqliteTx>, StorageError> {
        // Commit the reservation before any caller can see a token. The
        // reservation connection returns to the pool before acquiring the
        // transaction's connection, including when the pool has size one.
        let mut reservation = self.pool.begin_with("BEGIN IMMEDIATE").await.map_err(backend_err)?;
        let range_start: i64 = sqlx::query_scalar(
            "SELECT high_water FROM teloxide_storage_v2_fencing WHERE singleton = 1",
        )
        .fetch_one(&mut *reservation)
        .await
        .map_err(backend_err)?;
        let count = FENCING_RANGE.min(i64::MAX - range_start);
        let (native, range_end) = if count == 0 {
            // Exhausted fencing must not disable transactions that only use KV.
            (reservation, range_start)
        } else {
            let range_end = allocate_fencing(&mut reservation, count).await?;
            reservation.commit().await.map_err(backend_err)?;
            let Some(native) = begin_reserved_fencing(&self.pool, range_end).await? else {
                return Ok(None);
            };
            (native, range_end)
        };
        Ok(Some(SqliteTx {
            state: Arc::new(SqliteTxState {
                versions: TxVersions::default(),
                closing: AtomicBool::new(false),
                native: tokio::sync::Mutex::new(Some(native)),
                last_fencing: AtomicI64::new(range_start),
                range_end,
            }),
        }))
    }
}

impl crate::v2::TransactionalStorage for SqliteKvStorage {
    type Error = StorageError;
    type Tx = SqliteTx;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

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

impl KvStorage for SqliteTx {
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
            state.versions.note_write(&key);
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
        let key = key.clone();
        Box::pin(async move {
            let state = state.upgrade().ok_or(FINISHED_TX)?;
            let mut guard = state.lock_active().await?;
            let tx = guard.as_mut().expect("lock_active checked");
            let newly_registered = state.versions.note_write(&key);
            let removed = sqlx::query(
                "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE scope = \
                 ? AND key = ? AND value IS NOT NULL",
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

impl VersionedStorage for SqliteTx {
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
            for _ in 0..4 {
                let state = state.upgrade().ok_or(FINISHED_TX)?;
                let mut guard = state.lock_active().await?;
                let tx = guard.as_mut().expect("lock_active checked");
                let newly_registered = state.versions.note_write(&key);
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
                state.versions.clear_no_write(&key, newly_registered);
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
            if updated_rows == 0 {
                state.versions.clear_no_write(&key_owned, newly_registered);
            }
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
            if updated_rows == 0 {
                state.versions.clear_no_write(&key_owned, newly_registered);
            }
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

impl LeaseStorage for SqliteTx {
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
            let (now, deadline, local_deadline) = lease_deadlines(ttl)?;
            // Draw under the native transaction guard. Burn the draw even
            // if the async operation is cancelled after starting its query.
            let previous = state.last_fencing.load(Ordering::Relaxed);
            if previous >= state.range_end {
                return Err(FENCING_EXHAUSTED);
            }
            let token = previous + 1;
            state.last_fencing.store(token, Ordering::Relaxed);
            acquire_with_fencing(tx, key, now, deadline, local_deadline, token).await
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
    #[tokio::test]
    async fn cas_rejects_aborted_transaction_versions() {
        let path = temp_db_path("tx-cas-version");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        crate::v2::transaction_version_contract(&*storage, &Scope::new("tx-cas").unwrap()).await;
        drop(storage);
        let _ = std::fs::remove_file(&path);
    }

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
    async fn sqlite_capability_views_match() {
        use crate::v2::{capability_contract, Transaction, TransactionalStorage};

        let storage = SqliteKvStorage::open(":memory:").await.unwrap();
        capability_contract::assert_all_backend_views(&*storage, true);
        let tx = storage.begin().await.unwrap();
        capability_contract::assert_transaction_views(&tx, true);
        tx.rollback().await.unwrap();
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
    async fn sqlite_lease_ttl_starts_after_writer_wait() {
        use std::{future::poll_fn, task::Poll};

        let path = temp_db_path("lease-writer-wait");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "writer-wait");
        let ttl = Duration::from_millis(40);
        let writer = storage.pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut acquire = storage.acquire(k.clone(), ttl);
        poll_fn(|cx| {
            assert!(acquire.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        tokio::time::sleep(ttl * 2).await;
        let release_started = Instant::now();
        let release_started_ms = now_unix_ms();
        writer.rollback().await.unwrap();
        let first =
            tokio::time::timeout(Duration::from_secs(5), acquire).await.unwrap().unwrap().unwrap();
        // Compare with the time when the writer began to unlock, not the
        // time the result arrives: a slow commit can consume the new TTL.
        assert!(first.expires_at() > release_started);
        let wall_deadline: i64 = sqlx::query_scalar(
            "SELECT deadline_unix_ms FROM teloxide_storage_v2_leases WHERE scope = 'jobs' AND key \
             = 'writer-wait'",
        )
        .fetch_one(&storage.pool)
        .await
        .unwrap();
        assert!(wall_deadline > release_started_ms);

        assert!(storage.release(&first).await.unwrap());
        let before_zero = Instant::now();
        let zero = storage.acquire(k.clone(), Duration::ZERO).await.unwrap().unwrap();
        assert!(zero.expires_at() >= before_zero);
        assert!(zero.expires_at() <= Instant::now());
        assert!(zero.fencing_token() > first.fencing_token());
        let next = storage.acquire(k, Duration::from_secs(1)).await.unwrap().unwrap();
        assert!(next.fencing_token() > zero.fencing_token());
        assert!(!storage.release(&first).await.unwrap());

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
    async fn sqlite_fencing_survives_rollback_drop_and_reopen() {
        use crate::v2::{Transaction, TransactionalStorage};

        let path = temp_db_path("tx-fencing-reopen");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let other = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "maintenance");
        let ttl = Duration::from_secs(60);

        let tx = storage.begin().await.unwrap();
        let first = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
        tx.rollback().await.unwrap();

        let tx = other.begin().await.unwrap();
        let second = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        drop(tx);
        other.pool.close().await;
        storage.pool.close().await;

        let reopened = SqliteKvStorage::open(&path).await.unwrap();
        let third = reopened.acquire(k, ttl).await.unwrap().unwrap();
        assert!(third.fencing_token() > second.fencing_token());
        reopened.pool.close().await;
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn sqlite_discards_range_superseded_before_writer_lock() {
        use crate::v2::{Transaction, TransactionalStorage};

        let path = temp_db_path("tx-fencing-reservation-race");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let other = SqliteKvStorage::open(&path).await.unwrap();
        let mut reservation = storage.pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let old_end = allocate_fencing(&mut reservation, FENCING_RANGE).await.unwrap();
        reservation.commit().await.unwrap();

        let k = key("jobs", "maintenance");
        let ttl = Duration::from_secs(60);
        let direct = other.acquire(k.clone(), ttl).await.unwrap().unwrap();
        assert!(direct.fencing_token() > old_end as u64);
        assert!(begin_reserved_fencing(&storage.pool, old_end).await.unwrap().is_none());
        assert!(other.release(&direct).await.unwrap());

        let tx = storage.begin().await.unwrap();
        let next = tx.acquire(k, ttl).await.unwrap().unwrap();
        assert!(next.fencing_token() > direct.fencing_token());
        tx.commit().await.unwrap();
        other.pool.close().await;
        storage.pool.close().await;
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn sqlite_fencing_migrates_an_existing_lease_table() {
        use crate::v2::{Transaction, TransactionalStorage};

        let path = temp_db_path("tx-fencing-migration");
        let legacy = SqlitePool::connect_with(
            SqliteConnectOptions::new().create_if_missing(true).filename(&path),
        )
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE teloxide_storage_v2_leases (
                scope TEXT NOT NULL, key TEXT NOT NULL, fencing INTEGER NOT NULL,
                deadline_unix_ms INTEGER NOT NULL, PRIMARY KEY (scope, key))",
        )
        .execute(&legacy)
        .await
        .unwrap();
        let old_fencing = 42_000_000i64;
        sqlx::query("INSERT INTO teloxide_storage_v2_leases VALUES ('jobs', 'maintenance', ?, 0)")
            .bind(old_fencing)
            .execute(&legacy)
            .await
            .unwrap();
        legacy.close().await;

        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "maintenance");
        let tx = storage.begin().await.unwrap();
        let lease = tx.acquire(k, Duration::from_secs(60)).await.unwrap().unwrap();
        assert!(lease.fencing_token() > old_fencing as u64);
        tx.commit().await.unwrap();
        storage.pool.close().await;
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn sqlite_fencing_exhaustion_does_not_disable_kv() {
        use crate::v2::{Transaction, TransactionalStorage};

        let storage = SqliteKvStorage::open(":memory:").await.unwrap();
        sqlx::query("UPDATE teloxide_storage_v2_fencing SET high_water = ? WHERE singleton = 1")
            .bind(i64::MAX - 1)
            .execute(&storage.pool)
            .await
            .unwrap();
        let k = key("jobs", "maintenance");
        let ttl = Duration::from_secs(60);
        let tx = storage.begin().await.unwrap();
        let final_lease = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
        assert_eq!(final_lease.fencing_token(), i64::MAX as u64);
        tx.rollback().await.unwrap();

        let tx = storage.begin().await.unwrap();
        assert!(matches!(tx.acquire(k.clone(), ttl).await, Err(StorageError::Unsupported(_))));
        tx.put(k.clone(), b"kv still works".to_vec()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"kv still works".as_slice()));
        assert!(matches!(storage.acquire(k, ttl).await, Err(StorageError::Unsupported(_))));
    }

    #[tokio::test]
    async fn sqlite_waiting_commit_cancellation_does_not_publish_versions() {
        use crate::v2::{Transaction, TransactionalStorage};

        let path = temp_db_path("tx-cas-waiting-commit");
        let storage = SqliteKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"draft".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = tx.observe(&k).await.unwrap() else {
            panic!("expected draft");
        };

        // Hold the operation gate so the commit has been polled, but no
        // COMMIT statement can yet be submitted to the driver.
        let state = Arc::clone(&tx.state);
        let held = state.native.lock().await;
        let mut commit = tx.commit();
        assert!(futures::poll!(&mut commit).is_pending());
        drop(commit);
        drop(held);
        drop(state);

        storage.put(k.clone(), b"winner".to_vec()).await.unwrap();
        assert!(matches!(
            storage.replace_if_version(&k, version, b"wrong".to_vec()).await.unwrap(),
            ConditionalOutcome::Changed { current: Some((ref value, _)) }
            if value == b"winner"
        ));
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"winner".as_slice()));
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
