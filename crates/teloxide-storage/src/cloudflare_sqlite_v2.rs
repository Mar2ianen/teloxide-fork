//! Storage V2 over the SQLite database owned by the current Durable Object.

use std::{
    collections::HashMap,
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use futures::future::BoxFuture;
use worker::{SqlStorage, SqlStorageValue};

use crate::{
    cloudflare_sqlite_cas_policy::{
        admitted_revision, deadline_unix_ms, fencing_token, now_unix_ms,
    },
    v2::{
        add_duration, Capabilities, ConditionalOutcome, InsertOutcome, KvStorage, Lease,
        LeaseStorage, Observed, ScopedKey, StorageError, Transaction, TransactionalStorage,
        Version, VersionedStorage,
    },
};

const CREATE: &str = "
    CREATE TABLE IF NOT EXISTS teloxide_storage_v2 (
        scope TEXT NOT NULL,
        entry_key TEXT NOT NULL,
        value BLOB,
        revision INTEGER NOT NULL CHECK (revision > 0),
        PRIMARY KEY (scope, entry_key)
    ) STRICT";
const CREATE_LEASES: &str = "
    CREATE TABLE IF NOT EXISTS teloxide_storage_v2_leases (
        scope TEXT NOT NULL,
        entry_key TEXT NOT NULL,
        fencing INTEGER NOT NULL CHECK (fencing > 0),
        deadline_unix_ms INTEGER NOT NULL,
        PRIMARY KEY (scope, entry_key)
    ) STRICT";
const READ: &str = "
    SELECT value, CAST(revision AS TEXT) FROM teloxide_storage_v2
    WHERE scope = ? AND entry_key = ?";
const READ_LEASE: &str = "
    SELECT CAST(fencing AS TEXT), CAST(deadline_unix_ms AS TEXT) FROM teloxide_storage_v2_leases
    WHERE scope = ? AND entry_key = ?";
const PUT: &str = "
    INSERT INTO teloxide_storage_v2 (scope, entry_key, value, revision) VALUES (?, ?, ?, 1)
    ON CONFLICT(scope, entry_key) DO UPDATE SET value = excluded.value, revision = revision + 1";
const REMOVE: &str = "
    UPDATE teloxide_storage_v2 SET value = NULL, revision = revision + 1
    WHERE scope = ? AND entry_key = ? AND value IS NOT NULL";
const INSERT_IF_ABSENT: &str = "
    INSERT INTO teloxide_storage_v2 (scope, entry_key, value, revision) VALUES (?, ?, ?, 1)
    ON CONFLICT(scope, entry_key) DO UPDATE SET value = excluded.value, revision = revision + 1
    WHERE teloxide_storage_v2.value IS NULL
    RETURNING 1";
const REPLACE_IF_VERSION: &str = "
    UPDATE teloxide_storage_v2 SET value = ?, revision = revision + 1
    WHERE scope = ? AND entry_key = ? AND value IS NOT NULL AND revision = CAST(? AS INTEGER)
    RETURNING 1";
// Deadline and fencing counters cross the JS FFI as decimal TEXT, exactly
// like revisions: an `i64` near `i64::MAX` (a saturated lease deadline)
// cannot round-trip through a JS Number.
const ACQUIRE_LEASE: &str = "
    INSERT INTO teloxide_storage_v2_leases (scope, entry_key, fencing, deadline_unix_ms)
    VALUES (?, ?, 1, CAST(? AS INTEGER))
    ON CONFLICT(scope, entry_key) DO UPDATE SET
        fencing = teloxide_storage_v2_leases.fencing + 1,
        deadline_unix_ms = excluded.deadline_unix_ms
    WHERE teloxide_storage_v2_leases.deadline_unix_ms <= CAST(? AS INTEGER)
    RETURNING CAST(fencing AS TEXT)";
const RENEW_LEASE: &str = "
    UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = CAST(? AS INTEGER)
    WHERE scope = ? AND entry_key = ? AND fencing = CAST(? AS INTEGER)
        AND deadline_unix_ms > CAST(? AS INTEGER)
    RETURNING 1";
const RELEASE_LEASE: &str = "
    UPDATE teloxide_storage_v2_leases SET deadline_unix_ms = 0
    WHERE scope = ? AND entry_key = ? AND fencing = CAST(? AS INTEGER)
    RETURNING 1";

fn all_capabilities() -> Capabilities {
    Capabilities { versioned_cas: true, leases: true, transactions: true }
}

/// A scoped byte store with versioned CAS, leases, and caller-controlled
/// transactions for a **SQLite-backed** Cloudflare Durable Object on the
/// single-threaded Workers runtime.
///
/// Open this inside a Durable Object with `state.storage().sql()` and keep
/// the handle for the object's lifetime. This does not open a file, make an
/// RPC, or access D1. Clones share a version identity; separately opened
/// handles do not accept each other's tokens, even in the same object.
/// Values, row revisions, and lease fencing tokens survive object restarts;
/// Rust tokens do not.
///
/// The backend implements [`KvStorage`], [`VersionedStorage`],
/// [`LeaseStorage`], and [`TransactionalStorage`]. It retains tombstones to
/// prevent ABA. Lease deadlines are wall-clock Unix milliseconds stored in
/// `teloxide_storage_v2_leases`; the local [`Lease`] deadline is a monotonic
/// estimate of the same TTL. Use a reserved table name; direct writes,
/// table drops, or point-in-time restores invalidate its version and lease
/// assumptions.
///
/// # Transactions
///
/// Workerd's `SqlStorage.exec` rejects SQL `BEGIN`/`SAVEPOINT` statements
/// (it directs callers to the JS `transactionSync` API on the storage
/// object, which this handle does not own). Transactions are therefore
/// **buffered**: operations run against a private in-memory overlay seeded
/// from the database on first touch of each key, and the recorded writes
/// replay against SQLite only at commit, in order, with conditional
/// outcomes re-verified (a mismatch fails the commit with
/// [`StorageError::VersionConflict`]). Rollback and drop discard the buffer
/// with no database effects at all. Replay failure is not atomic either:
/// on **any** commit-replay failure — a conditional mismatch
/// (`VersionConflict`) or a backend error part-way through replay — the
/// operations already replayed persist; there is no compensating
/// rollback of that prefix. This differs from the in-memory and SQLite
/// backends, where a commit conflict applies nothing. The
/// `transactions: true` capability therefore claims only this buffered,
/// non-atomic replay semantics, not engine-transaction atomicity or
/// all-or-nothing commit. Because replay is a sequence of statements
/// rather than one engine transaction, an object crash in the middle of
/// commit replay likewise can leave a prefix of the writes applied; the
/// single-threaded input gate serializes handlers, so no other handler can
/// interleave between `begin` and `commit` within one handler execution.
///
/// A transaction must not be held across handler boundaries (the buffer is
/// in memory; losing it is a rollback) and autocommit operations on the
/// same handle must not be interleaved while a transaction is active (they
/// would bypass the buffer). Clones of one opened handle share an
/// active-transaction flag: `begin` while a transaction from the same
/// handle family is active fails with [`StorageError::VersionConflict`];
/// separately opened handles are not coordinated. A conditional mismatch
/// inside a transaction is an outcome, not a failure: the transaction
/// stays usable.
#[derive(Clone)]
pub struct DurableObjectSqliteStorage {
    sql: SqlStorage,
    identity: Arc<()>,
    tx_active: Arc<AtomicBool>,
}

struct DurableVersion {
    identity: Arc<()>,
    key: ScopedKey,
    revision: i64,
}

struct Row {
    value: Option<Vec<u8>>,
    revision: i64,
}

impl DurableObjectSqliteStorage {
    /// Initialize the backend in the current object's SQLite database.
    /// Fails if the object is not backed by SQLite or initialization fails.
    pub fn open(sql: SqlStorage) -> Result<Self, StorageError> {
        let this =
            Self { sql, identity: Arc::new(()), tx_active: Arc::new(AtomicBool::new(false)) };
        query(&this.sql, CREATE, Vec::new())?;
        query(&this.sql, CREATE_LEASES, Vec::new())?;
        Ok(this)
    }
}

fn query(
    sql: &SqlStorage,
    statement: &str,
    bindings: Vec<SqlStorageValue>,
) -> Result<Option<Vec<SqlStorageValue>>, StorageError> {
    // Keep JS values within this synchronous call, with no custom unsafe
    // Send/Sync. Use the SDK's raw cursor to transfer BLOB bytes directly.
    // Consume through completion, including RETURNING with zero rows.
    let cursor = sql
        .exec(statement, bindings)
        .map_err(|_| backend_error("Durable Object SQLite statement failed"))?;
    let mut rows = cursor.raw();
    let first = rows
        .next()
        .transpose()
        .map_err(|_| backend_error("Durable Object SQLite cursor failed"))?;
    if rows.next().is_some() {
        return Err(backend_error("Durable Object SQLite returned extra rows"));
    }
    Ok(first)
}

fn row(sql: &SqlStorage, key: &ScopedKey) -> Result<Row, StorageError> {
    let Some(mut columns) = query(sql, READ, key_bindings(key))? else {
        return Ok(Row { value: None, revision: 0 });
    };
    let row_error = || backend_error("invalid Durable Object SQLite row");
    if columns.len() != 2 {
        return Err(row_error());
    }
    let Some(SqlStorageValue::String(revision)) = columns.pop() else {
        return Err(row_error());
    };
    let revision = revision.parse::<i64>().map_err(|_| row_error())?;
    if revision <= 0 {
        return Err(row_error());
    }
    let value = match columns.pop() {
        Some(SqlStorageValue::Null) => None,
        Some(SqlStorageValue::Blob(bytes)) => Some(bytes),
        _ => return Err(row_error()),
    };
    Ok(Row { value, revision })
}

fn version(identity: &Arc<()>, key: ScopedKey, revision: i64) -> Version {
    Version::from_backend(DurableVersion { identity: Arc::clone(identity), key, revision })
}

fn put(sql: &SqlStorage, key: &ScopedKey, value: Vec<u8>) -> Result<(), StorageError> {
    let mut bindings = key_bindings(key);
    bindings.push(value.into());
    query(sql, PUT, bindings)?;
    Ok(())
}

fn remove(sql: &SqlStorage, key: &ScopedKey) -> Result<(), StorageError> {
    query(sql, REMOVE, key_bindings(key))?;
    Ok(())
}

fn observe(sql: &SqlStorage, identity: &Arc<()>, key: ScopedKey) -> Result<Observed, StorageError> {
    let row = row(sql, &key)?;
    let version = version(identity, key, row.revision);
    Ok(match row.value {
        Some(value) => Observed::Present { value, version },
        None => Observed::Absent { version },
    })
}

fn insert_if_absent(
    sql: &SqlStorage,
    identity: &Arc<()>,
    key: ScopedKey,
    value: Vec<u8>,
) -> Result<InsertOutcome, StorageError> {
    let mut bindings = key_bindings(&key);
    bindings.push(value.into());
    if query(sql, INSERT_IF_ABSENT, bindings)?.is_some() {
        return Ok(InsertOutcome::Inserted);
    }
    let row = row(sql, &key)?;
    let value = row.value.ok_or_else(|| backend_error("missing SQLite insert winner"))?;
    Ok(InsertOutcome::Existing { value, version: version(identity, key, row.revision) })
}

/// Conditional replace/remove against an already-admitted revision.
fn replace_admitted(
    sql: &SqlStorage,
    identity: &Arc<()>,
    key: ScopedKey,
    admitted: Option<i64>,
    value: Option<Vec<u8>>,
) -> Result<ConditionalOutcome, StorageError> {
    if let Some(revision) = admitted {
        // The SQL integer is exact up to i64::MAX. Binding the token
        // as decimal text avoids rounding in the JS Number FFI.
        let mut bindings = vec![value.into()];
        bindings.extend(key_bindings(&key));
        bindings.push(revision.to_string().into());
        if query(sql, REPLACE_IF_VERSION, bindings)?.is_some() {
            return Ok(ConditionalOutcome::Applied);
        }
    }
    // There is no await or asynchronous I/O between the attempted
    // conditional write and this mismatch read inside the object.
    let row = row(sql, &key)?;
    Ok(ConditionalOutcome::Changed {
        current: row.value.map(|value| (value, version(identity, key, row.revision))),
    })
}

fn replace(
    sql: &SqlStorage,
    identity: &Arc<()>,
    key: ScopedKey,
    expected: &Version,
    value: Option<Vec<u8>>,
) -> Result<ConditionalOutcome, StorageError> {
    let admitted = expected.downcast_ref::<DurableVersion>().and_then(|token| {
        admitted_revision(
            Arc::ptr_eq(&token.identity, identity),
            token.key.scope() == key.scope(),
            token.key.key() == key.key(),
            token.revision,
        )
    });
    replace_admitted(sql, identity, key, admitted, value)
}

/// Acquire against explicit wall-clock bindings; returns the fencing token.
fn lease_acquire_at(
    sql: &SqlStorage,
    key: &ScopedKey,
    now_ms: i64,
    deadline_ms: i64,
) -> Result<Option<u64>, StorageError> {
    let mut bindings = key_bindings(key);
    bindings.push(deadline_ms.to_string().into());
    bindings.push(now_ms.to_string().into());
    let Some(columns) = query(sql, ACQUIRE_LEASE, bindings)? else {
        return Ok(None);
    };
    let row_error = || backend_error("invalid Durable Object SQLite lease row");
    if columns.len() != 1 {
        return Err(row_error());
    }
    let SqlStorageValue::String(fencing) = &columns[0] else {
        return Err(row_error());
    };
    fencing.parse::<i64>().ok().and_then(fencing_token).map(Some).ok_or_else(row_error)
}

fn lease_acquire(
    sql: &SqlStorage,
    key: ScopedKey,
    ttl: Duration,
) -> Result<Option<Lease>, StorageError> {
    let now = now_unix_ms();
    let fencing = lease_acquire_at(sql, &key, now, deadline_unix_ms(now, ttl))?;
    Ok(fencing.map(|fencing| {
        // Mirror the in-memory backend's overflow policy for the local
        // monotonic deadline (halving saturating add), independently of
        // the saturated wall-clock deadline stored by the statement.
        Lease::from_parts(key.clone(), fencing, add_duration(Instant::now(), ttl))
    }))
}

fn lease_renew_at(
    sql: &SqlStorage,
    key: &ScopedKey,
    fencing: i64,
    new_deadline_ms: i64,
    now_ms: i64,
) -> Result<bool, StorageError> {
    let mut bindings = vec![new_deadline_ms.to_string().into()];
    bindings.extend(key_bindings(key));
    bindings.push(fencing.to_string().into());
    bindings.push(now_ms.to_string().into());
    Ok(query(sql, RENEW_LEASE, bindings)?.is_some())
}

fn lease_renew(sql: &SqlStorage, lease: &Lease, ttl: Duration) -> Result<bool, StorageError> {
    let Some(fencing) = i64::try_from(lease.fencing_token()).ok() else {
        // A fencing token above the stored i64 range can never match.
        return Ok(false);
    };
    let now = now_unix_ms();
    lease_renew_at(sql, lease.key(), fencing, deadline_unix_ms(now, ttl), now)
}

fn lease_release_at(sql: &SqlStorage, key: &ScopedKey, fencing: i64) -> Result<bool, StorageError> {
    let mut bindings = key_bindings(key);
    bindings.push(fencing.to_string().into());
    Ok(query(sql, RELEASE_LEASE, bindings)?.is_some())
}

fn lease_release(sql: &SqlStorage, lease: &Lease) -> Result<bool, StorageError> {
    let Some(fencing) = i64::try_from(lease.fencing_token()).ok() else {
        return Ok(false);
    };
    lease_release_at(sql, lease.key(), fencing)
}

#[derive(Clone)]
struct LeaseRow {
    fencing: u64,
    deadline_ms: i64,
}

fn lease_row(sql: &SqlStorage, key: &ScopedKey) -> Result<Option<LeaseRow>, StorageError> {
    let Some(columns) = query(sql, READ_LEASE, key_bindings(key))? else {
        return Ok(None);
    };
    let row_error = || backend_error("invalid Durable Object SQLite lease row");
    if columns.len() != 2 {
        return Err(row_error());
    }
    let parse = |value: &SqlStorageValue| match value {
        SqlStorageValue::String(text) => text.parse::<i64>().map_err(|_| row_error()),
        _ => Err(row_error()),
    };
    let fencing = fencing_token(parse(&columns[0])?).ok_or_else(row_error)?;
    Ok(Some(LeaseRow { fencing, deadline_ms: parse(&columns[1])? }))
}

fn key_bindings(key: &ScopedKey) -> Vec<SqlStorageValue> {
    vec![key.scope().as_str().into(), key.key().into()]
}

fn backend_error(message: &'static str) -> StorageError {
    // Don't put arbitrary JS backend text, input keys, or payloads into
    // StorageError. The operation failed; no success or retry is implied.
    StorageError::Backend(Box::new(io::Error::other(message)))
}

impl KvStorage for DurableObjectSqliteStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        all_capabilities()
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, Self::Error>> {
        let (sql, key) = (self.sql.clone(), key.clone());
        Box::pin(async move { Ok(row(&sql, &key)?.value) })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), Self::Error>> {
        let sql = self.sql.clone();
        Box::pin(async move { put(&sql, &key, value) })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), Self::Error>> {
        let (sql, key) = (self.sql.clone(), key.clone());
        Box::pin(async move { remove(&sql, &key) })
    }
}

impl VersionedStorage for DurableObjectSqliteStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        all_capabilities()
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, Self::Error>> {
        let (sql, identity, key) = (self.sql.clone(), Arc::clone(&self.identity), key.clone());
        Box::pin(async move { observe(&sql, &identity, key) })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, Self::Error>> {
        let (sql, identity) = (self.sql.clone(), Arc::clone(&self.identity));
        Box::pin(async move { insert_if_absent(&sql, &identity, key, value) })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>> {
        let (sql, identity, key) = (self.sql.clone(), Arc::clone(&self.identity), key.clone());
        Box::pin(async move { replace(&sql, &identity, key, &expected, Some(value)) })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>> {
        let (sql, identity, key) = (self.sql.clone(), Arc::clone(&self.identity), key.clone());
        Box::pin(async move { replace(&sql, &identity, key, &expected, None) })
    }
}

impl LeaseStorage for DurableObjectSqliteStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        all_capabilities()
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, Self::Error>> {
        let sql = self.sql.clone();
        Box::pin(async move { lease_acquire(&sql, key, ttl) })
    }

    fn renew(&self, lease: &Lease, ttl: Duration) -> BoxFuture<'static, Result<bool, Self::Error>> {
        let (sql, lease) = (self.sql.clone(), lease.clone());
        Box::pin(async move { lease_renew(&sql, &lease, ttl) })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, Self::Error>> {
        let (sql, lease) = (self.sql.clone(), lease.clone());
        Box::pin(async move { lease_release(&sql, &lease) })
    }
}

/// One recorded effective write, replayed at commit in order.
enum TxOp {
    Put { key: ScopedKey, value: Vec<u8> },
    Remove { key: ScopedKey },
    InsertIfAbsent { key: ScopedKey, value: Vec<u8> },
    Replace { key: ScopedKey, revision: i64, value: Option<Vec<u8>> },
    LeaseAcquire { key: ScopedKey, now_ms: i64, deadline_ms: i64, fencing: u64 },
    LeaseRenew { key: ScopedKey, fencing: i64, new_deadline_ms: i64, now_ms: i64 },
    LeaseRelease { key: ScopedKey, fencing: i64 },
}

struct TxEntry {
    value: Option<Vec<u8>>,
    revision: i64,
}

/// Next overlay revision, failing exactly where the autocommit statements
/// fail: at the exhausted `i64::MAX` counter.
fn bumped(revision: i64) -> Result<i64, StorageError> {
    revision.checked_add(1).ok_or_else(|| backend_error("Durable Object SQLite revision exhausted"))
}

struct TxState {
    entries: HashMap<ScopedKey, TxEntry>,
    leases: HashMap<ScopedKey, Option<LeaseRow>>,
    ops: Vec<TxOp>,
    finished: bool,
}

impl TxState {
    fn new() -> Self {
        Self { entries: HashMap::new(), leases: HashMap::new(), ops: Vec::new(), finished: false }
    }

    fn entry(&mut self, sql: &SqlStorage, key: &ScopedKey) -> Result<&mut TxEntry, StorageError> {
        if !self.entries.contains_key(key) {
            let row = row(sql, key)?;
            self.entries.insert(key.clone(), TxEntry { value: row.value, revision: row.revision });
        }
        Ok(self.entries.get_mut(key).expect("entry just loaded"))
    }

    fn lease(
        &mut self,
        sql: &SqlStorage,
        key: &ScopedKey,
    ) -> Result<&Option<LeaseRow>, StorageError> {
        if !self.leases.contains_key(key) {
            let loaded = lease_row(sql, key)?;
            self.leases.insert(key.clone(), loaded);
        }
        Ok(&self.leases[key])
    }

    fn check_open(&self) -> Result<(), StorageError> {
        if self.finished {
            Err(backend_error("Durable Object SQLite transaction already finished"))
        } else {
            Ok(())
        }
    }
}

/// Buffered transaction scope from [`TransactionalStorage`] for
/// [`DurableObjectSqliteStorage`]. See the storage type's documentation for
/// why this buffers instead of issuing SQL `BEGIN`, and for the
/// handler-boundary rules.
pub struct DurableObjectTx {
    storage: DurableObjectSqliteStorage,
    tx_active: Arc<AtomicBool>,
    state: Arc<Mutex<TxState>>,
}

impl Drop for DurableObjectTx {
    fn drop(&mut self) {
        // The buffer is in memory only: dropping is a rollback with no
        // database effects, and must never panic.
        self.tx_active.store(false, Ordering::SeqCst);
    }
}

impl DurableObjectTx {
    fn state(&self) -> Arc<Mutex<TxState>> {
        Arc::clone(&self.state)
    }
}

impl TransactionalStorage for DurableObjectSqliteStorage {
    type Error = StorageError;
    type Tx = DurableObjectTx;

    fn capabilities(&self) -> Capabilities {
        all_capabilities()
    }

    fn begin(&self) -> BoxFuture<'static, Result<DurableObjectTx, Self::Error>> {
        let this = self.clone();
        Box::pin(async move {
            if this
                .tx_active
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return Err(StorageError::VersionConflict);
            }
            let tx_active = Arc::clone(&this.tx_active);
            Ok(DurableObjectTx {
                storage: this,
                tx_active,
                state: Arc::new(Mutex::new(TxState::new())),
            })
        })
    }
}

impl Transaction for DurableObjectTx {
    type Error = StorageError;

    fn commit(self) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            let ops = {
                let mut state = self.state.lock().unwrap();
                state.finished = true;
                std::mem::take(&mut state.ops)
            };
            let sql = &self.storage.sql;
            let identity = &self.storage.identity;
            for op in &ops {
                match op {
                    TxOp::Put { key, value } => put(sql, key, value.clone())?,
                    TxOp::Remove { key } => remove(sql, key)?,
                    TxOp::InsertIfAbsent { key, value } => {
                        if !matches!(
                            insert_if_absent(sql, identity, key.clone(), value.clone())?,
                            InsertOutcome::Inserted
                        ) {
                            return Err(StorageError::VersionConflict);
                        }
                    }
                    TxOp::Replace { key, revision, value } => {
                        let outcome = replace_admitted(
                            sql,
                            identity,
                            key.clone(),
                            Some(*revision),
                            value.clone(),
                        )?;
                        if !matches!(outcome, ConditionalOutcome::Applied) {
                            return Err(StorageError::VersionConflict);
                        }
                    }
                    TxOp::LeaseAcquire { key, now_ms, deadline_ms, fencing } => {
                        // Pre-check before the acquire statement, race-free
                        // because this loop has no awaits and the DO input
                        // gate serializes handlers, so the read and the
                        // statement are atomic w.r.t. other handlers here.
                        // The acquire was recorded against an absent row
                        // (`fencing == 1`) or an expired row (`deadline_ms`
                        // <= recorded `now_ms`) with fencing `fencing - 1`;
                        // earlier replayed ops on this key preserve that
                        // expectation, so require exactly that of the DB
                        // row. On mismatch fail WITHOUT applying: the bare
                        // statement would consume the intervening lease
                        // (bumped fencing, new deadline) before the
                        // mismatch was noticed.
                        let eligible = match lease_row(sql, key)? {
                            None => *fencing == 1,
                            Some(current) => {
                                Some(current.fencing) == fencing.checked_sub(1)
                                    && current.deadline_ms <= *now_ms
                            }
                        };
                        if !eligible {
                            return Err(StorageError::VersionConflict);
                        }
                        if lease_acquire_at(sql, key, *now_ms, *deadline_ms)? != Some(*fencing) {
                            return Err(StorageError::VersionConflict);
                        }
                    }
                    TxOp::LeaseRenew { key, fencing, new_deadline_ms, now_ms } => {
                        if !lease_renew_at(sql, key, *fencing, *new_deadline_ms, *now_ms)? {
                            return Err(StorageError::VersionConflict);
                        }
                    }
                    TxOp::LeaseRelease { key, fencing } => {
                        if !lease_release_at(sql, key, *fencing)? {
                            return Err(StorageError::VersionConflict);
                        }
                    }
                }
            }
            Ok(())
        })
    }

    fn rollback(self) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            state.finished = true;
            state.ops.clear();
            Ok(())
        })
    }
}

impl KvStorage for DurableObjectTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        all_capabilities()
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, Self::Error>> {
        let (sql, state, key) = (self.storage.sql.clone(), self.state(), key.clone());
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            state.check_open()?;
            Ok(state.entry(&sql, &key)?.value.clone())
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), Self::Error>> {
        let (sql, state) = (self.storage.sql.clone(), self.state());
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            state.check_open()?;
            {
                let entry = state.entry(&sql, &key)?;
                let next = bumped(entry.revision)?;
                entry.value = Some(value.clone());
                entry.revision = next;
            }
            state.ops.push(TxOp::Put { key, value });
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), Self::Error>> {
        let (sql, state, key) = (self.storage.sql.clone(), self.state(), key.clone());
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            state.check_open()?;
            let was_present = {
                let entry = state.entry(&sql, &key)?;
                let was_present = entry.value.is_some();
                if was_present {
                    let next = bumped(entry.revision)?;
                    entry.value = None;
                    entry.revision = next;
                }
                was_present
            };
            if was_present {
                state.ops.push(TxOp::Remove { key });
            }
            Ok(())
        })
    }
}

impl VersionedStorage for DurableObjectTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        all_capabilities()
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, Self::Error>> {
        let (sql, state, identity, key) = (
            self.storage.sql.clone(),
            self.state(),
            Arc::clone(&self.storage.identity),
            key.clone(),
        );
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            state.check_open()?;
            let entry = state.entry(&sql, &key)?;
            let version = version(&identity, key, entry.revision);
            Ok(match &entry.value {
                Some(value) => Observed::Present { value: value.clone(), version },
                None => Observed::Absent { version },
            })
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, Self::Error>> {
        let (sql, state, identity) =
            (self.storage.sql.clone(), self.state(), Arc::clone(&self.storage.identity));
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            state.check_open()?;
            let existing = {
                let entry = state.entry(&sql, &key)?;
                match &entry.value {
                    Some(existing) => Some((existing.clone(), entry.revision)),
                    None => {
                        let next = bumped(entry.revision)?;
                        entry.value = Some(value.clone());
                        entry.revision = next;
                        None
                    }
                }
            };
            match existing {
                Some((value_existing, revision)) => Ok(InsertOutcome::Existing {
                    value: value_existing,
                    version: version(&identity, key, revision),
                }),
                None => {
                    state.ops.push(TxOp::InsertIfAbsent { key, value });
                    Ok(InsertOutcome::Inserted)
                }
            }
        })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>> {
        self.replace(key, &expected, Some(value))
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>> {
        self.replace(key, &expected, None)
    }
}

impl DurableObjectTx {
    fn replace(
        &self,
        key: &ScopedKey,
        expected: &Version,
        value: Option<Vec<u8>>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let (sql, state, identity, key) = (
            self.storage.sql.clone(),
            self.state(),
            Arc::clone(&self.storage.identity),
            key.clone(),
        );
        let expected = expected.clone();
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            state.check_open()?;
            let admitted = expected.downcast_ref::<DurableVersion>().and_then(|token| {
                admitted_revision(
                    Arc::ptr_eq(&token.identity, &identity),
                    token.key.scope() == key.scope(),
                    token.key.key() == key.key(),
                    token.revision,
                )
            });
            enum Outcome {
                Applied(i64),
                Changed(Option<(Vec<u8>, i64)>),
            }
            let outcome = {
                let entry = state.entry(&sql, &key)?;
                if entry.value.is_some() && admitted == Some(entry.revision) {
                    let revision = entry.revision;
                    let next = bumped(revision)?;
                    entry.value = value.clone();
                    entry.revision = next;
                    Outcome::Applied(revision)
                } else {
                    Outcome::Changed(entry.value.clone().map(|value| (value, entry.revision)))
                }
            };
            match outcome {
                Outcome::Applied(revision) => {
                    state.ops.push(TxOp::Replace { key, revision, value });
                    Ok(ConditionalOutcome::Applied)
                }
                Outcome::Changed(current) => Ok(ConditionalOutcome::Changed {
                    current: current
                        .map(|(value, revision)| (value, version(&identity, key, revision))),
                }),
            }
        })
    }
}

impl LeaseStorage for DurableObjectTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        all_capabilities()
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, Self::Error>> {
        let (sql, state) = (self.storage.sql.clone(), self.state());
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            state.check_open()?;
            let now = now_unix_ms();
            let current = state.lease(&sql, &key)?.clone();
            if let Some(current) = &current {
                if current.deadline_ms > now {
                    return Ok(None);
                }
            }
            let fencing = current.map_or(1, |current| current.fencing + 1);
            let deadline_ms = deadline_unix_ms(now, ttl);
            state.leases.insert(key.clone(), Some(LeaseRow { fencing, deadline_ms }));
            state.ops.push(TxOp::LeaseAcquire {
                key: key.clone(),
                now_ms: now,
                deadline_ms,
                fencing,
            });
            Ok(Some(Lease::from_parts(key, fencing, add_duration(Instant::now(), ttl))))
        })
    }

    fn renew(&self, lease: &Lease, ttl: Duration) -> BoxFuture<'static, Result<bool, Self::Error>> {
        let (sql, state, lease) = (self.storage.sql.clone(), self.state(), lease.clone());
        Box::pin(async move {
            let Some(fencing) = i64::try_from(lease.fencing_token()).ok() else {
                return Ok(false);
            };
            let mut state = state.lock().unwrap();
            state.check_open()?;
            let now = now_unix_ms();
            let key = lease.key().clone();
            let matches = matches!(state.lease(&sql, &key)?, Some(cur) if cur.fencing == lease.fencing_token() && cur.deadline_ms > now);
            if !matches {
                return Ok(false);
            }
            let new_deadline_ms = deadline_unix_ms(now, ttl);
            if let Some(Some(cur)) = state.leases.get_mut(&key) {
                cur.deadline_ms = new_deadline_ms;
            }
            state.ops.push(TxOp::LeaseRenew { key, fencing, new_deadline_ms, now_ms: now });
            Ok(true)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, Self::Error>> {
        let (sql, state, lease) = (self.storage.sql.clone(), self.state(), lease.clone());
        Box::pin(async move {
            let Some(fencing) = i64::try_from(lease.fencing_token()).ok() else {
                return Ok(false);
            };
            let mut state = state.lock().unwrap();
            state.check_open()?;
            let key = lease.key().clone();
            let matches = matches!(state.lease(&sql, &key)?, Some(cur) if cur.fencing == lease.fencing_token());
            if !matches {
                return Ok(false);
            }
            if let Some(Some(cur)) = state.leases.get_mut(&key) {
                cur.deadline_ms = 0;
            }
            state.ops.push(TxOp::LeaseRelease { key, fencing });
            Ok(true)
        })
    }
}
