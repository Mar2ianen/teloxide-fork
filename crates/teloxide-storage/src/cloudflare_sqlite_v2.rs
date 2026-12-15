//! Storage V2 over the SQLite database owned by the current Durable Object.

use std::{
    io,
    sync::Arc,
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
        LeaseStorage, Observed, ScopedKey, StorageError, Version, VersionedStorage,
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

fn capabilities() -> Capabilities {
    // No TransactionalStorage impl: see the type documentation. The
    // supported atomicity primitives are the single-statement autocommit
    // CAS and lease operations.
    Capabilities { versioned_cas: true, leases: true, transactions: false }
}

/// A scoped byte store with versioned CAS and leases for a
/// **SQLite-backed** Cloudflare Durable Object on the single-threaded
/// Workers runtime.
///
/// Open this inside a Durable Object with `state.storage().sql()` and keep
/// the handle for the object's lifetime. This does not open a file, make an
/// RPC, or access D1. Clones share a version identity; separately opened
/// handles do not accept each other's tokens, even in the same object.
/// Values, row revisions, and lease fencing tokens survive object restarts;
/// Rust tokens do not.
///
/// The backend implements [`KvStorage`], [`VersionedStorage`], and
/// [`LeaseStorage`]. It retains tombstones to prevent ABA. Lease deadlines
/// are wall-clock Unix milliseconds stored in
/// `teloxide_storage_v2_leases`; the local [`Lease`] deadline is a monotonic
/// estimate of the same TTL. Use a reserved table name; direct writes,
/// table drops, or point-in-time restores invalidate its version and lease
/// assumptions.
///
/// # Transactions are not implemented
///
/// This backend deliberately does not implement
/// `crate::v2::TransactionalStorage` and reports `transactions: false`.
/// Workerd's `SqlStorage.exec` rejects SQL `BEGIN`/`SAVEPOINT` statements
/// and directs callers to the JS `transactionSync` API on the storage
/// object, which `open(SqlStorage)` does not own and the current worker
/// bindings do not expose. A buffered in-memory emulation was considered
/// and rejected: replaying buffered writes at commit is a statement
/// sequence, so a failed commit can leave an already-replayed prefix
/// persisted, violating the shared retry-the-whole-transaction contract;
/// and a transactional lease acquire would have to hand out a predicted
/// fencing token before commit that a later replay conflict cannot
/// retract. Until a `Storage`-handle-based open can bridge
/// `transactionSync` with durable, strictly monotonic fencing across
/// commit and rollback, use the supported autocommit conditional
/// primitives (versioned CAS and leases), whose single statements are
/// applied atomically by SQLite itself.
#[derive(Clone)]
pub struct DurableObjectSqliteStorage {
    sql: SqlStorage,
    identity: Arc<()>,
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
        let this = Self { sql, identity: Arc::new(()) };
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
        capabilities()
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
        capabilities()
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
        capabilities()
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
