//! Native Turso implementation of the Storage V2 contracts.
//!
//! Uses the real embedded `turso` Rust SDK (pinned `=0.8.4`), not SQLite or
//! libSQL compatibility layers. The opened [`turso::Database`] handle is
//! cloned into the storage and shared by all components; every operation
//! uses a fresh `connect()` (no global `Mutex<Connection>`).
//!
//! Concurrency model (verified against 0.8.4 by probe + tests):
//! - Default WAL mode is single-writer: a competing writer gets a typed
//!   `Error::Busy` unless `busy_timeout` applies; we set a 5s busy timeout per
//!   connection and retry conflict failures with backoff.
//! - MVCC mode (`open_mvcc`) gives snapshot isolation with eager write-write
//!   conflicts. The 0.8.4 binding surfaces conflicts as the untyped
//!   `Error("Write-write conflict")` (plus `BusySnapshot`); both are treated as
//!   retryable at the statement level. Single-statement conditional operations
//!   never hold transactions open, which also keeps the binding's lazy
//!   dangling-transaction rollback hazard out of play: no operation here leaves
//!   a transaction dangling on a pooled connection.
//! - Multiprocess access is not claimed: default Turso rejects a second process
//!   on the same file, and experimental multiprocess WAL is mutually exclusive
//!   with MVCC (see `docs/storage-v2.md`).

use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use futures::future::BoxFuture;

use crate::v2::{
    checked_instant_deadline, deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome,
    InsertOutcome, KvStorage, Lease, LeaseStorage, Observed, ScopedKey, StorageError, Version,
    VersionedStorage,
};

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_ATTEMPTS: usize = 5;

/// Turso-backed V2 storage (KV + versioned CAS + leases).
pub struct TursoKvStorage {
    db: turso::Database,
    /// Durable fencing allocator database (audit hunt D6 residual):
    /// a sibling `<path>.fencing` database whose single-row counter
    /// is bumped in autocommit for every lease draw, so tokens are
    /// burned on rollback and unique across independent opens of
    /// the same database. A separate file is used because a draw
    /// inside a WAL `BEGIN IMMEDIATE` transaction would block on
    /// the transaction's own write lock.
    allocator_db: turso::Database,
    mvcc: bool,
}

/// Draws the next fencing token from the durable allocator.
/// Tokens are burned even if the following lease write fails or
/// its transaction rolls back; overflow at `i64::MAX` errors in
/// the engine instead of wrapping/reusing.
async fn draw_fencing(allocator_db: &turso::Database) -> Result<i64, StorageError> {
    let conn = allocator_db.connect().map_err(backend_err)?;
    let mut rows = conn
        .query(
            "INSERT INTO teloxide_storage_v2_fencing_allocator (id, fencing) VALUES (1, 1) ON \
             CONFLICT(id) DO UPDATE SET fencing = fencing + 1 RETURNING fencing",
            (),
        )
        .await
        .map_err(backend_err)?;
    match rows.next().await.map_err(backend_err)? {
        Some(row) => row.get(0).map_err(backend_err),
        None => Err(StorageError::Backend(Box::new(std::io::Error::other(
            "fencing allocator returned no row",
        )))),
    }
}

fn backend_err(err: turso::Error) -> StorageError {
    StorageError::Backend(Box::new(err))
}

fn is_conflict(err: &turso::Error) -> bool {
    matches!(err, turso::Error::Busy(_) | turso::Error::BusySnapshot(_))
        || err.to_string().contains("Write-write conflict")
}

impl TursoKvStorage {
    /// Opens (or creates) a Turso database at `path` in default WAL mode.
    pub async fn open(path: &str) -> Result<Arc<Self>, StorageError> {
        Self::open_inner(path, false).await
    }

    /// Opens the database in MVCC mode (snapshot isolation, concurrent
    /// writers with eager write-write conflicts).
    pub async fn open_mvcc(path: &str) -> Result<Arc<Self>, StorageError> {
        Self::open_inner(path, true).await
    }

    async fn open_inner(path: &str, mvcc: bool) -> Result<Arc<Self>, StorageError> {
        let db = turso::Builder::new_local(path).build().await.map_err(backend_err)?;
        let allocator_path =
            if path == ":memory:" { path.to_owned() } else { format!("{path}.fencing") };
        let allocator_db =
            turso::Builder::new_local(&allocator_path).build().await.map_err(backend_err)?;
        let storage = Arc::new(Self { db, allocator_db, mvcc });
        if mvcc {
            storage
                .with_conn(|conn| async move {
                    conn.pragma_update("journal_mode", "mvcc").await?;
                    Ok(())
                })
                .await?;
        }
        storage
            .with_conn(|conn| async move {
                conn.execute(
                    "CREATE TABLE IF NOT EXISTS teloxide_storage_v2 (
                        scope TEXT NOT NULL,
                        key TEXT NOT NULL,
                        value BLOB NULL,
                        version INTEGER NOT NULL,
                        PRIMARY KEY (scope, key)
                    )",
                    (),
                )
                .await?;
                conn.execute(
                    "CREATE TABLE IF NOT EXISTS teloxide_storage_v2_leases (
                        scope TEXT NOT NULL,
                        key TEXT NOT NULL,
                        fencing INTEGER NOT NULL,
                        deadline_unix_ms INTEGER NOT NULL,
                        PRIMARY KEY (scope, key)
                    )",
                    (),
                )
                .await?;
                Ok(())
            })
            .await?;
        // Fencing allocator table + one-time seed from any existing
        // lease rows (pre-allocator databases): seeding only on
        // allocator-row absence keeps concurrent opens idempotent.
        let existing_max: i64 = storage
            .with_conn(|conn| async move {
                let mut rows = conn
                    .query("SELECT COALESCE(MAX(fencing), 0) FROM teloxide_storage_v2_leases", ())
                    .await?;
                match rows.next().await? {
                    Some(row) => row.get(0),
                    None => Ok(0),
                }
            })
            .await?;
        let allocator_conn = storage.allocator_db.connect().map_err(backend_err)?;
        allocator_conn
            .execute(
                "CREATE TABLE IF NOT EXISTS teloxide_storage_v2_fencing_allocator (id INTEGER \
                 PRIMARY KEY CHECK (id = 1), fencing INTEGER NOT NULL)",
                (),
            )
            .await
            .map_err(backend_err)?;
        allocator_conn
            .execute(
                "INSERT INTO teloxide_storage_v2_fencing_allocator (id, fencing) VALUES (1, ?) ON \
                 CONFLICT(id) DO NOTHING",
                (existing_max,),
            )
            .await
            .map_err(backend_err)?;
        Ok(storage)
    }

    /// Runs `f` on a fresh connection, retrying whole-operation on
    /// busy/conflict errors with bounded exponential backoff.
    async fn with_conn<F, Fut, T>(&self, f: F) -> Result<T, StorageError>
    where
        F: Fn(turso::Connection) -> Fut,
        Fut: Future<Output = Result<T, turso::Error>> + Send,
        T: Send,
    {
        let mut attempt = 0;
        loop {
            let conn = self.db.connect().map_err(backend_err)?;
            let _ = conn.busy_timeout(BUSY_TIMEOUT);
            match f(conn).await {
                Ok(value) => return Ok(value),
                Err(err) if is_conflict(&err) && attempt + 1 < MAX_ATTEMPTS => {
                    let backoff = Duration::from_millis(1 << attempt.min(4));
                    tokio::time::sleep(backoff).await;
                    attempt += 1;
                }
                Err(err) => return Err(backend_err(err)),
            }
        }
    }

    async fn read_current(
        conn: &turso::Connection,
        scope: &str,
        raw_key: &str,
    ) -> Result<Option<(Option<Vec<u8>>, i64)>, turso::Error> {
        let mut rows = conn
            .query(
                "SELECT value, version FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
                (scope, raw_key),
            )
            .await?;
        match rows.next().await? {
            Some(row) => {
                let value = match row.get_value(0)? {
                    turso::Value::Blob(bytes) => Some(bytes),
                    turso::Value::Null => None,
                    // A non-BLOB value (written out-of-band) is corrupt
                    // for this schema, never silently absent (audit
                    // B7R-06).
                    other => {
                        return Err(turso::Error::ConversionFailure(format!(
                            "teloxide_storage_v2.value must be BLOB or NULL, got {other:?}"
                        )))
                    }
                };
                Ok(Some((value, row.get::<i64>(1)?)))
            }
            None => Ok(None),
        }
    }

    fn current_outcome(key: &ScopedKey, row: Option<(Option<Vec<u8>>, i64)>) -> ConditionalOutcome {
        ConditionalOutcome::Changed {
            current: row.and_then(|(value, version)| {
                value.map(|v| (v, Version::new(0, key.clone(), version.max(0) as u64)))
            }),
        }
    }
}

impl KvStorage for TursoKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: true, transactions: true }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let this = self.clone_handle();
        Box::pin(async move {
            this.with_conn(|conn| {
                let scope = scope.clone();
                let raw_key = raw_key.clone();
                async move {
                    let mut rows = conn
                        .query(
                            "SELECT value FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
                            (scope, raw_key),
                        )
                        .await?;
                    match rows.next().await? {
                        Some(row) => match row.get_value(0)? {
                            turso::Value::Blob(bytes) => Ok(Some(bytes)),
                            turso::Value::Null => Ok(None),
                            other => Err(turso::Error::ConversionFailure(format!(
                                "teloxide_storage_v2.value must be BLOB or NULL, got {other:?}"
                            ))),
                        },
                        None => Ok(None),
                    }
                }
            })
            .await
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            this.with_conn(|conn| {
                let key = key.clone();
                let value = value.clone();
                async move {
                    conn.execute(
                        "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, \
                         ?, ?, 1) ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, \
                         version = version + 1",
                        (key.scope().as_str().to_owned(), key.key().to_owned(), value),
                    )
                    .await?;
                    Ok(())
                }
            })
            .await
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let this = self.clone_handle();
        Box::pin(async move {
            this.with_conn(|conn| {
                let scope = scope.clone();
                let raw_key = raw_key.clone();
                async move {
                    // Tombstone transition only from present state; removing
                    // an absent key is a no-op (matches InMem/SQLite).
                    conn.execute(
                        "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE \
                         scope = ? AND key = ? AND value IS NOT NULL",
                        (scope, raw_key),
                    )
                    .await?;
                    Ok(())
                }
            })
            .await
        })
    }
}

impl VersionedStorage for TursoKvStorage {
    type Error = StorageError;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        let this = self.clone_handle();
        Box::pin(async move {
            this.with_conn(|conn| {
                let scope = scope.clone();
                let raw_key = raw_key.clone();
                let key_owned = key_owned.clone();
                async move {
                    let current = Self::read_current(&conn, &scope, &raw_key).await?;
                    let observed = match current {
                        Some((Some(value), version)) => Observed::Present {
                            value,
                            version: Version::new(0, key_owned, version.max(0) as u64),
                        },
                        Some((None, version)) => Observed::Absent {
                            version: Version::new(0, key_owned, version.max(0) as u64),
                        },
                        None => Observed::Absent { version: Version::new(0, key_owned, 0) },
                    };
                    Ok(observed)
                }
            })
            .await
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            for _ in 0..4 {
                let outcome = this
                    .with_conn(|conn| {
                        let key = key.clone();
                        let value = value.clone();
                        async move {
                            let inserted = conn
                                .execute(
                                    "INSERT INTO teloxide_storage_v2 (scope, key, value, version) \
                                     VALUES (?, ?, ?, 1) ON CONFLICT(scope, key) DO UPDATE SET \
                                     value = excluded.value, version = \
                                     teloxide_storage_v2.version + 1 WHERE \
                                     teloxide_storage_v2.value IS NULL",
                                    (key.scope().as_str().to_owned(), key.key().to_owned(), value),
                                )
                                .await?;
                            if inserted == 1 {
                                return Ok(Some(InsertOutcome::Inserted));
                            }
                            match Self::read_current(&conn, key.scope().as_str(), key.key()).await?
                            {
                                Some((Some(existing), version)) => {
                                    Ok(Some(InsertOutcome::Existing {
                                        value: existing,
                                        version: Version::new(
                                            0,
                                            key.clone(),
                                            version.max(0) as u64,
                                        ),
                                    }))
                                }
                                // Tombstoned concurrently: retry whole loop.
                                _ => Ok(None),
                            }
                        }
                    })
                    .await?;
                if let Some(outcome) = outcome {
                    return Ok(outcome);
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
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        let this = self.clone_handle();
        Box::pin(async move {
            this.with_conn(|conn| {
                let scope = scope.clone();
                let raw_key = raw_key.clone();
                let key_owned = key_owned.clone();
                let expected = expected.clone();
                let value = value.clone();
                async move {
                    let expected_version =
                        expected.counter_for(0, &key_owned).and_then(|c| i64::try_from(c).ok());
                    let updated = match expected_version {
                        Some(expected_version) => {
                            conn.execute(
                                "UPDATE teloxide_storage_v2 SET value = ?, version = version + 1 \
                                 WHERE scope = ? AND key = ? AND version = ? AND value IS NOT NULL",
                                (value, scope.clone(), raw_key.clone(), expected_version),
                            )
                            .await?
                        }
                        None => 0,
                    };
                    if updated == 1 {
                        return Ok(ConditionalOutcome::Applied);
                    }
                    let current = Self::read_current(&conn, &scope, &raw_key).await?;
                    Ok(Self::current_outcome(&key_owned, current))
                }
            })
            .await
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        let this = self.clone_handle();
        Box::pin(async move {
            this.with_conn(|conn| {
                let scope = scope.clone();
                let raw_key = raw_key.clone();
                let key_owned = key_owned.clone();
                let expected = expected.clone();
                async move {
                    let expected_version =
                        expected.counter_for(0, &key_owned).and_then(|c| i64::try_from(c).ok());
                    let updated = match expected_version {
                        Some(expected_version) => {
                            conn.execute(
                                "UPDATE teloxide_storage_v2 SET value = NULL, version = version + \
                                 1 WHERE scope = ? AND key = ? AND version = ? AND value IS NOT \
                                 NULL",
                                (scope.clone(), raw_key.clone(), expected_version),
                            )
                            .await?
                        }
                        None => 0,
                    };
                    if updated == 1 {
                        return Ok(ConditionalOutcome::Applied);
                    }
                    let current = Self::read_current(&conn, &scope, &raw_key).await?;
                    Ok(Self::current_outcome(&key_owned, current))
                }
            })
            .await
        })
    }
}

impl LeaseStorage for TursoKvStorage {
    type Error = StorageError;

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            // Validate representability before any write (audit B7-D02);
            // computed outside with_conn, whose error type is turso::Error.
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            // Audit hunt D6: fencing is drawn from the durable
            // allocator (separate database, autocommit) before the
            // lease write, so a rolled-back in-tx draw — or another
            // instance — can never reissue the token.
            let fencing = draw_fencing(&this.allocator_db).await?;
            this.with_conn(|conn| {
                let key = key.clone();
                async move {
                    let now = now_unix_ms();
                    let mut rows = conn
                        .query(
                            "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, \
                             deadline_unix_ms) VALUES (?, ?, ?, ?) ON CONFLICT(scope, key) DO \
                             UPDATE SET fencing = excluded.fencing, deadline_unix_ms = \
                             excluded.deadline_unix_ms WHERE \
                             teloxide_storage_v2_leases.deadline_unix_ms <= ? RETURNING fencing",
                            (
                                key.scope().as_str().to_owned(),
                                key.key().to_owned(),
                                fencing,
                                deadline,
                                now,
                            ),
                        )
                        .await?;
                    let lease = match rows.next().await? {
                        Some(row) => {
                            let fencing: i64 = row.get(0)?;
                            Some(Lease::from_parts(
                                key.clone(),
                                fencing.max(0) as u64,
                                instant_deadline,
                            ))
                        }
                        None => None,
                    };
                    Ok(lease)
                }
            })
            .await
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let lease = lease.clone();
        let this = self.clone_handle();
        Box::pin(async move {
            let deadline = deadline_unix_ms(ttl)?;
            this.with_conn(|conn| {
                let lease = lease.clone();
                async move {
                    let updated = conn
                        .execute(
                            "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE \
                             scope = ? AND key = ? AND fencing = ? AND deadline_unix_ms > ?",
                            (
                                deadline,
                                lease.key().scope().as_str().to_owned(),
                                lease.key().key().to_owned(),
                                lease.fencing_token() as i64,
                                now_unix_ms(),
                            ),
                        )
                        .await?;
                    Ok(updated == 1)
                }
            })
            .await
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let lease = lease.clone();
        let this = self.clone_handle();
        Box::pin(async move {
            this.with_conn(|conn| {
                let lease = lease.clone();
                async move {
                    let updated = conn
                        .execute(
                            "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0 WHERE \
                             scope = ? AND key = ? AND fencing = ?",
                            (
                                lease.key().scope().as_str().to_owned(),
                                lease.key().key().to_owned(),
                                lease.fencing_token() as i64,
                            ),
                        )
                        .await?;
                    Ok(updated == 1)
                }
            })
            .await
        })
    }
}

impl TursoKvStorage {
    /// Cheap handle clone for `'static` futures: the clone shares the same
    /// underlying `turso::Database` (cloning `Database` is cheap and is the
    /// intended DI pattern for this SDK).
    fn clone_handle(&self) -> Arc<Self> {
        Arc::new(Self {
            db: self.db.clone(),
            allocator_db: self.allocator_db.clone(),
            mvcc: self.mvcc,
        })
    }
}

/// Transaction scope for [`TursoKvStorage`]: one dedicated connection held
/// under an explicit `BEGIN IMMEDIATE` (WAL) or `BEGIN CONCURRENT` (MVCC).
///
/// Conflict errors inside the transaction doom it (MVCC auto-rolls-back);
/// the caller retries the *whole* transaction. Dropping the handle without
/// finishing rolls back via connection drop in the core engine — callers
/// should still finish explicitly.
pub struct TursoTx {
    // Mutex-held across each op's await (audit B7-D03 residual): an op
    // that started before commit/rollback either completes inside the
    // transaction or observes `finished` under the lock — it can never
    // interleave after COMMIT in autocommit mode.
    conn: Arc<tokio::sync::Mutex<turso::Connection>>,
    finished: Arc<AtomicBool>,
    allocator_db: turso::Database,
}

// Owner drop closes admission for escaped operation futures (audit
// F8, Turso variant): unpolled futures fail typed under the conn lock
// instead of executing after the owner is gone.
impl Drop for TursoTx {
    fn drop(&mut self) {
        self.finished.store(true, Ordering::SeqCst);
    }
}

impl TursoKvStorage {
    async fn begin_tx(&self) -> Result<TursoTx, StorageError> {
        let begin_sql = if self.mvcc { "BEGIN CONCURRENT" } else { "BEGIN IMMEDIATE" };
        let mut last_err: Option<StorageError> = None;
        for attempt in 0..MAX_ATTEMPTS {
            let conn = self.db.connect().map_err(backend_err)?;
            let _ = conn.busy_timeout(BUSY_TIMEOUT);
            match conn.execute(begin_sql, ()).await {
                Ok(_) => {
                    return Ok(TursoTx {
                        conn: Arc::new(tokio::sync::Mutex::new(conn)),
                        finished: Arc::new(AtomicBool::new(false)),
                        allocator_db: self.allocator_db.clone(),
                    });
                }
                Err(err) => {
                    let retryable = is_conflict(&err);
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

impl crate::v2::TransactionalStorage for TursoKvStorage {
    type Error = StorageError;
    type Tx = TursoTx;

    fn begin(&self) -> BoxFuture<'static, Result<TursoTx, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move { this.begin_tx().await })
    }
}

impl crate::v2::Transaction for TursoTx {
    type Error = StorageError;

    fn commit(self) -> BoxFuture<'static, Result<(), StorageError>> {
        Box::pin(async move {
            let conn = self.conn.lock().await;
            self.finished.store(true, Ordering::SeqCst);
            conn.execute("COMMIT", ()).await.map_err(backend_err)?;
            Ok(())
        })
    }

    fn rollback(self) -> BoxFuture<'static, Result<(), StorageError>> {
        Box::pin(async move {
            let conn = self.conn.lock().await;
            self.finished.store(true, Ordering::SeqCst);
            // Idempotent: a conflict may already have auto-rolled-back the
            // transaction (MVCC), in which case ROLLBACK reports no active
            // transaction — that is a successful rollback.
            match conn.execute("ROLLBACK", ()).await {
                Ok(_) => Ok(()),
                Err(err) if err.to_string().contains("no transaction is active") => Ok(()),
                Err(err) => Err(backend_err(err)),
            }
        })
    }
}

impl KvStorage for TursoTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: true, transactions: true }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            let mut rows = conn
                .query(
                    "SELECT value FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
                    (scope, raw_key),
                )
                .await
                .map_err(backend_err)?;
            match rows.next().await.map_err(backend_err)? {
                Some(row) => match row.get_value(0).map_err(backend_err)? {
                    turso::Value::Blob(bytes) => Ok(Some(bytes)),
                    turso::Value::Null => Ok(None),
                    other => Err(backend_err(turso::Error::ConversionFailure(format!(
                        "teloxide_storage_v2.value must be BLOB or NULL, got {other:?}"
                    )))),
                },
                None => Ok(None),
            }
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            conn.execute(
                "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, ?, ?, 1) \
                 ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, version = version \
                 + 1",
                (key.scope().as_str().to_owned(), key.key().to_owned(), value),
            )
            .await
            .map_err(backend_err)?;
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            conn.execute(
                "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE scope = \
                 ? AND key = ? AND value IS NOT NULL",
                (scope, raw_key),
            )
            .await
            .map_err(backend_err)?;
            Ok(())
        })
    }
}

impl VersionedStorage for TursoTx {
    type Error = StorageError;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            let current =
                TursoKvStorage::read_current(&conn, &scope, &raw_key).await.map_err(backend_err)?;
            let observed = match current {
                Some((Some(value), version)) => Observed::Present {
                    value,
                    version: Version::new(0, key_owned, version.max(0) as u64),
                },
                Some((None, version)) => {
                    Observed::Absent { version: Version::new(0, key_owned, version.max(0) as u64) }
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
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            for _ in 0..4 {
                let inserted = conn
                    .execute(
                        "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES (?, \
                         ?, ?, 1) ON CONFLICT(scope, key) DO UPDATE SET value = excluded.value, \
                         version = teloxide_storage_v2.version + 1 WHERE \
                         teloxide_storage_v2.value IS NULL",
                        (key.scope().as_str().to_owned(), key.key().to_owned(), value.clone()),
                    )
                    .await
                    .map_err(backend_err)?;
                if inserted == 1 {
                    return Ok(InsertOutcome::Inserted);
                }
                if let Some((Some(existing), version)) =
                    TursoKvStorage::read_current(&conn, key.scope().as_str(), key.key())
                        .await
                        .map_err(backend_err)?
                {
                    return Ok(InsertOutcome::Existing {
                        value: existing,
                        version: Version::new(0, key.clone(), version.max(0) as u64),
                    });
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
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            let expected_version =
                expected.counter_for(0, &key_owned).and_then(|c| i64::try_from(c).ok());
            let updated = match expected_version {
                Some(expected_version) => conn
                    .execute(
                        "UPDATE teloxide_storage_v2 SET value = ?, version = version + 1 WHERE \
                         scope = ? AND key = ? AND version = ? AND value IS NOT NULL",
                        (value, scope.clone(), raw_key.clone(), expected_version),
                    )
                    .await
                    .map_err(backend_err)?,
                None => 0,
            };
            if updated == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            let current =
                TursoKvStorage::read_current(&conn, &scope, &raw_key).await.map_err(backend_err)?;
            Ok(TursoKvStorage::current_outcome(&key_owned, current))
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            let expected_version =
                expected.counter_for(0, &key_owned).and_then(|c| i64::try_from(c).ok());
            let updated = match expected_version {
                Some(expected_version) => conn
                    .execute(
                        "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE \
                         scope = ? AND key = ? AND version = ? AND value IS NOT NULL",
                        (scope.clone(), raw_key.clone(), expected_version),
                    )
                    .await
                    .map_err(backend_err)?,
                None => 0,
            };
            if updated == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            let current =
                TursoKvStorage::read_current(&conn, &scope, &raw_key).await.map_err(backend_err)?;
            Ok(TursoKvStorage::current_outcome(&key_owned, current))
        })
    }
}

impl LeaseStorage for TursoTx {
    type Error = StorageError;

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        let allocator_db = self.allocator_db.clone();
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            let deadline = deadline_unix_ms(ttl)?;
            let instant_deadline = checked_instant_deadline(ttl)?;
            let now = now_unix_ms();
            // Audit hunt D6: draw fencing from the durable allocator
            // (separate database, autocommit) so rollback of this
            // transaction — or another instance — can never reissue
            // the token. The allocator draw does not touch this
            // transaction's connection or write lock.
            let fencing = draw_fencing(&allocator_db).await?;
            let mut rows = conn
                .query(
                    "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, \
                     deadline_unix_ms) VALUES (?, ?, ?, ?) ON CONFLICT(scope, key) DO UPDATE SET \
                     fencing = excluded.fencing, deadline_unix_ms = excluded.deadline_unix_ms \
                     WHERE teloxide_storage_v2_leases.deadline_unix_ms <= ? RETURNING fencing",
                    (key.scope().as_str().to_owned(), key.key().to_owned(), fencing, deadline, now),
                )
                .await
                .map_err(backend_err)?;
            let lease = match rows.next().await.map_err(backend_err)? {
                Some(row) => {
                    let fencing: i64 = row.get(0).map_err(backend_err)?;
                    Some(Lease::from_parts(key.clone(), fencing.max(0) as u64, instant_deadline))
                }
                None => None,
            };
            Ok(lease)
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        let lease = lease.clone();
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            let deadline = deadline_unix_ms(ttl)?;
            let updated = conn
                .execute(
                    "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE scope = ? \
                     AND key = ? AND fencing = ? AND deadline_unix_ms > ?",
                    (
                        deadline,
                        lease.key().scope().as_str().to_owned(),
                        lease.key().key().to_owned(),
                        lease.fencing_token() as i64,
                        now_unix_ms(),
                    ),
                )
                .await
                .map_err(backend_err)?;
            Ok(updated == 1)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let conn = Arc::downgrade(&self.conn);
        let finished = Arc::clone(&self.finished);
        let lease = lease.clone();
        Box::pin(async move {
            let conn =
                conn.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            let conn = conn.lock().await;
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            let updated = conn
                .execute(
                    "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0 WHERE scope = ? \
                     AND key = ? AND fencing = ?",
                    (
                        lease.key().scope().as_str().to_owned(),
                        lease.key().key().to_owned(),
                        lease.fencing_token() as i64,
                    ),
                )
                .await
                .map_err(backend_err)?;
            Ok(updated == 1)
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
            .join(format!("teloxide-v2-turso-{tag}-{}-{n}.db", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    fn cleanup(path: &str) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{path}-wal"));
        let _ = std::fs::remove_file(format!("{path}.db-log"));
        let _ = std::fs::remove_file(format!("{path}-tshm"));
        let _ = std::fs::remove_file(format!("{path}.fencing"));
        let _ = std::fs::remove_file(format!("{path}.fencing-wal"));
    }

    #[tokio::test]
    async fn turso_insert_if_absent_exactly_one_wins() {
        let path = temp_db_path("insert");
        let storage = TursoKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        let first = storage.insert_if_absent(k.clone(), b"a".to_vec()).await.unwrap();
        assert!(matches!(first, InsertOutcome::Inserted));
        let second = storage.insert_if_absent(k.clone(), b"b".to_vec()).await.unwrap();
        match second {
            InsertOutcome::Existing { value, .. } => assert_eq!(value, b"a"),
            InsertOutcome::Inserted => panic!("second insert must not win"),
        }
        drop(storage);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_stale_version_token_cannot_overwrite_delete_recreate() {
        let path = temp_db_path("aba");
        let storage = TursoKvStorage::open(&path).await.unwrap();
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
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_lease_excludes_second_acquirer_and_fences_stale_holder() {
        let path = temp_db_path("lease");
        let storage = TursoKvStorage::open(&path).await.unwrap();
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
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_mvcc_concurrent_conditional_replace_exactly_one_applies() {
        let path = temp_db_path("mvcc");
        let storage = TursoKvStorage::open_mvcc(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"v1".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        let a = TursoKvStorage::open_mvcc(&path).await.unwrap();
        let (ra, rb) = tokio::join!(
            storage.replace_if_version(&k, version.clone(), b"a".to_vec()),
            a.replace_if_version(&k, version, b"b".to_vec()),
        );
        let ra = ra.unwrap();
        let rb = rb.unwrap();
        let applied = [ra, rb].iter().filter(|o| matches!(o, ConditionalOutcome::Applied)).count();
        assert_eq!(applied, 1, "exactly one conditional replace applies under MVCC");
        drop(storage);
        drop(a);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_persistence_survives_reopen() {
        let path = temp_db_path("reopen");
        {
            let storage = TursoKvStorage::open(&path).await.unwrap();
            let k = key("dialogue", "chat-1");
            storage.put(k, b"persisted".to_vec()).await.unwrap();
        }
        let reopened = TursoKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        assert_eq!(reopened.get(&k).await.unwrap().as_deref(), Some(b"persisted".as_slice()));
        drop(reopened);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_tx_commit_applies_and_rollback_discards() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-commit");
        let storage = TursoKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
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
        drop(storage);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_cross_instance_rollback_never_reissues_fencing() {
        // Hunt D6 residual twin (SQLite/PG pins): fencing uniqueness
        // across independent opens of the same database. Instance A
        // draws in a rolled-back tx; instance B must never reissue
        // that token (durable allocator in the sibling .fencing DB).
        use crate::v2::{LeaseStorage as _, Transaction as _, TransactionalStorage as _};
        let path = temp_db_path("tx-rollback-fencing-xinstance");
        let k = key("jobs", "job-rollback-xinstance");
        let rolled = {
            let a = TursoKvStorage::open(&path).await.unwrap();
            let tx = a.begin().await.unwrap();
            let rolled = tx
                .acquire(k.clone(), Duration::from_secs(30))
                .await
                .unwrap()
                .expect("tx acquire succeeds");
            tx.rollback().await.unwrap();
            rolled
        };

        let b = TursoKvStorage::open(&path).await.unwrap();
        let current = b
            .acquire(k.clone(), Duration::from_secs(30))
            .await
            .unwrap()
            .expect("second instance acquires after rollback");
        assert!(
            current.fencing_token() > rolled.fencing_token(),
            "cross-instance fencing must strictly increase across rollback ({} vs {})",
            current.fencing_token(),
            rolled.fencing_token()
        );
        assert!(!b.renew(&rolled, Duration::from_secs(30)).await.unwrap());
        assert!(!b.release(&rolled).await.unwrap());
        assert!(b.renew(&current, Duration::from_secs(30)).await.unwrap());
        assert!(b.release(&current).await.unwrap());
        drop(b);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_mvcc_concurrent_tx_conflict_then_whole_retry() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-mvcc");
        let storage = TursoKvStorage::open_mvcc(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"v1".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };

        let tx1 = storage.begin().await.unwrap();
        let tx2 = storage.begin().await.unwrap();
        tx1.replace_if_version(&k, version.clone(), b"winner".to_vec()).await.unwrap();
        tx1.commit().await.unwrap();
        // Loser: MVCC write-write conflict dooms the tx; rollback is clean.
        let loser = tx2.replace_if_version(&k, version, b"loser".to_vec()).await;
        let _ = tx2.rollback().await;
        assert!(
            loser.is_err()
                || storage.get(&k).await.unwrap().as_deref() == Some(b"winner".as_slice())
        );
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"winner".as_slice()));

        // Whole-transaction retry with a fresh token succeeds.
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        let tx3 = storage.begin().await.unwrap();
        let outcome = tx3.replace_if_version(&k, version, b"retried".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Applied));
        tx3.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"retried".as_slice()));
        drop(storage);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_op_started_before_commit_cannot_interleave_after_commit() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-interleave");
        let storage = TursoKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"committed".to_vec()).await.unwrap();

        // Hold the Tx connection mutex (in-module access): commit()
        // queues on the lock first, the escaped put() second (tokio
        // Mutex is FIFO-fair). Releasing the holder lets commit run;
        // the escaped op then acquires the lock, observes `finished`,
        // and must fail typed instead of executing in autocommit.
        let holder_conn = tx.conn.clone();
        let holder_guard = holder_conn.lock().await;
        let pending = tx.put(k.clone(), b"escaped".to_vec());
        let commit_task = tokio::spawn(async move { tx.commit().await });
        tokio::task::yield_now().await;
        let pending_task = tokio::spawn(pending);
        drop(holder_guard);
        commit_task.await.unwrap().unwrap();
        assert!(pending_task.await.unwrap().is_err(), "escaped op must fail typed after commit");
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"committed".as_slice()));

        // Escaped-op after finish (created before rollback, polled after):
        let tx = storage.begin().await.unwrap();
        let pending = tx.put(k.clone(), b"escaped".to_vec());
        tx.rollback().await.unwrap();
        assert!(pending.await.is_err(), "escaped op must fail typed after rollback");

        // Owner drop (F8): retained unpolled op must fail typed too.
        let tx = storage.begin().await.unwrap();
        let pending = tx.put(k.clone(), b"escaped".to_vec());
        drop(tx);
        assert!(pending.await.is_err(), "retained op after owner drop must fail typed");
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"committed".as_slice()));
        drop(storage);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_unpolled_future_performs_no_mutation() {
        let path = temp_db_path("unpolled");
        let storage = TursoKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        drop(storage.put(k.clone(), b"never".to_vec()));
        assert_eq!(storage.get(&k).await.unwrap(), None);
        drop(storage);
        cleanup(&path);
    }
}
