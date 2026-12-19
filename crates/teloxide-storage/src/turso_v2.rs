//! Native Turso implementation of the Storage V2 contracts.
//!
//! Uses the real embedded `turso` Rust SDK (pinned `=0.9.0-pre.10`), not SQLite
//! or libSQL compatibility layers. The opened [`turso::Database`] handle is
//! cloned into the storage and shared by all components; every operation
//! uses a fresh `connect()` (no global `Mutex<Connection>`).
//!
//! Concurrency model (covered by native backend tests):
//! - Default WAL mode is single-writer: a competing writer gets a typed
//!   `Error::Busy` unless `busy_timeout` applies; we set a 5s busy timeout per
//!   connection and retry conflict failures with backoff.
//! - MVCC mode (`open_mvcc`) gives snapshot isolation with eager write-write
//!   conflicts. The binding surfaces conflicts as the untyped
//!   `Error("Write-write conflict")` (plus `BusySnapshot`); both are treated as
//!   retryable at the statement level. Single-statement conditional operations
//!   never hold transactions open, which also keeps the binding's lazy
//!   dangling-transaction rollback hazard out of play: no operation here leaves
//!   a transaction dangling on a pooled connection.
//! - Multiprocess access is not claimed: default Turso rejects a second process
//!   on the same file, and experimental multiprocess WAL is mutually exclusive with
//!   MVCC. See the [storage README](https://github.com/Telorite/telorite/tree/next/crates/teloxide-storage)
//!   for backend capabilities.

use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use futures::{
    future::BoxFuture,
    lock::{Mutex, OwnedMutexGuard},
};

use crate::v2::{
    deadline_unix_ms, now_unix_ms, Capabilities, ConditionalOutcome, InsertOutcome, KvStorage,
    Lease, LeaseStorage, Observed, ScopedKey, StorageError, TxVersions, Version, VersionedStorage,
};

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_ATTEMPTS: usize = 5;
const WAL_FENCING_RANGE: i64 = 1 << 20;
const FENCING_EXHAUSTED: StorageError =
    StorageError::Unsupported("lease fencing token space exhausted");

async fn read_fencing(conn: &turso::Connection) -> Result<i64, turso::Error> {
    let mut rows = conn
        .query("SELECT high_water FROM teloxide_storage_v2_fencing WHERE singleton = 1", ())
        .await?;
    let high_water: i64 = rows
        .next()
        .await?
        .ok_or_else(|| {
            turso::Error::ConversionFailure("missing Storage V2 fencing allocator".into())
        })?
        .get(0)?;
    if high_water < 0 {
        return Err(turso::Error::ConversionFailure(
            "negative Storage V2 fencing watermark".into(),
        ));
    }
    Ok(high_water)
}

async fn reserve_fencing(conn: &turso::Connection, count: i64) -> Result<(i64, i64), turso::Error> {
    let before = read_fencing(conn).await?;
    let after = before + count.min(i64::MAX - before);
    if after != before {
        let changed = conn
            .execute(
                "UPDATE teloxide_storage_v2_fencing SET high_water = ?
             WHERE singleton = 1 AND high_water = ?",
                (after, before),
            )
            .await?;
        if changed != 1 {
            return Err(turso::Error::BusySnapshot("Storage V2 fencing allocator changed".into()));
        }
    }
    Ok((before, after))
}

// A shard orders acquisition for the same key across independently
// opened SDK handles without relying on path identity. It is not held
// for transaction lifetime, and ordinary KV operations never use it.
async fn lock_mvcc_lease_acquisition(key: &ScopedKey) -> futures::lock::MutexGuard<'static, ()> {
    use std::{
        hash::{DefaultHasher, Hash, Hasher},
        sync::OnceLock,
    };
    const SHARDS: usize = 128;
    static GATES: OnceLock<[Mutex<()>; SHARDS]> = OnceLock::new();
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    GATES.get_or_init(|| std::array::from_fn(|_| Mutex::new(())))
        [(hash.finish() % SHARDS as u64) as usize]
        .lock()
        .await
}

async fn allocate_mvcc_fencing(db: &turso::Database) -> Result<i64, StorageError> {
    let mut last_err = StorageError::VersionConflict;
    for attempt in 0..MAX_ATTEMPTS {
        let conn = db.connect().map_err(backend_err)?;
        let outcome = async {
            conn.execute("BEGIN CONCURRENT", ()).await?;
            let (before, token) = reserve_fencing(&conn, 1).await?;
            if token == before {
                conn.execute("ROLLBACK", ()).await?;
                return Ok(Err(FENCING_EXHAUSTED));
            }
            conn.execute("COMMIT", ()).await?;
            Ok::<_, turso::Error>(Ok(token))
        }
        .await;
        // A failed allocator attempt must relinquish its snapshot
        // before any retries. This connection is dedicated and unpooled.
        drop(conn);
        match outcome {
            Ok(token) => return token,
            Err(error) if is_conflict(&error) => last_err = backend_err(error),
            Err(error) => return Err(backend_err(error)),
        }
        tokio::time::sleep(Duration::from_millis(1 << attempt)).await;
    }
    Err(last_err)
}

fn lease_deadlines(ttl: Duration) -> Result<(i64, i64, Instant), StorageError> {
    let now = now_unix_ms();
    let deadline = deadline_unix_ms(now, ttl)?;
    let local_deadline = Instant::now()
        .checked_add(ttl)
        .ok_or(StorageError::Unsupported("lease ttl out of representable range"))?;
    Ok((now, deadline, local_deadline))
}

async fn acquire_fenced(
    conn: &turso::Connection,
    key: ScopedKey,
    (now, deadline, local_deadline): (i64, i64, Instant),
    fencing: i64,
) -> Result<Option<Lease>, turso::Error> {
    let mut rows = conn
        .query(
            "INSERT INTO teloxide_storage_v2_leases (scope, key, fencing, deadline_unix_ms)
         VALUES (?, ?, ?, ?) ON CONFLICT(scope, key) DO UPDATE SET
         fencing = excluded.fencing, deadline_unix_ms = excluded.deadline_unix_ms
         WHERE teloxide_storage_v2_leases.deadline_unix_ms <= ?
         AND teloxide_storage_v2_leases.fencing < excluded.fencing RETURNING fencing",
            (key.scope().as_str(), key.key(), fencing, deadline, now),
        )
        .await?;
    let granted = rows.next().await?.is_some();
    // Step the RETURNING statement to completion before committing or
    // sending a result to the caller.
    if granted && rows.next().await?.is_some() {
        return Err(turso::Error::ConversionFailure(
            "multiple Storage V2 lease rows returned".into(),
        ));
    }
    Ok(granted.then(|| Lease::from_parts(key, fencing as u64, local_deadline)))
}

struct WalFencingRange {
    last: AtomicI64,
    end: i64,
}

impl WalFencingRange {
    fn new(start: i64, end: i64) -> Self {
        Self { last: AtomicI64::new(start), end }
    }

    fn draw(&self) -> Result<i64, StorageError> {
        // The owning transaction's operation gate serializes these draws.
        let previous = self.last.load(Ordering::Relaxed);
        if previous >= self.end {
            return Err(FENCING_EXHAUSTED);
        }
        let token = previous + 1;
        self.last.store(token, Ordering::Relaxed);
        Ok(token)
    }
}

/// Turso-backed V2 storage (KV + versioned CAS + leases).
pub struct TursoKvStorage {
    db: turso::Database,
    mvcc: bool,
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
        let db = turso::Builder::new_local(path)
            .experimental_multiprocess_wal(false)
            .build()
            .await
            .map_err(backend_err)?;
        let storage = Arc::new(Self { db, mvcc });
        if mvcc {
            storage
                .with_conn(|conn| async move {
                    conn.pragma_update("journal_mode", "mvcc").await?;
                    Ok(())
                })
                .await?;
        }
        // Opening an existing file without requesting a mode change can
        // still give us an MVCC database. Select the transaction protocol
        // from the engine's active mode rather than the constructor name.
        let effective_mvcc = storage
            .with_conn(|conn| async move {
                let mut rows = conn.query("PRAGMA journal_mode", ()).await?;
                let mode: String = rows
                    .next()
                    .await?
                    .ok_or_else(|| turso::Error::ConversionFailure("missing journal_mode".into()))?
                    .get(0)?;
                Ok(mode.eq_ignore_ascii_case("mvcc"))
            })
            .await?;
        if mvcc && !effective_mvcc {
            return Err(StorageError::Unsupported("Turso did not enable MVCC"));
        }
        let storage = Arc::new(Self { db: storage.db.clone(), mvcc: effective_mvcc });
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
                conn.execute(
                    "CREATE TABLE IF NOT EXISTS teloxide_storage_v2_fencing (
                        singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                        high_water INTEGER NOT NULL CHECK (typeof(high_water) = 'integer' AND \
                     high_water >= 0)
                    )",
                    (),
                )
                .await?;
                conn.execute(
                    "INSERT INTO teloxide_storage_v2_fencing (singleton, high_water)
                     SELECT 1, (SELECT max(0, coalesce(max(fencing), 0)) FROM \
                     teloxide_storage_v2_leases)
                     WHERE NOT EXISTS (SELECT 1 FROM teloxide_storage_v2_fencing WHERE singleton = \
                     1)
                     ON CONFLICT(singleton) DO NOTHING",
                    (),
                )
                .await?;
                Ok(())
            })
            .await?;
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

    fn decode_value(value: turso::Value) -> Result<Option<Vec<u8>>, turso::Error> {
        match value {
            turso::Value::Blob(bytes) => Ok(Some(bytes)),
            turso::Value::Null => Ok(None),
            _ => Err(turso::Error::ConversionFailure("storage value must be BLOB or NULL".into())),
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
                let value = Self::decode_value(row.get_value(0)?)?;
                Ok(Some((value, row.get::<i64>(1)?)))
            }
            None => Ok(None),
        }
    }

    fn current_outcome(
        key: &ScopedKey,
        row: Option<(Option<Vec<u8>>, i64)>,
        versions: Option<&TxVersions>,
    ) -> ConditionalOutcome {
        ConditionalOutcome::Changed {
            current: row.and_then(|(value, version)| {
                value.map(|v| {
                    let version = version.max(0) as u64;
                    let token = match versions {
                        Some(versions) => versions.issue(0, key.clone(), version),
                        None => Version::new(0, key.clone(), version),
                    };
                    (v, token)
                })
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
                        Some(row) => Self::decode_value(row.get_value(0)?),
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

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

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
                    Ok(Self::current_outcome(&key_owned, current, None))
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
                    Ok(Self::current_outcome(&key_owned, current, None))
                }
            })
            .await
        })
    }
}

impl LeaseStorage for TursoKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move {
            if !this.mvcc {
                let preflight = lease_deadlines(ttl)?;
                return this
                    .with_conn(|conn| {
                        let key = key.clone();
                        async move {
                            conn.execute("BEGIN IMMEDIATE", ()).await?;
                            let (before, token) = reserve_fencing(&conn, 1).await?;
                            if token == before {
                                conn.execute("ROLLBACK", ()).await?;
                                return Ok(Err(FENCING_EXHAUSTED));
                            }
                            // Sample positive TTL after the writer lock in
                            // each attempt; neither waiting nor backoff
                            // consumes the lease. Zero keeps its old cutoff.
                            let deadlines = if ttl.is_zero() {
                                preflight
                            } else {
                                match lease_deadlines(ttl) {
                                    Ok(deadlines) => deadlines,
                                    Err(error) => {
                                        conn.execute("ROLLBACK", ()).await?;
                                        return Ok(Err(error));
                                    }
                                }
                            };
                            let lease = acquire_fenced(&conn, key, deadlines, token).await?;
                            conn.execute(if lease.is_some() { "COMMIT" } else { "ROLLBACK" }, ())
                                .await?;
                            Ok(Ok(lease))
                        }
                    })
                    .await?;
            }
            lease_deadlines(ttl)?;
            this.with_conn(|conn| {
                let key = key.clone();
                let db = this.db.clone();
                async move {
                    // with_conn retries SQL conflicts after this future
                    // drops the shard. Each attempt gets a fresh token.
                    let _guard = lock_mvcc_lease_acquisition(&key).await;
                    let token = match allocate_mvcc_fencing(&db).await {
                        Ok(token) => token,
                        Err(error) => return Ok(Err(error)),
                    };
                    let deadlines = match lease_deadlines(ttl) {
                        Ok(deadlines) => deadlines,
                        Err(err) => return Ok(Err(err)),
                    };
                    Ok(Ok(acquire_fenced(&conn, key, deadlines, token).await?))
                }
            })
            .await?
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
            this.with_conn(|conn| {
                let lease = lease.clone();
                async move {
                    let now = now_unix_ms();
                    let deadline = match deadline_unix_ms(now, ttl) {
                        Ok(deadline) => deadline,
                        Err(err) => return Ok(Err(err)),
                    };
                    let updated = conn
                        .execute(
                            "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE \
                             scope = ? AND key = ? AND fencing = ? AND deadline_unix_ms > ?",
                            (
                                deadline,
                                lease.key().scope().as_str().to_owned(),
                                lease.key().key().to_owned(),
                                lease.fencing_token() as i64,
                                now,
                            ),
                        )
                        .await?;
                    Ok(Ok(updated == 1))
                }
            })
            .await?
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
        Arc::new(Self { db: self.db.clone(), mvcc: self.mvcc })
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
    state: Arc<TursoTxState>,
}

struct TursoTxState {
    versions: TxVersions,
    conn: turso::Connection,
    db: turso::Database,
    gate: Arc<Mutex<()>>,
    closing: AtomicBool,
    wal_fencing: Option<WalFencingRange>,
}

struct TursoTxOperation {
    state: Arc<TursoTxState>,
    _guard: OwnedMutexGuard<()>,
}

impl std::ops::Deref for TursoTxOperation {
    type Target = turso::Connection;

    fn deref(&self) -> &Self::Target {
        &self.state.conn
    }
}

impl TursoTx {
    fn operation(
        &self,
    ) -> impl Future<Output = Result<TursoTxOperation, StorageError>> + Send + 'static {
        let state = Arc::downgrade(&self.state);
        let gate = Arc::clone(&self.state.gate);
        async move {
            // While waiting, only the gate is kept alive, not the database
            // connection. Finalization closes admission before waiting.
            let guard = gate.lock_owned().await;
            let state =
                state.upgrade().ok_or(StorageError::Unsupported("transaction already finished"))?;
            if state.closing.load(Ordering::Acquire) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            // An MVCC conflict can already have ended the transaction. An
            // operation on that handle must not silently run in autocommit.
            if state.conn.is_autocommit().map_err(backend_err)? {
                return Err(StorageError::VersionConflict);
            }
            Ok(TursoTxOperation { state, _guard: guard })
        }
    }
}

impl Drop for TursoTx {
    fn drop(&mut self) {
        self.state.closing.store(true, Ordering::Release);
    }
}

impl TursoKvStorage {
    async fn begin_tx(&self) -> Result<TursoTx, StorageError> {
        let mut last_err = StorageError::VersionConflict;
        for attempt in 0..MAX_ATTEMPTS {
            let conn = self.db.connect().map_err(backend_err)?;
            let _ = conn.busy_timeout(BUSY_TIMEOUT);
            match self.begin_native(&conn).await {
                Ok(Some(wal_fencing)) => {
                    return Ok(TursoTx {
                        state: Arc::new(TursoTxState {
                            versions: TxVersions::default(),
                            conn,
                            db: self.db.clone(),
                            gate: Arc::new(Mutex::new(())),
                            closing: AtomicBool::new(false),
                            wal_fencing,
                        }),
                    });
                }
                Ok(None) => last_err = StorageError::VersionConflict,
                Err(err) if is_conflict(&err) => last_err = backend_err(err),
                Err(err) => return Err(backend_err(err)),
            }
            // A dedicated connection can still hold a transaction after an
            // error. Drop it before retrying instead of waiting on ourselves.
            drop(conn);
            tokio::time::sleep(Duration::from_millis(1 << attempt.min(4))).await;
        }
        Err(last_err)
    }

    // Outer None requests a retry; inner None denotes a native MVCC Tx.
    async fn begin_native(
        &self,
        conn: &turso::Connection,
    ) -> Result<Option<Option<WalFencingRange>>, turso::Error> {
        if self.mvcc {
            conn.execute("BEGIN CONCURRENT", ()).await?;
            return Ok(Some(None));
        }
        conn.execute("BEGIN IMMEDIATE", ()).await?;
        let (start, end) = reserve_fencing(conn, WAL_FENCING_RANGE).await?;
        if start != end {
            conn.execute("COMMIT", ()).await?;
            conn.execute("BEGIN IMMEDIATE", ()).await?;
            if read_fencing(conn).await? != end {
                // Starting with an older range would be invalid even if the
                // intervening writer rolled back its own lease.
                conn.execute("ROLLBACK", ()).await?;
                return Ok(None);
            }
        }
        Ok(Some(Some(WalFencingRange::new(start, end))))
    }
}

impl crate::v2::TransactionalStorage for TursoKvStorage {
    type Error = StorageError;
    type Tx = TursoTx;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn begin(&self) -> BoxFuture<'static, Result<TursoTx, StorageError>> {
        let this = self.clone_handle();
        Box::pin(async move { this.begin_tx().await })
    }
}

impl crate::v2::Transaction for TursoTx {
    type Error = StorageError;

    fn commit(self) -> BoxFuture<'static, Result<(), StorageError>> {
        let state = Arc::clone(&self.state);
        drop(self);
        Box::pin(async move {
            let _guard = Arc::clone(&state.gate).lock_owned().await;
            if state.conn.is_autocommit().map_err(backend_err)? {
                return Err(StorageError::VersionConflict);
            }
            state.conn.execute("COMMIT", ()).await.map_err(backend_err)?;
            state.versions.mark_committed();
            Ok(())
        })
    }

    fn rollback(self) -> BoxFuture<'static, Result<(), StorageError>> {
        let state = Arc::clone(&self.state);
        drop(self);
        Box::pin(async move {
            let _guard = Arc::clone(&state.gate).lock_owned().await;
            // A conflict may already have rolled back the MVCC transaction.
            // Retain the backend's idempotent no-active-transaction handling.
            match state.conn.execute("ROLLBACK", ()).await {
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
        Capabilities { versioned_cas: true, leases: true, transactions: false }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let operation = self.operation();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        Box::pin(async move {
            let conn = operation.await?;
            let mut rows = conn
                .query(
                    "SELECT value FROM teloxide_storage_v2 WHERE scope = ? AND key = ?",
                    (scope, raw_key),
                )
                .await
                .map_err(backend_err)?;
            match rows.next().await.map_err(backend_err)? {
                Some(row) => TursoKvStorage::decode_value(row.get_value(0).map_err(backend_err)?)
                    .map_err(backend_err),
                None => Ok(None),
            }
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let operation = self.operation();
        Box::pin(async move {
            let conn = operation.await?;
            conn.state.versions.note_write(&key);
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
        let operation = self.operation();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key = key.clone();
        Box::pin(async move {
            let conn = operation.await?;
            let newly_registered = conn.state.versions.note_write(&key);
            let removed = conn
                .execute(
                    "UPDATE teloxide_storage_v2 SET value = NULL, version = version + 1 WHERE \
                     scope = ? AND key = ? AND value IS NOT NULL",
                    (scope, raw_key),
                )
                .await
                .map_err(backend_err)?;
            if removed == 0 {
                conn.state.versions.clear_no_write(&key, newly_registered);
            }
            Ok(())
        })
    }
}

impl VersionedStorage for TursoTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let operation = self.operation();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let conn = operation.await?;
            let current =
                TursoKvStorage::read_current(&conn, &scope, &raw_key).await.map_err(backend_err)?;
            let observed = match current {
                Some((Some(value), version)) => Observed::Present {
                    value,
                    version: conn.state.versions.issue(0, key_owned, version.max(0) as u64),
                },
                Some((None, version)) => Observed::Absent {
                    version: conn.state.versions.issue(0, key_owned, version.max(0) as u64),
                },
                None => Observed::Absent { version: conn.state.versions.issue(0, key_owned, 0) },
            };
            Ok(observed)
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let operation = self.operation();
        Box::pin(async move {
            let conn = operation.await?;
            for _ in 0..4 {
                let newly_registered = conn.state.versions.note_write(&key);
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
                conn.state.versions.clear_no_write(&key, newly_registered);
                if let Some((Some(existing), version)) =
                    TursoKvStorage::read_current(&conn, key.scope().as_str(), key.key())
                        .await
                        .map_err(backend_err)?
                {
                    return Ok(InsertOutcome::Existing {
                        value: existing,
                        version: conn.state.versions.issue(0, key.clone(), version.max(0) as u64),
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
        let operation = self.operation();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let conn = operation.await?;
            let expected_version = expected
                .counter_for_tx(0, &key_owned, Some(&conn.state.versions))
                .and_then(|c| i64::try_from(c).ok());
            let newly_registered =
                expected_version.is_some() && conn.state.versions.note_write(&key_owned);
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
            if updated == 0 {
                conn.state.versions.clear_no_write(&key_owned, newly_registered);
            }
            if updated == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            let current =
                TursoKvStorage::read_current(&conn, &scope, &raw_key).await.map_err(backend_err)?;
            Ok(TursoKvStorage::current_outcome(&key_owned, current, Some(&conn.state.versions)))
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let operation = self.operation();
        let scope = key.scope().as_str().to_owned();
        let raw_key = key.key().to_owned();
        let key_owned = key.clone();
        Box::pin(async move {
            let conn = operation.await?;
            let expected_version = expected
                .counter_for_tx(0, &key_owned, Some(&conn.state.versions))
                .and_then(|c| i64::try_from(c).ok());
            let newly_registered =
                expected_version.is_some() && conn.state.versions.note_write(&key_owned);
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
            if updated == 0 {
                conn.state.versions.clear_no_write(&key_owned, newly_registered);
            }
            if updated == 1 {
                return Ok(ConditionalOutcome::Applied);
            }
            let current =
                TursoKvStorage::read_current(&conn, &scope, &raw_key).await.map_err(backend_err)?;
            Ok(TursoKvStorage::current_outcome(&key_owned, current, Some(&conn.state.versions)))
        })
    }
}

impl LeaseStorage for TursoTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let operation = self.operation();
        Box::pin(async move {
            let conn = operation.await?;
            if let Some(range) = &conn.state.wal_fencing {
                let deadlines = lease_deadlines(ttl)?;
                let token = range.draw()?;
                return acquire_fenced(&conn, key, deadlines, token).await.map_err(backend_err);
            }
            lease_deadlines(ttl)?;
            let _guard = lock_mvcc_lease_acquisition(&key).await;
            let token = allocate_mvcc_fencing(&conn.state.db).await?;
            acquire_fenced(&conn, key, lease_deadlines(ttl)?, token).await.map_err(backend_err)
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let operation = self.operation();
        let lease = lease.clone();
        Box::pin(async move {
            let conn = operation.await?;
            let updated = conn
                .execute(
                    "UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = ? WHERE scope = ? \
                     AND key = ? AND fencing = ? AND deadline_unix_ms > ?",
                    (
                        deadline_unix_ms(now_unix_ms(), ttl)?,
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
        let operation = self.operation();
        let lease = lease.clone();
        Box::pin(async move {
            let conn = operation.await?;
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
    #[tokio::test]
    async fn cas_rejects_aborted_transaction_versions() {
        for mvcc in [false, true] {
            let path = temp_db_path(if mvcc { "tx-cas-mvcc" } else { "tx-cas-wal" });
            let storage = if mvcc {
                TursoKvStorage::open_mvcc(&path).await.unwrap()
            } else {
                TursoKvStorage::open(&path).await.unwrap()
            };
            crate::v2::transaction_version_contract(&*storage, &Scope::new("tx-cas").unwrap())
                .await;
            drop(storage);
            cleanup(&path);
        }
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
            .join(format!("teloxide-v2-turso-{tag}-{}-{n}.db", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    fn cleanup(path: &str) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{path}-wal"));
        let _ = std::fs::remove_file(format!("{path}.db-log"));
        let _ = std::fs::remove_file(format!("{path}-tshm"));
    }

    #[tokio::test]
    async fn turso_capability_views_match_in_wal_and_mvcc() {
        use crate::v2::{capability_contract, Transaction, TransactionalStorage};

        for mvcc in [false, true] {
            let path = temp_db_path("capabilities");
            let storage = TursoKvStorage::open_inner(&path, mvcc).await.unwrap();
            capability_contract::assert_all_backend_views(&*storage, true);
            let tx = storage.begin().await.unwrap();
            capability_contract::assert_transaction_views(&tx, true);
            tx.rollback().await.unwrap();
            drop(storage);
            cleanup(&path);
        }
    }

    #[tokio::test]
    async fn invalid_persisted_value_is_not_absent_on_any_read_path() {
        use crate::v2::{Transaction, TransactionalStorage};

        for mvcc in [false, true] {
            let path = temp_db_path("value-kind");
            let storage = TursoKvStorage::open_inner(&path, mvcc).await.unwrap();
            let invalid = key("dialogue", "invalid");
            let tombstone = key("dialogue", "tombstone");
            let blob = key("dialogue", "blob");
            let missing = key("dialogue", "missing");
            let conn = storage.db.connect().unwrap();
            conn.execute(
                "INSERT INTO teloxide_storage_v2 (scope, key, value, version) VALUES
                 ('dialogue', 'invalid', 'synthetic-text', 1),
                 ('dialogue', 'tombstone', NULL, 1)",
                (),
            )
            .await
            .unwrap();
            drop(conn);
            storage.put(blob.clone(), vec![1, 2]).await.unwrap();

            let assert_conversion = |err: StorageError| {
                let StorageError::Backend(err) = err else { panic!("expected backend error") };
                assert!(matches!(
                    err.downcast_ref::<turso::Error>(),
                    Some(turso::Error::ConversionFailure(_))
                ));
                assert!(!err.to_string().contains("synthetic-text"));
            };
            assert_conversion(storage.get(&invalid).await.unwrap_err());
            assert_conversion(storage.observe(&invalid).await.unwrap_err());
            assert_eq!(storage.get(&tombstone).await.unwrap(), None);
            assert_eq!(storage.get(&missing).await.unwrap(), None);
            assert_eq!(storage.get(&blob).await.unwrap(), Some(vec![1, 2]));

            let tx = storage.begin().await.unwrap();
            assert_conversion(tx.get(&invalid).await.unwrap_err());
            assert_conversion(tx.observe(&invalid).await.unwrap_err());
            assert_eq!(tx.get(&tombstone).await.unwrap(), None);
            assert_eq!(tx.get(&missing).await.unwrap(), None);
            assert_eq!(tx.get(&blob).await.unwrap(), Some(vec![1, 2]));
            tx.rollback().await.unwrap();
            drop(storage);
            cleanup(&path);
        }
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
    async fn turso_wal_fencing_survives_rollback_drop_and_reopen() {
        use crate::v2::{Transaction, TransactionalStorage};

        let path = temp_db_path("wal-fencing-rollback");
        let storage = TursoKvStorage::open(&path).await.unwrap();
        let other = TursoKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "maintenance");
        let ttl = Duration::from_secs(60);
        let tx = storage.begin().await.unwrap();
        let first = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
        tx.rollback().await.unwrap();

        let tx = other.begin().await.unwrap();
        let second = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        drop(tx);
        drop(other);
        drop(storage);

        let reopened = TursoKvStorage::open(&path).await.unwrap();
        let third = reopened.acquire(k, ttl).await.unwrap().unwrap();
        assert!(third.fencing_token() > second.fencing_token());
        drop(reopened);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_fencing_seeds_legacy_database_in_wal_and_mvcc() {
        use crate::v2::{Transaction, TransactionalStorage};

        for mvcc in [false, true] {
            let path = temp_db_path("wal-fencing-legacy");
            let db = turso::Builder::new_local(&path).build().await.unwrap();
            let conn = db.connect().unwrap();
            conn.execute(
                "CREATE TABLE teloxide_storage_v2_leases (
                    scope TEXT NOT NULL, key TEXT NOT NULL, fencing INTEGER NOT NULL,
                    deadline_unix_ms INTEGER NOT NULL, PRIMARY KEY (scope, key))",
                (),
            )
            .await
            .unwrap();
            let previous = 42_000_000i64;
            conn.execute(
                "INSERT INTO teloxide_storage_v2_leases VALUES ('jobs', 'maintenance', ?, 0)",
                (previous,),
            )
            .await
            .unwrap();
            drop(conn);
            drop(db);

            let storage = TursoKvStorage::open_inner(&path, mvcc).await.unwrap();
            let tx = storage.begin().await.unwrap();
            let lease = tx
                .acquire(key("jobs", "maintenance"), Duration::from_secs(60))
                .await
                .unwrap()
                .unwrap();
            assert!(lease.fencing_token() > previous as u64);
            tx.commit().await.unwrap();
            drop(storage);
            cleanup(&path);
        }
    }

    #[tokio::test]
    async fn turso_wal_exhausted_fencing_does_not_disable_kv() {
        use crate::v2::{Transaction, TransactionalStorage};

        let path = temp_db_path("wal-fencing-exhausted");
        let storage = TursoKvStorage::open(&path).await.unwrap();
        let conn = storage.db.connect().unwrap();
        conn.execute(
            "UPDATE teloxide_storage_v2_fencing SET high_water = ? WHERE singleton = 1",
            (i64::MAX - 1,),
        )
        .await
        .unwrap();
        drop(conn);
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
        drop(storage);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_lease_ttl_starts_after_writer_wait() {
        use std::{future::poll_fn, task::Poll};

        let path = temp_db_path("lease-writer-wait");
        let storage = TursoKvStorage::open(&path).await.unwrap();
        let k = key("jobs", "writer-wait");
        let ttl = Duration::from_millis(40);
        let writer = storage.db.connect().unwrap();
        writer.execute("BEGIN IMMEDIATE", ()).await.unwrap();
        let mut acquire = storage.acquire(k.clone(), ttl);
        poll_fn(|cx| {
            assert!(acquire.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        tokio::time::sleep(ttl * 2).await;
        let release_started = Instant::now();
        let release_started_ms = now_unix_ms();
        writer.execute("ROLLBACK", ()).await.unwrap();
        drop(writer);
        let first =
            tokio::time::timeout(Duration::from_secs(5), acquire).await.unwrap().unwrap().unwrap();
        // Compare with the time when the writer began to unlock, not the
        // time the result arrives: a slow commit can consume the new TTL.
        assert!(first.expires_at() > release_started);
        let reader = storage.db.connect().unwrap();
        let mut rows = reader
            .query(
                "SELECT deadline_unix_ms FROM teloxide_storage_v2_leases WHERE scope = 'jobs' AND \
                 key = 'writer-wait'",
                (),
            )
            .await
            .unwrap();
        let wall_deadline: i64 = rows.next().await.unwrap().unwrap().get(0).unwrap();
        drop(rows);
        drop(reader);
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
    async fn turso_reads_and_reopens_a_checkpointed_084_fixture() {
        let path = temp_db_path("checkpointed-084");
        // Test a scratch copy; opening a database can create sidecars or
        // change its header, so never open the committed fixture directly.
        std::fs::write(&path, include_bytes!("../tests/fixtures/turso-0.8.4.db")).unwrap();

        let alpha = key("fixture-scope", "alpha");
        let beta = key("fixture-scope", "beta");
        for _ in 0..2 {
            let storage = TursoKvStorage::open(&path).await.unwrap();
            assert_eq!(
                storage.get(&alpha).await.unwrap().as_deref(),
                Some(b"hello-084".as_slice())
            );
            assert_eq!(
                storage.get(&beta).await.unwrap().as_deref(),
                Some(b"second-value-084".as_slice())
            );
            drop(storage);
        }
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
    async fn turso_tx_releases_dedicated_connection_without_polling_escaped_operations() {
        use crate::v2::{Transaction, TransactionalStorage};
        for mvcc in [false, true] {
            let path = temp_db_path("tx-dedicated");
            let storage = TursoKvStorage::open_inner(&path, mvcc).await.unwrap();
            let key = key("dialogue", "chat-1");
            storage.put(key.clone(), b"base".to_vec()).await.unwrap();
            for finish in ["drop", "rollback", "commit", "cancel-commit"] {
                let tx = storage.begin().await.unwrap();
                tx.put(key.clone(), finish.as_bytes().to_vec()).await.unwrap();
                let state = Arc::downgrade(&tx.state);
                let late_put = tx.put(key.clone(), b"unexpected".to_vec());
                let late_observe = tx.observe(&key);
                match finish {
                    "drop" => drop(tx),
                    "rollback" => tx.rollback().await.unwrap(),
                    "commit" => tx.commit().await.unwrap(),
                    "cancel-commit" => drop(tx.commit()),
                    _ => unreachable!(),
                }
                assert!(
                    state.upgrade().is_none(),
                    "mvcc={mvcc} {finish}: escaped future kept the connection"
                );

                // Use a fresh transaction, including a write, before polling
                // either escaped future. This also proves WAL writer-lock
                // release and MVCC write ownership release.
                tokio::time::timeout(Duration::from_secs(2), async {
                    let next = storage.begin().await.unwrap();
                    let expected = if matches!(finish, "commit" | "cancel-commit") {
                        b"commit".as_slice()
                    } else {
                        b"base".as_slice()
                    };
                    assert_eq!(
                        next.get(&key).await.unwrap().as_deref(),
                        Some(expected),
                        "mvcc={mvcc} {finish}"
                    );
                    next.put(key.clone(), b"check-write".to_vec()).await.unwrap();
                    next.rollback().await.unwrap();
                })
                .await
                .expect("fresh transaction must not wait on the dropped handle");
                assert!(matches!(late_put.await, Err(StorageError::Unsupported(_))));
                assert!(matches!(late_observe.await, Err(StorageError::Unsupported(_))));
            }
            drop(storage);
            cleanup(&path);
        }
    }

    #[tokio::test]
    async fn turso_tx_waiting_operation_does_not_keep_dropped_connection_alive() {
        use crate::v2::{Transaction, TransactionalStorage};
        let path = temp_db_path("tx-waiter");
        let storage = TursoKvStorage::open(&path).await.unwrap();
        let k = key("dialogue", "chat-1");
        let tx = storage.begin().await.unwrap();
        let state = Arc::downgrade(&tx.state);
        let gate = Arc::clone(&tx.state.gate).lock_owned().await;
        let mut waiting = tx.put(k.clone(), b"old".to_vec());
        assert!(futures::poll!(&mut waiting).is_pending());
        drop(tx);
        assert!(state.upgrade().is_none());

        // The helper gate remains held, independently of the connection.
        // A fresh writer must still get the outgoing WAL lock.
        let next = tokio::time::timeout(Duration::from_secs(2), storage.begin())
            .await
            .expect("the stale waiter must not retain the WAL lock")
            .unwrap();
        next.put(k, b"new".to_vec()).await.unwrap();
        next.rollback().await.unwrap();
        drop(gate);
        assert!(matches!(waiting.await, Err(StorageError::Unsupported(_))));
        drop(storage);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_tx_rejects_work_and_cas_versions_after_backend_ends_transaction() {
        use crate::v2::{Transaction, TransactionalStorage};
        for mvcc in [false, true] {
            let path = temp_db_path(if mvcc { "tx-ended-mvcc" } else { "tx-ended-wal" });
            let storage = if mvcc {
                TursoKvStorage::open_mvcc(&path).await.unwrap()
            } else {
                TursoKvStorage::open(&path).await.unwrap()
            };
            let k = key("dialogue", "chat-1");
            let tx = storage.begin().await.unwrap();
            tx.put(k.clone(), b"draft".to_vec()).await.unwrap();
            let Observed::Present { version, .. } = tx.observe(&k).await.unwrap() else {
                panic!("expected draft");
            };

            // Exercise the same native ended state as an auto-aborting
            // backend without relying on a particular MVCC schedule.
            {
                let op = tx.operation().await.unwrap();
                op.execute("ROLLBACK", ()).await.unwrap();
                assert!(op.is_autocommit().unwrap());
            }
            assert!(matches!(
                tx.put(k.clone(), b"no".to_vec()).await,
                Err(StorageError::VersionConflict)
            ));
            assert!(matches!(tx.commit().await, Err(StorageError::VersionConflict)));
            assert_eq!(storage.get(&k).await.unwrap(), None);

            storage.put(k.clone(), b"winner".to_vec()).await.unwrap();
            let Observed::Present { version: current, .. } = storage.observe(&k).await.unwrap()
            else {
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
            drop(storage);
            cleanup(&path);
        }
    }

    #[tokio::test]
    async fn turso_mvcc_fencing_keeps_two_user_writers_concurrent() {
        use crate::v2::{Transaction, TransactionalStorage};

        let path = temp_db_path("tx-mvcc-fencing");
        let a = TursoKvStorage::open_mvcc(&path).await.unwrap();
        let b = TursoKvStorage::open(&path).await.unwrap();
        assert!(b.mvcc, "ordinary reopen must retain the existing MVCC mode");
        let one = key("jobs", "one");
        let two = key("jobs", "two");
        let ttl = Duration::from_secs(60);

        tokio::time::timeout(Duration::from_secs(8), async {
            let tx_a = a.begin().await.unwrap();
            let tx_b = b.begin().await.unwrap();
            tx_a.put(one.clone(), b"a".to_vec()).await.unwrap();
            tx_b.put(two.clone(), b"b".to_vec()).await.unwrap();
            let first = tx_a.acquire(one.clone(), ttl).await.unwrap().unwrap();
            let other = tx_b.acquire(two.clone(), ttl).await.unwrap().unwrap();
            assert!(other.fencing_token() > first.fencing_token());
            tx_b.commit().await.unwrap();
            tx_a.rollback().await.unwrap();
            assert_eq!(b.get(&one).await.unwrap(), None);
            assert_eq!(a.get(&two).await.unwrap().as_deref(), Some(b"b".as_slice()));
            let after = b.acquire(one, ttl).await.unwrap().unwrap();
            assert!(after.fencing_token() > first.fencing_token());
        })
        .await
        .unwrap();
        drop(a);
        drop(b);
        cleanup(&path);
    }

    #[tokio::test]
    async fn turso_mvcc_same_key_never_commits_two_leases_or_reuses_draws() {
        use crate::v2::{Transaction, TransactionalStorage};

        let path = temp_db_path("tx-mvcc-fencing-same-key");
        let storage = TursoKvStorage::open_mvcc(&path).await.unwrap();
        let k = key("jobs", "same");
        let ttl = Duration::from_secs(60);
        let older = storage.begin().await.unwrap();
        let newer = storage.begin().await.unwrap();

        // Both snapshots predate the first lease row. The second snapshot
        // may see a provisional grant before MVCC resolves the commit race.
        let first = older.acquire(k.clone(), ttl).await.unwrap().unwrap();
        let second = newer.acquire(k.clone(), ttl).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        newer.commit().await.unwrap();
        assert!(older.commit().await.is_err());
        assert!(!storage.release(&first).await.unwrap());
        assert!(storage.release(&second).await.unwrap());

        let next = storage.acquire(k, ttl).await.unwrap().unwrap();
        assert!(next.fencing_token() > second.fencing_token());
        drop(storage);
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
        if loser.is_err() && tx2.state.conn.is_autocommit().unwrap() {
            assert!(matches!(tx2.get(&k).await, Err(StorageError::VersionConflict)));
        }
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
