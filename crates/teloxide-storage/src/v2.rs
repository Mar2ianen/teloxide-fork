//! Storage V2 subject contracts: scoped keys, versioned CAS, leases.
//!
//! Additive layer over the legacy dialogue storage API (which is
//! unchanged). Backends implement only the guarantees they can prove and
//! report the rest through [`Capabilities`]; unsupported operations return
//! [`StorageError::Unsupported`] and are never emulated.
//!
//! Outcome contract: conditional mismatches are reported as values
//! (`Changed`/`Existing`), never as errors. `Err` is reserved for backend
//! failures (transport, corruption of the storage itself, exhausted
//! internal retries). Implementations should perform their work when the
//! returned future is first polled, not at call time.
//!
//! Cancellation contract: dropping a future mid-operation can leave the
//! outcome unknown. Conditional operations are retry-safe with the same
//! version token (a retry converges to the winner's value instead of
//! overwriting it); blind retries after an ambiguous outcome are forbidden.
//! Conditional replace/remove apply only to a *present* value whose version
//! still matches; absent or tombstone state always yields
//! [`ConditionalOutcome::Changed`] regardless of the token version.
//!
//! Transactions: [`TransactionalStorage`] begins a [`Transaction`] handle
//! that implements the same Kv/Versioned/Lease traits plus
//! commit/rollback. Backends that cannot offer transactional semantics
//! simply do not implement it and report `transactions: false`.

use std::{
    collections::HashMap,
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use futures::future::BoxFuture;

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls",
    feature = "redis-storage",
    feature = "turso-storage"
))]
pub(crate) fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls",
    feature = "redis-storage",
    feature = "turso-storage"
))]
/// Computes the lease deadline in unix milliseconds, rejecting TTLs that
/// are not representable in `i64` milliseconds from now (audit B7-D02,
/// maintainer triage P0): validation happens before any write, uniformly
/// for every backend, so an absurd TTL can neither wrap into the past
/// (exclusivity loss) nor panic after a partial mutation.
pub(crate) fn deadline_unix_ms(ttl: Duration) -> Result<i64, StorageError> {
    // Audit hunt D4: round sub-millisecond remainders UP so a nonzero
    // TTL never stores an already-expired deadline (the stored ms
    // deadline is compared against a floored `now`).
    let ttl_ms = ttl.as_millis() + u128::from(!ttl.subsec_nanos().is_multiple_of(1_000_000));
    let ttl_ms = i64::try_from(ttl_ms)
        .map_err(|_| StorageError::Unsupported("lease ttl out of representable range"))?;
    now_unix_ms()
        .checked_add(ttl_ms)
        .ok_or(StorageError::Unsupported("lease ttl out of representable range"))
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls",
    feature = "redis-storage",
    feature = "turso-storage"
))]
/// Client-side lease deadline as an `Instant`, validated the same way
/// (before any write; audit B7-D02).
pub(crate) fn checked_instant_deadline(ttl: Duration) -> Result<Instant, StorageError> {
    // Validate the stored representation first; the Instant bound is
    // platform-defined, so a representable-ms TTL that overflows the
    // platform Instant is rejected too rather than panicking later.
    let _ = deadline_unix_ms(ttl)?;
    Instant::now()
        .checked_add(ttl)
        .ok_or(StorageError::Unsupported("lease ttl out of representable range"))
}

/// Shared transaction state for sqlx backends (audit B7-D01/F7,
/// maintainer triage P0): the live `sqlx::Transaction` sits behind a
/// mutex in an `Option`. Operations lock and require `Some`, so futures
/// created before commit/rollback/drop fail with a typed error instead
/// of executing in autocommit mode on a pooled connection.
/// `commit`/`rollback` take the transaction out exactly once; dropping
/// the state drops the `sqlx::Transaction`, whose own Drop queues a
/// rollback on the connection before it can return to the pool.
#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls"
))]
pub(crate) struct TxState<DB: sqlx::Database> {
    inner: Arc<tokio::sync::Mutex<Option<sqlx::Transaction<'static, DB>>>>,
    // Owner lifecycle (audit F8): the transaction owner (SqliteTx/PgTx)
    // sets `closed` on Drop/commit/rollback. Operation futures clone
    // this state; admission checks `closed` under the mutex, so an
    // unpolled escaped future fails typed after the owner disappears
    // instead of keeping the transaction alive through its Arc clone.
    // An operation already holding the mutex when the owner drops
    // completes inside the transaction (defined semantics); the sqlx
    // Transaction drops with the last state clone, queuing rollback.
    closed: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls"
))]
impl<DB: sqlx::Database> Clone for TxState<DB> {
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone(), closed: self.closed.clone() }
    }
}

/// Weak operation handle (audit F8): operation futures capture this
/// instead of a strong `TxState` clone, so dropping the transaction
/// owner releases the native transaction (and its pool connection)
/// even while unpolled escaped futures still exist. Upgrade happens
/// at poll time; an upgrade failure means the owner is gone and the
/// operation fails typed instead of keeping the transaction alive.
#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls"
))]
pub(crate) struct TxWeak<DB: sqlx::Database> {
    inner: std::sync::Weak<tokio::sync::Mutex<Option<sqlx::Transaction<'static, DB>>>>,
    closed: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls"
))]
impl<DB: sqlx::Database> TxWeak<DB> {
    /// Upgrades to a strong state handle at poll time. `None` means
    /// the owner (and every strong handle) is gone: the transaction
    /// has been dropped and its connection released.
    pub fn upgrade(&self) -> Option<TxState<DB>> {
        self.inner.upgrade().map(|inner| TxState { inner, closed: self.closed.clone() })
    }
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls"
))]
impl<DB: sqlx::Database> TxState<DB> {
    pub fn new(tx: sqlx::Transaction<'static, DB>) -> Self {
        Self {
            inner: Arc::new(tokio::sync::Mutex::new(Some(tx))),
            closed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    /// Closes admission of new operations (owner Drop / commit / rollback).
    pub fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Weak handle for operation futures: capturing this instead of a
    /// strong clone lets the transaction (and its pool connection)
    /// actually drop when the owner drops, even if unpolled futures
    /// still exist (audit F8).
    pub fn downgrade(&self) -> TxWeak<DB> {
        TxWeak { inner: Arc::downgrade(&self.inner), closed: self.closed.clone() }
    }

    /// Locks the state and requires an active transaction.
    pub async fn lock_active(
        &self,
    ) -> Result<tokio::sync::MutexGuard<'_, Option<sqlx::Transaction<'static, DB>>>, StorageError>
    {
        let guard = self.inner.lock().await;
        if guard.is_none() || self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(StorageError::Unsupported("transaction already finished"));
        }
        Ok(guard)
    }

    /// Test-only handle to the inner mutex (deterministic cancellation
    /// tests synchronize on it instead of sleeping).
    #[cfg(test)]
    pub(crate) fn inner_for_test(
        &self,
    ) -> Arc<tokio::sync::Mutex<Option<sqlx::Transaction<'static, DB>>>> {
        self.inner.clone()
    }

    /// Takes the transaction out (commit/rollback paths). A second take
    /// — or any op after commit/rollback/drop — is a typed error.
    pub async fn take(&self) -> Result<sqlx::Transaction<'static, DB>, StorageError> {
        self.close();
        self.inner
            .lock()
            .await
            .take()
            .ok_or(StorageError::Unsupported("transaction already finished"))
    }
}

/// Rejects TTLs whose Instant deadline is not representable, before any
/// mutation (audit B7-D02 conformance for the in-memory backend, which
/// has no i64-ms store but must not silently accept absurd TTLs either).
pub(crate) fn validate_instant_ttl(ttl: Duration) -> Result<Instant, StorageError> {
    // Audit hunt D5: apply the same millisecond-representability bound
    // as the SQL backends' `deadline_unix_ms`, so absurd TTLs are
    // rejected uniformly on every backend (InMem previously accepted
    // TTLs whose Instant saturates but whose ms count overflows i64).
    let ttl_ms = i64::try_from(ttl.as_millis())
        .map_err(|_| StorageError::Unsupported("lease ttl out of representable range"))?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    now_ms
        .checked_add(ttl_ms)
        .ok_or(StorageError::Unsupported("lease ttl out of representable range"))?;
    Instant::now()
        .checked_add(ttl)
        .ok_or(StorageError::Unsupported("lease ttl out of representable range"))
}

pub(crate) fn add_duration(now: Instant, ttl: Duration) -> Instant {
    // Saturating add: halving loop keeps absurd TTLs from panicking.
    let mut ttl = ttl;
    loop {
        match now.checked_add(ttl) {
            Some(deadline) => return deadline,
            None => ttl /= 2,
        }
    }
}

/// Validated namespace for scoped keys (e.g. `"dialogue"`, `"stats:v1"`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Scope(String);

impl Scope {
    pub fn new(scope: &str) -> Result<Self, StorageError> {
        let valid_len = (1..=128).contains(&scope.len());
        let valid_chars =
            scope.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'));
        let valid_edges =
            !scope.starts_with(['_', '-', '.', ':']) && !scope.ends_with(['_', '-', '.', ':']);
        if valid_len && valid_chars && valid_edges {
            Ok(Self(scope.to_owned()))
        } else {
            Err(StorageError::InvalidScope)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::str::FromStr for Scope {
    type Err = StorageError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

/// A key inside a [`Scope`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScopedKey {
    scope: Scope,
    key: String,
}

impl ScopedKey {
    pub fn new(scope: Scope, key: impl Into<String>) -> Result<Self, StorageError> {
        let key = key.into();
        let valid = !key.is_empty() && key.len() <= 512 && key.chars().all(|c| !c.is_control());
        if !valid {
            return Err(StorageError::InvalidKey);
        }
        Ok(Self { scope, key })
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

impl fmt::Display for ScopedKey {
    /// Debug rendering only (`scope:key`); not parseable, because both
    /// parts may themselves contain `:`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.scope, self.key)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct VersionData {
    instance: u64,
    key: ScopedKey,
    counter: u64,
}

/// Opaque version token for one observed key state.
///
/// Tokens distinguish delete→recreate of the same key even when the stored
/// bytes are identical (ABA protection), or the backend must not claim
/// versioned CAS support. A token is bound to the issuing storage instance
/// and to its key: conditional operations with a foreign-instance or
/// foreign-key token never apply. SQL backends use instance `0`, meaning
/// tokens are interchangeable between handles to the *same* database;
/// using a token against a different database is API misuse.
#[derive(Clone)]
pub struct Version(Arc<dyn std::any::Any + Send + Sync>);

impl Version {
    /// Backend-implementor constructor. Tokens are a correctness contract,
    /// not a security boundary.
    pub fn new(instance: u64, key: ScopedKey, counter: u64) -> Self {
        Self(Arc::new(VersionData { instance, key, counter }))
    }

    pub fn instance_id(&self) -> Option<u64> {
        self.downcast_ref::<VersionData>().map(|d| d.instance)
    }

    pub fn scoped_key(&self) -> Option<&ScopedKey> {
        self.downcast_ref::<VersionData>().map(|d| &d.key)
    }

    pub fn counter(&self) -> Option<u64> {
        self.downcast_ref::<VersionData>().map(|d| d.counter)
    }

    /// The counter iff this token was issued by `instance` for exactly `key`.
    pub(crate) fn counter_for(&self, instance: u64, key: &ScopedKey) -> Option<u64> {
        self.downcast_ref::<VersionData>()
            .filter(|d| d.instance == instance && &d.key == key)
            .map(|d| d.counter)
    }

    #[cfg(all(feature = "cloudflare-sqlite-storage", target_arch = "wasm32"))]
    pub(crate) fn from_backend<T: Send + Sync + 'static>(token: T) -> Self {
        Self(Arc::new(token))
    }

    pub(crate) fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        (*self.0).downcast_ref::<T>()
    }
}

impl fmt::Debug for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Version(..)")
    }
}

/// Errors of the V2 contracts. Payloads are never embedded: stored values
/// and keys must not leak into diagnostics.
#[derive(Debug)]
pub enum StorageError {
    NotFound,
    /// Reserved for precondition failures and internal retry exhaustion;
    /// ordinary version races are reported as outcomes, not errors.
    VersionConflict,
    /// The lease expired or was fenced out by a newer acquisition.
    LeaseLost,
    Unsupported(&'static str),
    InvalidScope,
    InvalidKey,
    Backend(Box<dyn std::error::Error + Send + Sync>),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("key not found"),
            Self::VersionConflict => f.write_str("version conflict"),
            Self::LeaseLost => f.write_str("lease lost"),
            Self::Unsupported(what) => write!(f, "unsupported: {what}"),
            Self::InvalidScope => f.write_str("invalid scope"),
            Self::InvalidKey => f.write_str("invalid key"),
            Self::Backend(err) => write!(f, "storage backend error: {err}"),
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(err) => Some(err.as_ref()),
            _ => None,
        }
    }
}

/// Observable state of one key at one read.
#[derive(Clone, Debug)]
pub enum Observed {
    Present { value: Vec<u8>, version: Version },
    Absent { version: Version },
}

/// Outcome of a conditional insert.
#[derive(Clone, Debug)]
pub enum InsertOutcome {
    Inserted,
    /// Another writer won; carries the winner's current value and version.
    Existing {
        value: Vec<u8>,
        version: Version,
    },
}

/// Outcome of a conditional replace/remove.
#[derive(Clone, Debug)]
pub enum ConditionalOutcome {
    Applied,
    /// The token did not match a present value (changed, deleted, or
    /// foreign-instance/foreign-key). Carries the current state
    /// (`None` = key currently absent). Nothing was written.
    Changed {
        current: Option<(Vec<u8>, Version)>,
    },
}

/// Backend capability report. `false` means the corresponding operation
/// returns [`StorageError::Unsupported`] — never an emulation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub versioned_cas: bool,
    pub leases: bool,
    pub transactions: bool,
}

/// Raw byte access to scoped keys.
pub trait KvStorage: Send + Sync + 'static {
    type Error: std::error::Error + Send + Sync + 'static;

    fn capabilities(&self) -> Capabilities;

    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, Self::Error>>;

    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), Self::Error>>;

    /// Removes the key. Idempotent: removing an absent key succeeds.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), Self::Error>>;
}

/// Versioned compare-and-swap with ABA protection.
pub trait VersionedStorage: Send + Sync + 'static {
    type Error: std::error::Error + Send + Sync + 'static;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, ..Default::default() }
    }

    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, Self::Error>>;

    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, Self::Error>>;

    /// Replaces the value only if a present value's version still equals
    /// `expected`. On mismatch nothing is written.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>>;

    /// Removes the key only if a present value's version still equals
    /// `expected`.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>>;
}

/// A held lease: fencing token plus local deadline. Handles are not
/// serializable; they live only inside the acquiring process.
#[derive(Clone, Debug)]
pub struct Lease {
    key: ScopedKey,
    fencing: u64,
    deadline: Instant,
}

impl Lease {
    /// Backend-implementor constructor.
    pub fn from_parts(key: ScopedKey, fencing: u64, deadline: Instant) -> Self {
        Self { key, fencing, deadline }
    }

    pub fn key(&self) -> &ScopedKey {
        &self.key
    }

    /// Monotonic fencing token: every successful acquisition of this key
    /// (including after expiry) yields a strictly larger value.
    pub fn fencing_token(&self) -> u64 {
        self.fencing
    }

    pub fn expires_at(&self) -> Instant {
        self.deadline
    }
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls",
    feature = "turso-storage"
))]
/// Draws the fencing token for an acquisition made inside a
/// transaction (audit hunt D6): the in-tx lease-row increment is
/// rolled back with the transaction, so the next acquisition would
/// reissue the identical token and the escaped pre-rollback handle
/// could renew/release the new holder. The per-instance counter
/// (shared by every handle/transaction from the same opened storage)
/// lives outside any transaction — drawn values are burned on
/// rollback, never reissued by this instance — and is maxed with the
/// current row fencing read inside the transaction, which keeps
/// autocommit draws (row-based) and in-tx draws mutually monotonic
/// under the write lock / row lock that serializes competing
/// acquirers. (Residual: Turso MVCC snapshot reads can be stale;
/// a conflicting commit dooms the transaction for caller retry,
/// per the `Transaction` contract.)
pub(crate) fn draw_tx_fencing(counter: &std::sync::atomic::AtomicU64, row_fencing: u64) -> u64 {
    use std::sync::atomic::Ordering;
    loop {
        let current = counter.load(Ordering::Relaxed);
        let next = current.max(row_fencing).saturating_add(1);
        if counter
            .compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return next;
        }
    }
}

/// Expiring leases with fencing tokens (job-claim primitive).
pub trait LeaseStorage: Send + Sync + 'static {
    type Error: std::error::Error + Send + Sync + 'static;

    fn capabilities(&self) -> Capabilities {
        Capabilities { leases: true, ..Default::default() }
    }

    /// Acquires the lease iff it is free or expired. `None` = held by another
    /// live lease. A zero TTL acquires an already-expired lease (renewal
    /// will fail and the next acquisition succeeds).
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, Self::Error>>;

    /// Extends the lease iff it is still ours (same fencing token, not
    /// expired). `false` = lost; the caller must stop acting on the lease.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn renew(&self, lease: &Lease, ttl: Duration) -> BoxFuture<'static, Result<bool, Self::Error>>;

    /// Releases iff the fencing token is still ours. Returns `true` even if
    /// the lease already expired, as long as nobody else fenced it out.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, Self::Error>>;
}

/// A transaction scope over a [`TransactionalStorage`] backend.
///
/// Operations inside the transaction use the same Kv/Versioned/Lease
/// contracts as the autocommit ones. Dropping a transaction without
/// commit/rollback must leave no partial effects (backend documented);
/// callers should always finish explicitly. A failed operation may doom
/// the transaction (MVCC conflicts auto-roll-back in Turso); the caller
/// retries the whole transaction, never a single statement.
///
/// Isolation is backend-defined (conformance hunt D7–D10): InMem and
/// Turso MVCC read a begin-time snapshot and validate written keys at
/// commit (disjoint writes merge); Postgres reads READ COMMITTED
/// (each statement sees newly committed data and conditional
/// operations re-evaluate against current rows); SQLite/Turso WAL
/// `BEGIN IMMEDIATE` blocks concurrent writers and a second `begin()`
/// until the transaction finishes. Callers must not depend on
/// cross-backend identical conflict outcomes or read visibility
/// inside a transaction.
pub trait Transaction: Send + 'static {
    type Error: std::error::Error + Send + Sync + 'static;

    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn commit(self) -> BoxFuture<'static, Result<(), Self::Error>>;

    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn rollback(self) -> BoxFuture<'static, Result<(), Self::Error>>;
}

/// Begins [`Transaction`] scopes.
pub trait TransactionalStorage: Send + Sync + 'static {
    type Error: std::error::Error + Send + Sync + 'static;
    type Tx: Transaction<Error = Self::Error>;

    fn capabilities(&self) -> Capabilities {
        Capabilities { transactions: true, ..Default::default() }
    }

    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn begin(&self) -> BoxFuture<'static, Result<Self::Tx, Self::Error>>;
}

#[derive(Clone)]
struct InMemEntry {
    value: Option<Vec<u8>>,
    version: u64,
}

#[derive(Clone)]
struct InMemLease {
    fencing: u64,
    deadline: Instant,
    /// Audit hunt D1: SQL-family release keeps the row (deadline=0)
    /// so repeat releases still match the fencing token; mirror that
    /// here instead of deleting the row (second release = false was
    /// the InMem-only divergence).
    released: bool,
}

struct InMemState {
    entries: HashMap<ScopedKey, InMemEntry>,
    leases: HashMap<ScopedKey, InMemLease>,
    /// Bumped on every successful mutation; transaction commit validates it.
    generation: u64,
}

struct InMemSnapshot {
    entries: HashMap<ScopedKey, InMemEntry>,
    leases: HashMap<ScopedKey, InMemLease>,
}

struct InMemInner {
    instance_id: u64,
    state: Mutex<InMemState>,
    next_fencing: Arc<std::sync::atomic::AtomicU64>,
}

fn mem_put(entries: &mut HashMap<ScopedKey, InMemEntry>, key: ScopedKey, value: Vec<u8>) {
    let entry = entries.entry(key).or_insert_with(|| InMemEntry { value: None, version: 0 });
    entry.version += 1;
    entry.value = Some(value);
}

fn mem_remove_present(entries: &mut HashMap<ScopedKey, InMemEntry>, key: &ScopedKey) -> bool {
    match entries.get_mut(key) {
        Some(entry) if entry.value.is_some() => {
            entry.version += 1;
            entry.value = None;
            true
        }
        _ => false,
    }
}

fn mem_observe(
    entries: &HashMap<ScopedKey, InMemEntry>,
    instance_id: u64,
    key: &ScopedKey,
) -> Observed {
    match entries.get(key) {
        Some(entry) if entry.value.is_some() => Observed::Present {
            value: entry.value.clone().unwrap(),
            version: Version::new(instance_id, key.clone(), entry.version),
        },
        Some(entry) => {
            Observed::Absent { version: Version::new(instance_id, key.clone(), entry.version) }
        }
        None => Observed::Absent { version: Version::new(instance_id, key.clone(), 0) },
    }
}

fn mem_insert_if_absent(
    entries: &mut HashMap<ScopedKey, InMemEntry>,
    instance_id: u64,
    key: ScopedKey,
    value: Vec<u8>,
) -> InsertOutcome {
    let entry =
        entries.entry(key.clone()).or_insert_with(|| InMemEntry { value: None, version: 0 });
    if let Some(existing) = &entry.value {
        return InsertOutcome::Existing {
            value: existing.clone(),
            version: Version::new(instance_id, key, entry.version),
        };
    }
    entry.version += 1;
    entry.value = Some(value);
    InsertOutcome::Inserted
}

fn mem_replace_if_version(
    entries: &mut HashMap<ScopedKey, InMemEntry>,
    instance_id: u64,
    key: &ScopedKey,
    expected: &Version,
    value: Vec<u8>,
) -> ConditionalOutcome {
    match entries.get_mut(key) {
        Some(entry)
            if entry.value.is_some()
                && expected.counter_for(instance_id, key) == Some(entry.version) =>
        {
            entry.version += 1;
            entry.value = Some(value);
            ConditionalOutcome::Applied
        }
        Some(entry) => ConditionalOutcome::Changed {
            current: entry
                .value
                .clone()
                .map(|value| (value, Version::new(instance_id, key.clone(), entry.version))),
        },
        None => ConditionalOutcome::Changed { current: None },
    }
}

fn mem_remove_if_version(
    entries: &mut HashMap<ScopedKey, InMemEntry>,
    instance_id: u64,
    key: &ScopedKey,
    expected: &Version,
) -> ConditionalOutcome {
    match entries.get_mut(key) {
        Some(entry)
            if entry.value.is_some()
                && expected.counter_for(instance_id, key) == Some(entry.version) =>
        {
            entry.version += 1;
            entry.value = None;
            ConditionalOutcome::Applied
        }
        Some(entry) => ConditionalOutcome::Changed {
            current: entry
                .value
                .clone()
                .map(|value| (value, Version::new(instance_id, key.clone(), entry.version))),
        },
        None => ConditionalOutcome::Changed { current: None },
    }
}

fn mem_acquire(
    leases: &mut HashMap<ScopedKey, InMemLease>,
    next_fencing: &std::sync::atomic::AtomicU64,
    key: ScopedKey,
    ttl: Duration,
) -> Option<Lease> {
    let now = Instant::now();
    if leases.get(&key).is_some_and(|current| !current.released && current.deadline > now) {
        return None;
    }
    let fencing = next_fencing.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let deadline = add_duration(now, ttl);
    leases.insert(key.clone(), InMemLease { fencing, deadline, released: false });
    Some(Lease { key, fencing, deadline })
}

fn mem_renew(leases: &mut HashMap<ScopedKey, InMemLease>, lease: &Lease, ttl: Duration) -> bool {
    let now = Instant::now();
    match leases.get_mut(lease.key()) {
        Some(current)
            if current.fencing == lease.fencing && !current.released && current.deadline > now =>
        {
            current.deadline = add_duration(now, ttl);
            true
        }
        _ => false,
    }
}

fn mem_release(leases: &mut HashMap<ScopedKey, InMemLease>, lease: &Lease) -> bool {
    // Audit hunt D1: keep the row as a released tombstone (like the
    // SQL family's deadline=0) so repeat releases of the same token
    // still report true until somebody else fences it out.
    match leases.get_mut(lease.key()) {
        Some(cur) if cur.fencing == lease.fencing => {
            cur.released = true;
            true
        }
        _ => false,
    }
}

// Bare Wasm's std has no monotonic clock. Emscripten and WASI have
// host-backed std clocks; enabling an unrelated Cargo feature (e.g. wasm-js
// entropy in a downstream crate) does not give bare Wasm a std clock.
#[path = "inmem_lease_policy.rs"]
mod inmem_lease_policy;

const IN_MEM_LEASES: bool =
    inmem_lease_policy::admits_leases(cfg!(target_family = "wasm"), cfg!(target_os = "unknown"));

fn in_mem_lease_operation<T>(
    operation: impl FnOnce() -> Result<T, StorageError> + Send + 'static,
) -> BoxFuture<'static, Result<T, StorageError>> {
    Box::pin(async move {
        if IN_MEM_LEASES {
            operation()
        } else {
            Err(StorageError::Unsupported("in-memory leases require a monotonic clock"))
        }
    })
}

/// In-memory V2 storage (std only): byte KV, versioned CAS and snapshot
/// transactions. Leases require a monotonic std clock (not bare Wasm).
///
/// Work is deferred to first poll like remote backends: dropping the
/// returned future performs no mutation.
pub struct InMemKvStorage {
    inner: Arc<InMemInner>,
}

static NEXT_INSTANCE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl InMemKvStorage {
    fn construct() -> Self {
        let instance_id = NEXT_INSTANCE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            inner: Arc::new(InMemInner {
                instance_id,
                state: Mutex::new(InMemState {
                    entries: HashMap::new(),
                    leases: HashMap::new(),
                    generation: 0,
                }),
                // Audit hunt D2: seed at 1 so the first-ever lease has
                // fencing 1 like every other backend (was 0 here).
                next_fencing: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            }),
        }
    }

    pub fn new() -> Arc<Self> {
        Arc::new(Self::construct())
    }
}

impl Default for InMemKvStorage {
    fn default() -> Self {
        Self::construct()
    }
}

impl KvStorage for InMemKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: IN_MEM_LEASES, transactions: true }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        Box::pin(async move {
            let state = inner.state.lock().unwrap();
            Ok(state.entries.get(&key).and_then(|e| e.value.clone()))
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut state = inner.state.lock().unwrap();
            mem_put(&mut state.entries, key, value);
            state.generation += 1;
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        Box::pin(async move {
            let mut state = inner.state.lock().unwrap();
            if mem_remove_present(&mut state.entries, &key) {
                state.generation += 1;
            }
            Ok(())
        })
    }
}

impl VersionedStorage for InMemKvStorage {
    type Error = StorageError;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        Box::pin(async move {
            let state = inner.state.lock().unwrap();
            Ok(mem_observe(&state.entries, inner.instance_id, &key))
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut state = inner.state.lock().unwrap();
            let outcome = mem_insert_if_absent(&mut state.entries, inner.instance_id, key, value);
            if matches!(outcome, InsertOutcome::Inserted) {
                state.generation += 1;
            }
            Ok(outcome)
        })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        Box::pin(async move {
            let mut state = inner.state.lock().unwrap();
            let outcome = mem_replace_if_version(
                &mut state.entries,
                inner.instance_id,
                &key,
                &expected,
                value,
            );
            if matches!(outcome, ConditionalOutcome::Applied) {
                state.generation += 1;
            }
            Ok(outcome)
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        Box::pin(async move {
            let mut state = inner.state.lock().unwrap();
            let outcome =
                mem_remove_if_version(&mut state.entries, inner.instance_id, &key, &expected);
            if matches!(outcome, ConditionalOutcome::Applied) {
                state.generation += 1;
            }
            Ok(outcome)
        })
    }
}

impl LeaseStorage for InMemKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { leases: IN_MEM_LEASES, ..Default::default() }
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let inner = Arc::clone(&self.inner);
        in_mem_lease_operation(move || {
            let _ = validate_instant_ttl(ttl)?;
            let mut state = inner.state.lock().unwrap();
            let lease = mem_acquire(&mut state.leases, &inner.next_fencing, key, ttl);
            if lease.is_some() {
                state.generation += 1;
            }
            Ok(lease)
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let inner = Arc::clone(&self.inner);
        let lease = lease.clone();
        in_mem_lease_operation(move || {
            let _ = validate_instant_ttl(ttl)?;
            let mut state = inner.state.lock().unwrap();
            let renewed = mem_renew(&mut state.leases, &lease, ttl);
            if renewed {
                state.generation += 1;
            }
            Ok(renewed)
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let inner = Arc::clone(&self.inner);
        let lease = lease.clone();
        in_mem_lease_operation(move || {
            let mut state = inner.state.lock().unwrap();
            let released = mem_release(&mut state.leases, &lease);
            if released {
                state.generation += 1;
            }
            Ok(released)
        })
    }
}

/// Snapshot transaction for [`InMemKvStorage`]: operations run against a
/// private copy taken at `begin()`; `commit()` swaps it in when nothing
/// intervened (generation fast path), otherwise it validates the
/// transaction's written keys against the begin-time base (hunt D7:
/// disjoint intervening writes merge instead of failing the whole
/// commit, and an empty commit poisons nobody) and applies only the
/// transaction's own writes. A written key changed underneath fails
/// with [`StorageError::VersionConflict`] and nothing is applied.
pub struct InMemTx {
    inner: Arc<InMemInner>,
    snapshot: Arc<Mutex<InMemSnapshot>>,
    base_generation: u64,
    base_entries: std::collections::HashMap<ScopedKey, InMemEntry>,
    base_leases: std::collections::HashMap<ScopedKey, InMemLease>,
    finished: Arc<AtomicBool>,
}

// Owner drop closes admission for escaped operation futures (audit
// F8, InMem variant): unpolled futures fail typed instead of mutating
// the detached snapshot and reporting success.
impl Drop for InMemTx {
    fn drop(&mut self) {
        self.finished.store(true, Ordering::SeqCst);
    }
}

impl TransactionalStorage for InMemKvStorage {
    type Error = StorageError;
    type Tx = InMemTx;

    fn begin(&self) -> BoxFuture<'static, Result<InMemTx, StorageError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let state = inner.state.lock().unwrap();
            Ok(InMemTx {
                inner: Arc::clone(&inner),
                snapshot: Arc::new(Mutex::new(InMemSnapshot {
                    entries: state.entries.clone(),
                    leases: state.leases.clone(),
                })),
                base_generation: state.generation,
                base_entries: state.entries.clone(),
                base_leases: state.leases.clone(),
                finished: Arc::new(AtomicBool::new(false)),
            })
        })
    }
}

impl Transaction for InMemTx {
    type Error = StorageError;

    fn commit(self) -> BoxFuture<'static, Result<(), StorageError>> {
        Box::pin(async move {
            self.finished.store(true, Ordering::SeqCst);
            let mut snapshot = self.snapshot.lock().unwrap();
            let mut state = self.inner.state.lock().unwrap();
            if state.generation == self.base_generation {
                state.entries = std::mem::take(&mut snapshot.entries);
                state.leases = std::mem::take(&mut snapshot.leases);
                state.generation += 1;
                return Ok(());
            }
            // Per-key validation (hunt D7): intervening mutations to
            // keys this transaction did not write merge cleanly; a
            // written key whose live state left its begin-time base
            // (version/value or lease fencing) conflicts. Entry and
            // lease keys are never removed from the maps (deletes and
            // releases are tombstones), so diffing the working copy
            // against the base covers every write.
            let entry_same = |a: Option<&InMemEntry>, b: Option<&InMemEntry>| match (a, b) {
                (None, None) => true,
                (Some(a), Some(b)) => a.version == b.version && a.value == b.value,
                _ => false,
            };
            let lease_same = |a: Option<&InMemLease>, b: Option<&InMemLease>| match (a, b) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.fencing == b.fencing && a.deadline == b.deadline && a.released == b.released
                }
                _ => false,
            };
            let working_entries = std::mem::take(&mut snapshot.entries);
            let mut dirty_entries: Vec<(ScopedKey, InMemEntry)> = Vec::new();
            for (key, entry) in &working_entries {
                if !entry_same(self.base_entries.get(key), Some(entry)) {
                    if !entry_same(state.entries.get(key), self.base_entries.get(key)) {
                        return Err(StorageError::VersionConflict);
                    }
                    dirty_entries.push((key.clone(), entry.clone()));
                }
            }
            let working_leases = std::mem::take(&mut snapshot.leases);
            let mut dirty_leases: Vec<(ScopedKey, InMemLease)> = Vec::new();
            for (key, lease) in &working_leases {
                if !lease_same(self.base_leases.get(key), Some(lease)) {
                    if !lease_same(state.leases.get(key), self.base_leases.get(key)) {
                        return Err(StorageError::VersionConflict);
                    }
                    dirty_leases.push((key.clone(), lease.clone()));
                }
            }
            let applied_any = !dirty_entries.is_empty() || !dirty_leases.is_empty();
            for (key, entry) in dirty_entries {
                state.entries.insert(key, entry);
            }
            for (key, lease) in dirty_leases {
                state.leases.insert(key, lease);
            }
            if applied_any {
                state.generation += 1;
            }
            Ok(())
        })
    }

    fn rollback(self) -> BoxFuture<'static, Result<(), StorageError>> {
        Box::pin(async move {
            self.finished.store(true, Ordering::SeqCst);
            Ok(())
        })
    }
}

impl KvStorage for InMemTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: IN_MEM_LEASES, transactions: true }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let key = key.clone();
        Box::pin(async move {
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            Ok(state.entries.get(&key).and_then(|e| e.value.clone()))
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        Box::pin(async move {
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            mem_put(&mut state.entries, key, value);
            Ok(())
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let key = key.clone();
        Box::pin(async move {
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            mem_remove_present(&mut state.entries, &key);
            Ok(())
        })
    }
}

impl VersionedStorage for InMemTx {
    type Error = StorageError;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let instance_id = self.inner.instance_id;
        let key = key.clone();
        Box::pin(async move {
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            Ok(mem_observe(&state.entries, instance_id, &key))
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let instance_id = self.inner.instance_id;
        Box::pin(async move {
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            Ok(mem_insert_if_absent(&mut state.entries, instance_id, key, value))
        })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let instance_id = self.inner.instance_id;
        let key = key.clone();
        Box::pin(async move {
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            Ok(mem_replace_if_version(&mut state.entries, instance_id, &key, &expected, value))
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let instance_id = self.inner.instance_id;
        let key = key.clone();
        Box::pin(async move {
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            Ok(mem_remove_if_version(&mut state.entries, instance_id, &key, &expected))
        })
    }
}

impl LeaseStorage for InMemTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { leases: IN_MEM_LEASES, ..Default::default() }
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let next_fencing = Arc::clone(&self.inner.next_fencing);
        in_mem_lease_operation(move || {
            let _ = validate_instant_ttl(ttl)?;
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            Ok(mem_acquire(&mut state.leases, &next_fencing, key, ttl))
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let lease = lease.clone();
        in_mem_lease_operation(move || {
            let _ = validate_instant_ttl(ttl)?;
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            Ok(mem_renew(&mut state.leases, &lease, ttl))
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let finished = Arc::clone(&self.finished);
        let lease = lease.clone();
        in_mem_lease_operation(move || {
            let snapshot = snapshot
                .upgrade()
                .ok_or(StorageError::Unsupported("transaction already finished"))?;
            let mut state = snapshot.lock().unwrap();
            if finished.load(Ordering::SeqCst) {
                return Err(StorageError::Unsupported("transaction already finished"));
            }
            Ok(mem_release(&mut state.leases, &lease))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(scope: &str, key: &str) -> ScopedKey {
        ScopedKey::new(Scope::new(scope).unwrap(), key).unwrap()
    }

    #[test]
    fn scope_validation_rejects_empty_and_delimiter_edges() {
        assert!(Scope::new("dialogue").is_ok());
        assert!(Scope::new("stats:v1").is_ok());
        assert!(Scope::new("").is_err());
        assert!(Scope::new("-bad").is_err());
        assert!(Scope::new("bad scope").is_err());
        assert!(ScopedKey::new(Scope::new("s").unwrap(), "").is_err());
    }

    #[test]
    fn scope_and_key_length_boundaries() {
        assert!(Scope::new(&"a".repeat(128)).is_ok());
        assert!(Scope::new(&"a".repeat(129)).is_err());
        let scope = Scope::new("s").unwrap();
        assert!(ScopedKey::new(scope.clone(), "k".repeat(512)).is_ok());
        assert!(ScopedKey::new(scope.clone(), "k".repeat(513)).is_err());
        assert!(ScopedKey::new(scope, "bad\u{0}key").is_err());
        assert!(ScopedKey::new(Scope::new("s").unwrap(), "bad\nkey").is_err());
    }

    #[tokio::test]
    async fn insert_if_absent_exactly_one_wins() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        let first = storage.insert_if_absent(k.clone(), b"a".to_vec()).await.unwrap();
        assert!(matches!(first, InsertOutcome::Inserted));
        let second = storage.insert_if_absent(k.clone(), b"b".to_vec()).await.unwrap();
        match second {
            InsertOutcome::Existing { value, .. } => assert_eq!(value, b"a"),
            InsertOutcome::Inserted => panic!("second insert must not win"),
        }
    }

    #[tokio::test]
    async fn stale_version_token_cannot_overwrite_delete_recreate() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"same".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        // Delete + recreate with identical bytes: version must differ (ABA).
        storage.remove(&k).await.unwrap();
        storage.put(k.clone(), b"same".to_vec()).await.unwrap();
        let outcome = storage.replace_if_version(&k, version, b"stale".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Changed { .. }));
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"same".as_slice()));
    }

    #[tokio::test]
    async fn conditional_replace_with_current_version_applies() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"v1".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        let outcome = storage.replace_if_version(&k, version, b"v2".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Applied));
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"v2".as_slice()));
    }

    #[tokio::test]
    async fn remove_if_version_applies_only_for_current_present_version() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"v1".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        // Wrong-key token must not apply.
        let other = key("dialogue", "chat-2");
        let outcome = storage.remove_if_version(&other, version.clone()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Changed { current: None }));
        // Current-version token applies exactly once.
        let outcome = storage.remove_if_version(&k, version.clone()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Applied));
        assert_eq!(storage.get(&k).await.unwrap(), None);
        // Same token again: tombstone state never applies.
        let outcome = storage.remove_if_version(&k, version).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Changed { current: None }));
    }

    #[tokio::test]
    async fn foreign_instance_token_never_applies() {
        let a = InMemKvStorage::new();
        let b = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        a.put(k.clone(), b"a".to_vec()).await.unwrap();
        b.put(k.clone(), b"a".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = a.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        let outcome = b.replace_if_version(&k, version, b"foreign".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Changed { .. }));
        assert_eq!(b.get(&k).await.unwrap().as_deref(), Some(b"a".as_slice()));
    }

    #[tokio::test]
    async fn observe_absent_then_insert_after_remove() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        let Observed::Absent { .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected absent");
        };
        storage.put(k.clone(), b"v1".to_vec()).await.unwrap();
        storage.remove(&k).await.unwrap();
        let Observed::Absent { .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected absent after remove");
        };
        let outcome = storage.insert_if_absent(k.clone(), b"v2".to_vec()).await.unwrap();
        assert!(matches!(outcome, InsertOutcome::Inserted));
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"v2".as_slice()));
    }

    #[tokio::test]
    async fn scopes_are_isolated() {
        let storage = InMemKvStorage::new();
        let a = key("scope-a", "k");
        let b = key("scope-b", "k");
        storage.put(a.clone(), b"a".to_vec()).await.unwrap();
        assert_eq!(storage.get(&b).await.unwrap(), None);
        storage.put(b, b"b".to_vec()).await.unwrap();
        assert_eq!(storage.get(&a).await.unwrap().as_deref(), Some(b"a".as_slice()));
    }

    #[tokio::test]
    async fn lease_excludes_second_acquirer_and_fences_stale_holder() {
        let storage = InMemKvStorage::new();
        let k = key("jobs", "job-1");
        let first = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().is_none());
        assert!(storage.renew(&first, Duration::from_secs(5)).await.unwrap());
        assert!(storage.release(&first).await.unwrap());
        // Stale holder can no longer renew or release after reacquisition.
        let second = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        assert!(!storage.renew(&first, Duration::from_secs(5)).await.unwrap());
        assert!(!storage.release(&first).await.unwrap());
        assert!(storage.release(&second).await.unwrap());
    }

    #[tokio::test]
    async fn lease_expiry_blocks_renew_and_allows_reacquire() {
        let storage = InMemKvStorage::new();
        let k = key("jobs", "job-expire");
        let first = storage.acquire(k.clone(), Duration::from_millis(20)).await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(35)).await;
        assert!(!storage.renew(&first, Duration::from_secs(5)).await.unwrap());
        let second = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(second.fencing_token() > first.fencing_token());
        assert!(storage.release(&second).await.unwrap());
    }

    #[tokio::test]
    async fn first_fencing_token_is_one_like_other_backends() {
        // Audit hunt D2: InMem seeded its fencing counter at 0, so the
        // first-ever lease carried token 0 while SQL/Redis mint 1.
        let storage = InMemKvStorage::new();
        let lease = storage
            .acquire(key("jobs", "job-first-token"), Duration::from_secs(5))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(lease.fencing_token(), 1);
    }

    #[tokio::test]
    async fn double_release_matches_sql_family_semantics() {
        // Audit hunt D1: repeat release of our own (unfenced) token
        // stays true; after reacquisition the stale token is false.
        let storage = InMemKvStorage::new();
        let k = key("jobs", "job-double-release");
        let lease = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(storage.release(&lease).await.unwrap());
        assert!(storage.release(&lease).await.unwrap());
        let next = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap().unwrap();
        assert!(!storage.release(&lease).await.unwrap());
        assert!(storage.release(&next).await.unwrap());
    }

    #[cfg(any(
        feature = "sqlite-storage-nativetls",
        feature = "sqlite-storage-rustls",
        feature = "postgres-storage-nativetls",
        feature = "postgres-storage-rustls",
        feature = "redis-storage",
        feature = "turso-storage"
    ))]
    #[test]
    fn deadline_unix_ms_rounds_submillisecond_up() {
        // Audit hunt D4: a nonzero sub-ms TTL must produce a deadline
        // strictly after the floored now (never born expired), while
        // zero TTL stays at now.
        let before = now_unix_ms();
        let d = deadline_unix_ms(Duration::from_micros(500)).unwrap();
        assert!(d > before, "sub-ms TTL deadline {d} must exceed floored now {before}");
        let zero_before = now_unix_ms();
        let zero = deadline_unix_ms(Duration::ZERO).unwrap();
        let zero_after = now_unix_ms();
        assert!(zero_before <= zero && zero <= zero_after, "zero TTL deadline must be now");
    }

    #[tokio::test]
    async fn absurd_ttl_rejected_like_sql_family() {
        // Audit hunt D5: millisecond-unrepresentable TTLs are rejected
        // uniformly (previously InMem accepted via Instant saturation).
        let storage = InMemKvStorage::new();
        let k = key("jobs", "job-absurd-ttl");
        let err = storage
            .acquire(k.clone(), Duration::from_secs(10_000_000_000_000_000))
            .await
            .unwrap_err();
        assert!(matches!(err, StorageError::Unsupported(_)), "{err:?}");
    }

    #[tokio::test]
    async fn zero_ttl_lease_is_immediately_expired() {
        let storage = InMemKvStorage::new();
        let k = key("jobs", "job-zero");
        let lease = storage.acquire(k.clone(), Duration::ZERO).await.unwrap().unwrap();
        assert!(!storage.renew(&lease, Duration::from_secs(5)).await.unwrap());
        let next = storage.acquire(k.clone(), Duration::from_secs(5)).await.unwrap();
        assert!(next.is_some(), "expired zero-ttl lease must not block acquisition");
    }

    #[tokio::test]
    async fn unpolled_future_performs_no_mutation() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        drop(storage.put(k.clone(), b"never".to_vec()));
        assert_eq!(storage.get(&k).await.unwrap(), None);
    }

    #[test]
    fn inmem_capabilities_are_honest() {
        let caps = KvStorage::capabilities(&*InMemKvStorage::new());
        assert!(caps.versioned_cas && caps.leases && caps.transactions);
    }

    #[tokio::test]
    async fn tx_lease_capabilities_match_expiry_and_fencing() {
        let storage = InMemKvStorage::new();
        let k = key("jobs", "tx-lease");
        let ttl = Duration::from_secs(5);
        let tx = storage.begin().await.unwrap();
        assert!(LeaseStorage::capabilities(&*storage).leases);
        assert!(KvStorage::capabilities(&tx).leases && LeaseStorage::capabilities(&tx).leases);
        let expired = tx.acquire(k.clone(), Duration::ZERO).await.unwrap().unwrap();
        assert!(!tx.renew(&expired, ttl).await.unwrap());
        let next = tx.acquire(k.clone(), ttl).await.unwrap().unwrap();
        assert!(next.fencing_token() > expired.fencing_token());
        assert!(!tx.release(&expired).await.unwrap());
        assert!(tx.renew(&next, ttl).await.unwrap());
        tx.commit().await.unwrap();
        assert!(storage.acquire(k, ttl).await.unwrap().is_none());
        assert!(storage.release(&next).await.unwrap());
    }

    #[tokio::test]
    async fn tx_commit_applies_atomically_and_rollback_discards() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"in-tx".to_vec()).await.unwrap();
        // Outside readers still see the pre-transaction state.
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        tx.rollback().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"committed".to_vec()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"committed".as_slice()));
    }

    #[tokio::test]
    async fn tx_disjoint_external_put_does_not_conflict_commit() {
        // Hunt D7: InMem commit validated a single global generation,
        // so an intervening write to a DISJOINT key failed the commit
        // (PG/Turso-MVCC disjoint writes commit fine). Validation must
        // be per written key: disjoint external writes merge.
        let storage = InMemKvStorage::new();
        let k1 = key("dialogue", "chat-disjoint-1");
        let k2 = key("dialogue", "chat-disjoint-2");
        storage.put(k1.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k1.clone(), b"in-tx".to_vec()).await.unwrap();
        storage.put(k2.clone(), b"outside".to_vec()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k1).await.unwrap().as_deref(), Some(b"in-tx".as_slice()));
        assert_eq!(storage.get(&k2).await.unwrap().as_deref(), Some(b"outside".as_slice()));
    }

    #[tokio::test]
    async fn empty_tx_commit_does_not_poison_sibling_tx() {
        // Hunt D7: an empty commit bumped the global generation and
        // poisoned every sibling transaction begun before it.
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-sibling");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx_empty = storage.begin().await.unwrap();
        let tx = storage.begin().await.unwrap();
        tx_empty.commit().await.unwrap();
        tx.put(k.clone(), b"sibling".to_vec()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"sibling".as_slice()));
    }

    #[tokio::test]
    async fn tx_slow_path_conflict_applies_nothing_atomically() {
        // Hunt D7 review note: on the slow (per-key) path, a conflict
        // on any written key must apply NOTHING — including writes to
        // keys that would have validated cleanly.
        let storage = InMemKvStorage::new();
        let k1 = key("dialogue", "chat-atomic-1");
        let k2 = key("dialogue", "chat-atomic-2");
        storage.put(k1.clone(), b"base-1".to_vec()).await.unwrap();
        storage.put(k2.clone(), b"base-2".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k1.clone(), b"tx-1".to_vec()).await.unwrap();
        tx.put(k2.clone(), b"tx-2".to_vec()).await.unwrap();
        storage.put(k2.clone(), b"outside-2".to_vec()).await.unwrap();
        assert!(
            matches!(tx.commit().await, Err(StorageError::VersionConflict)),
            "written key changed underneath must conflict"
        );
        assert_eq!(
            storage.get(&k1).await.unwrap().as_deref(),
            Some(b"base-1".as_slice()),
            "conflicting commit must not partially apply k1"
        );
        assert_eq!(storage.get(&k2).await.unwrap().as_deref(), Some(b"outside-2".as_slice()));
    }

    #[tokio::test]
    async fn tx_lease_disjoint_external_put_does_not_conflict_commit() {
        // Hunt D7 lease arm: a lease taken inside the transaction
        // merges at commit despite a disjoint intervening write, and
        // the merged lease is live outside afterwards.
        let storage = InMemKvStorage::new();
        let lease_key = key("jobs", "job-tx-lease-disjoint");
        let other = key("dialogue", "chat-disjoint-lease");
        let tx = storage.begin().await.unwrap();
        let lease = tx
            .acquire(lease_key.clone(), Duration::from_secs(30))
            .await
            .unwrap()
            .expect("tx acquires the lease");
        storage.put(other.clone(), b"outside".to_vec()).await.unwrap();
        tx.commit().await.unwrap();
        assert!(
            storage.acquire(lease_key.clone(), Duration::from_secs(30)).await.unwrap().is_none(),
            "tx lease must be live after merged commit"
        );
        assert_eq!(storage.get(&other).await.unwrap().as_deref(), Some(b"outside".as_slice()));
        assert!(storage.release(&lease).await.unwrap());
    }

    #[tokio::test]
    async fn tx_op_created_before_rollback_fails_after_rollback() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        // Futures created before rollback must not execute against the
        // detached snapshot after the transaction finished (audit
        // B7-D03/F7, InMem variant; both write and read paths pinned —
        // a put-only test lets a get-only mutant survive, review note).
        let pending_put = tx.put(k.clone(), b"escaped".to_vec());
        let pending_get = tx.get(&k);
        tx.rollback().await.unwrap();
        assert!(
            pending_put.await.is_err(),
            "put future created before rollback must fail after it"
        );
        assert!(
            pending_get.await.is_err(),
            "get future created before rollback must fail after it"
        );

        // Owner drop (F8): retained unpolled ops must also fail typed.
        let tx = storage.begin().await.unwrap();
        let pending = tx.put(k.clone(), b"escaped".to_vec());
        drop(tx);
        assert!(pending.await.is_err(), "retained op after owner drop must fail typed");
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
    }

    #[tokio::test]
    async fn tx_commit_conflicts_when_storage_changed_since_begin() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        let tx = storage.begin().await.unwrap();
        tx.put(k.clone(), b"in-tx".to_vec()).await.unwrap();
        storage.put(k.clone(), b"outside".to_vec()).await.unwrap();
        let err = tx.commit().await.unwrap_err();
        assert!(matches!(err, StorageError::VersionConflict));
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"outside".as_slice()));
    }

    #[tokio::test]
    async fn tx_cas_within_snapshot() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"v1".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
            panic!("expected present");
        };
        let tx = storage.begin().await.unwrap();
        let outcome = tx.replace_if_version(&k, version, b"v2".to_vec()).await.unwrap();
        assert!(matches!(outcome, ConditionalOutcome::Applied));
        tx.commit().await.unwrap();
        assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"v2".as_slice()));
    }
}
