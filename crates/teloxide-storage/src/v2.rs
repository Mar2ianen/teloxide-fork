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
    collections::{HashMap, HashSet},
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
    time::{Duration, Instant},
};

use futures::future::BoxFuture;

use crate::version_admission_policy::admit_version;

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
pub(crate) fn deadline_unix_ms(now_ms: i64, ttl: Duration) -> Result<i64, StorageError> {
    // Storage only has millisecond resolution. Keep zero immediate, but
    // ensure a positive fractional millisecond advances the stored deadline.
    let ms = ttl.as_millis() + u128::from(!ttl.subsec_nanos().is_multiple_of(1_000_000));
    let out_of_range = || StorageError::Unsupported("lease ttl out of representable range");
    let ms = i64::try_from(ms).map_err(|_| out_of_range())?;
    now_ms.checked_add(ms).ok_or_else(out_of_range)
}

#[cfg(test)]
#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls",
    feature = "redis-storage",
    feature = "turso-storage"
))]
#[test]
fn persisted_lease_deadline_rounds_up_and_rejects_unrepresentable_values() {
    for (ttl, rounded) in [
        (Duration::ZERO, 0),
        (Duration::from_nanos(1), 1),
        (Duration::from_micros(999), 1),
        (Duration::from_millis(1), 1),
        (Duration::from_micros(1_001), 2),
    ] {
        assert_eq!(deadline_unix_ms(42, ttl).unwrap(), 42 + rounded);
    }
    assert!(matches!(deadline_unix_ms(0, Duration::MAX), Err(StorageError::Unsupported(_))));
    assert!(matches!(
        deadline_unix_ms(i64::MAX, Duration::from_nanos(1)),
        Err(StorageError::Unsupported(_))
    ));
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

#[path = "scope_validity.rs"]
mod scope_validity;
use scope_validity::scope_is_valid;

fn scoped_key_is_valid(key: &str) -> bool {
    (1..=512).contains(&key.len()) && key.chars().all(|c| !c.is_control())
}

/// Validated namespace for scoped keys (e.g. `"dialogue"`, `"stats:v1"`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Scope(String);

impl Scope {
    pub fn new(scope: &str) -> Result<Self, StorageError> {
        if scope_is_valid(scope) {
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
        if !scoped_key_is_valid(&key) {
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
    transaction: Option<Arc<AtomicBool>>,
}

/// Authority for versions issued from this transaction's possibly modified
/// keys. Tokens keep only the commit marker, never the dirty-key set.
#[derive(Default)]
pub(crate) struct TxVersions {
    committed: Arc<AtomicBool>,
    writes: Mutex<HashSet<ScopedKey>>,
}

impl TxVersions {
    pub(crate) fn mark_committed(&self) {
        self.committed.store(true, Ordering::Release);
    }

    /// Register before awaiting a statement that could apply a write. If the
    /// await is cancelled after submission, the key remains provisional.
    pub(crate) fn note_write(&self, key: &ScopedKey) -> bool {
        let mut writes = self.writes.lock().unwrap();
        if writes.contains(key) {
            false
        } else {
            writes.insert(key.clone())
        }
    }

    /// An authoritative no-op only clears a mark left by this statement.
    /// The caller holds its transaction's operation gate throughout.
    #[cfg(any(
        feature = "sqlite-storage-nativetls",
        feature = "sqlite-storage-rustls",
        feature = "postgres-storage-nativetls",
        feature = "postgres-storage-rustls",
        feature = "turso-storage"
    ))]
    pub(crate) fn clear_no_write(&self, key: &ScopedKey, newly_registered: bool) {
        if newly_registered {
            self.writes.lock().unwrap().remove(key);
        }
    }

    /// Call only after operation admission has closed and all already-admitted
    /// operations have finished. The state owns the first reference; only an
    /// already-issued version can retain another. No new issuer can appear.
    #[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
    pub(crate) fn has_live_provisional_version(&self) -> bool {
        Arc::strong_count(&self.committed) > 1
    }

    fn marker_for(&self, key: &ScopedKey) -> Option<Arc<AtomicBool>> {
        self.writes.lock().unwrap().contains(key).then(|| Arc::clone(&self.committed))
    }

    #[cfg(any(
        feature = "sqlite-storage-nativetls",
        feature = "sqlite-storage-rustls",
        feature = "postgres-storage-nativetls",
        feature = "postgres-storage-rustls",
        feature = "turso-storage"
    ))]
    pub(crate) fn issue(&self, instance: u64, key: ScopedKey, counter: u64) -> Version {
        Version::issue(instance, key, counter, Some(self))
    }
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
///
/// In the built-in transactional backends, versions of keys a transaction may
/// have modified can be used in that transaction immediately. Other handles
/// accept them only after a successful commit. Dropping or rolling back the
/// transaction does not make its provisional versions reusable. If commit was
/// cancelled or its outcome is uncertain, observe the key again. Observations
/// of keys not modified by the transaction (including read-only transactions)
/// retain their usual meaning, even after rollback.
#[derive(Clone)]
pub struct Version(Arc<dyn std::any::Any + Send + Sync>);

impl Version {
    /// Backend-implementor constructor. Tokens are a correctness contract,
    /// not a security boundary.
    pub fn new(instance: u64, key: ScopedKey, counter: u64) -> Self {
        Self::issue(instance, key, counter, None)
    }

    fn issue(
        instance: u64,
        key: ScopedKey,
        counter: u64,
        transaction: Option<&TxVersions>,
    ) -> Self {
        let transaction = transaction.and_then(|tx| tx.marker_for(&key));
        Self(Arc::new(VersionData { instance, key, counter, transaction }))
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
        self.counter_for_tx(instance, key, None)
    }

    pub(crate) fn counter_for_tx(
        &self,
        instance: u64,
        key: &ScopedKey,
        transaction: Option<&TxVersions>,
    ) -> Option<u64> {
        self.downcast_ref::<VersionData>()
            .filter(|d| {
                let instance_matches = d.instance == instance;
                let key_matches = instance_matches && &d.key == key;
                let issuer = d.transaction.as_ref();
                let owner_matches = key_matches
                    && issuer.is_some_and(|issuer| {
                        transaction.is_some_and(|tx| Arc::ptr_eq(issuer, &tx.committed))
                    });
                let commit_acknowledged = key_matches
                    && !owner_matches
                    && issuer.is_some_and(|issuer| issuer.load(Ordering::Acquire));
                admit_version(
                    instance_matches,
                    key_matches,
                    issuer.is_some(),
                    owner_matches,
                    commit_acknowledged,
                )
            })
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
    /// foreign-instance, foreign-key or uncommitted transaction). Carries the
    /// current state (`None` = key currently absent). Nothing was written.
    Changed {
        current: Option<(Vec<u8>, Version)>,
    },
}

/// Capability report for this storage handle. A `false` field means the
/// operation is unavailable on this handle; if exposed, it returns
/// [`StorageError::Unsupported`] rather than emulating the operation.
///
/// Built-in backends return the same report through their implemented storage
/// traits. `transactions` describes the ability to begin a transaction: an
/// already-open transaction does not support beginning another transaction.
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
}

struct InMemState {
    entries: HashMap<ScopedKey, InMemEntry>,
    leases: HashMap<ScopedKey, InMemLease>,
    /// Bumped on every successful mutation; transaction commit validates it.
    generation: u64,
}

struct InMemSnapshot {
    versions: TxVersions,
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
    transaction: Option<&TxVersions>,
) -> Observed {
    match entries.get(key) {
        Some(entry) if entry.value.is_some() => Observed::Present {
            value: entry.value.clone().unwrap(),
            version: Version::issue(instance_id, key.clone(), entry.version, transaction),
        },
        Some(entry) => Observed::Absent {
            version: Version::issue(instance_id, key.clone(), entry.version, transaction),
        },
        None => {
            Observed::Absent { version: Version::issue(instance_id, key.clone(), 0, transaction) }
        }
    }
}

fn mem_insert_if_absent(
    entries: &mut HashMap<ScopedKey, InMemEntry>,
    instance_id: u64,
    key: ScopedKey,
    value: Vec<u8>,
    transaction: Option<&TxVersions>,
) -> InsertOutcome {
    let entry =
        entries.entry(key.clone()).or_insert_with(|| InMemEntry { value: None, version: 0 });
    if let Some(existing) = &entry.value {
        return InsertOutcome::Existing {
            value: existing.clone(),
            version: Version::issue(instance_id, key, entry.version, transaction),
        };
    }
    if let Some(transaction) = transaction {
        transaction.note_write(&key);
    }
    entry.version += 1;
    entry.value = Some(value);
    InsertOutcome::Inserted
}

fn mem_expected_counter(
    expected: &Version,
    instance_id: u64,
    key: &ScopedKey,
    transaction: Option<&TxVersions>,
) -> Option<u64> {
    match transaction {
        Some(transaction) => expected.counter_for_tx(instance_id, key, Some(transaction)),
        None => expected.counter_for(instance_id, key),
    }
}

fn mem_replace_if_version(
    entries: &mut HashMap<ScopedKey, InMemEntry>,
    instance_id: u64,
    key: &ScopedKey,
    expected: &Version,
    value: Vec<u8>,
    transaction: Option<&TxVersions>,
) -> ConditionalOutcome {
    match entries.get_mut(key) {
        Some(entry)
            if entry.value.is_some()
                && mem_expected_counter(expected, instance_id, key, transaction)
                    == Some(entry.version) =>
        {
            if let Some(transaction) = transaction {
                transaction.note_write(key);
            }
            entry.version += 1;
            entry.value = Some(value);
            ConditionalOutcome::Applied
        }
        Some(entry) => ConditionalOutcome::Changed {
            current: entry.value.clone().map(|value| {
                (value, Version::issue(instance_id, key.clone(), entry.version, transaction))
            }),
        },
        None => ConditionalOutcome::Changed { current: None },
    }
}

fn mem_remove_if_version(
    entries: &mut HashMap<ScopedKey, InMemEntry>,
    instance_id: u64,
    key: &ScopedKey,
    expected: &Version,
    transaction: Option<&TxVersions>,
) -> ConditionalOutcome {
    match entries.get_mut(key) {
        Some(entry)
            if entry.value.is_some()
                && mem_expected_counter(expected, instance_id, key, transaction)
                    == Some(entry.version) =>
        {
            if let Some(transaction) = transaction {
                transaction.note_write(key);
            }
            entry.version += 1;
            entry.value = None;
            ConditionalOutcome::Applied
        }
        Some(entry) => ConditionalOutcome::Changed {
            current: entry.value.clone().map(|value| {
                (value, Version::issue(instance_id, key.clone(), entry.version, transaction))
            }),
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
    if leases.get(&key).is_some_and(|current| current.deadline > now) {
        return None;
    }
    let fencing = next_fencing.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let deadline = add_duration(now, ttl);
    leases.insert(key.clone(), InMemLease { fencing, deadline });
    Some(Lease { key, fencing, deadline })
}

fn mem_renew(leases: &mut HashMap<ScopedKey, InMemLease>, lease: &Lease, ttl: Duration) -> bool {
    let now = Instant::now();
    match leases.get_mut(lease.key()) {
        Some(current) if current.fencing == lease.fencing && current.deadline > now => {
            current.deadline = add_duration(now, ttl);
            true
        }
        _ => false,
    }
}

fn mem_release(leases: &mut HashMap<ScopedKey, InMemLease>, lease: &Lease) -> bool {
    if matches!(leases.get(lease.key()), Some(cur) if cur.fencing == lease.fencing) {
        leases.remove(lease.key());
        true
    } else {
        false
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
                next_fencing: Arc::new(std::sync::atomic::AtomicU64::new(0)),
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

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        Box::pin(async move {
            let state = inner.state.lock().unwrap();
            Ok(mem_observe(&state.entries, inner.instance_id, &key, None))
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
            let outcome =
                mem_insert_if_absent(&mut state.entries, inner.instance_id, key, value, None);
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
                None,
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
                mem_remove_if_version(&mut state.entries, inner.instance_id, &key, &expected, None);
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
        KvStorage::capabilities(self)
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let inner = Arc::clone(&self.inner);
        in_mem_lease_operation(move || {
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
/// private copy taken at `begin()`; `commit()` swaps it in only if no
/// intervening mutation happened (generation check), otherwise it fails
/// with [`StorageError::VersionConflict`] and nothing is applied.
///
/// Lazy operation futures do not keep the snapshot alive. Polling one after
/// the transaction has finished or been dropped returns
/// [`StorageError::Unsupported`].
pub struct InMemTx {
    inner: Arc<InMemInner>,
    snapshot: Arc<Mutex<Option<InMemSnapshot>>>,
    base_generation: u64,
}

impl TransactionalStorage for InMemKvStorage {
    type Error = StorageError;
    type Tx = InMemTx;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn begin(&self) -> BoxFuture<'static, Result<InMemTx, StorageError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let state = inner.state.lock().unwrap();
            Ok(InMemTx {
                inner: Arc::clone(&inner),
                snapshot: Arc::new(Mutex::new(Some(InMemSnapshot {
                    versions: TxVersions::default(),
                    entries: state.entries.clone(),
                    leases: state.leases.clone(),
                }))),
                base_generation: state.generation,
            })
        })
    }
}

impl Transaction for InMemTx {
    type Error = StorageError;

    fn commit(self) -> BoxFuture<'static, Result<(), StorageError>> {
        Box::pin(async move {
            let snapshot = self.snapshot.lock().unwrap().take().ok_or(TX_FINISHED)?;
            let mut state = self.inner.state.lock().unwrap();
            if state.generation != self.base_generation {
                return Err(StorageError::VersionConflict);
            }
            state.entries = snapshot.entries;
            state.leases = snapshot.leases;
            state.generation += 1;
            snapshot.versions.mark_committed();
            Ok(())
        })
    }

    fn rollback(self) -> BoxFuture<'static, Result<(), StorageError>> {
        Box::pin(async move {
            drop(self);
            Ok(())
        })
    }
}

impl Drop for InMemTx {
    fn drop(&mut self) {
        if let Ok(mut state) = self.snapshot.lock() {
            state.take();
        }
    }
}

const TX_FINISHED: StorageError = StorageError::Unsupported("transaction already finished");

fn with_live_snapshot<T>(
    snapshot: &Weak<Mutex<Option<InMemSnapshot>>>,
    operation: impl FnOnce(&mut InMemSnapshot) -> T,
) -> Result<T, StorageError> {
    let snapshot = snapshot.upgrade().ok_or(TX_FINISHED)?;
    let mut state = snapshot.lock().unwrap();
    Ok(operation(state.as_mut().ok_or(TX_FINISHED)?))
}

impl KvStorage for InMemTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: IN_MEM_LEASES, transactions: false }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let key = key.clone();
        Box::pin(async move {
            with_live_snapshot(&snapshot, |state| {
                state.entries.get(&key).and_then(|e| e.value.clone())
            })
        })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        Box::pin(async move {
            with_live_snapshot(&snapshot, |state| {
                state.versions.note_write(&key);
                mem_put(&mut state.entries, key, value);
            })
        })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let key = key.clone();
        Box::pin(async move {
            with_live_snapshot(&snapshot, |state| {
                if mem_remove_present(&mut state.entries, &key) {
                    state.versions.note_write(&key);
                }
            })
        })
    }
}

impl VersionedStorage for InMemTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let instance_id = self.inner.instance_id;
        let key = key.clone();
        Box::pin(async move {
            with_live_snapshot(&snapshot, |state| {
                mem_observe(&state.entries, instance_id, &key, Some(&state.versions))
            })
        })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let instance_id = self.inner.instance_id;
        Box::pin(async move {
            with_live_snapshot(&snapshot, |state| {
                mem_insert_if_absent(
                    &mut state.entries,
                    instance_id,
                    key,
                    value,
                    Some(&state.versions),
                )
            })
        })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let instance_id = self.inner.instance_id;
        let key = key.clone();
        Box::pin(async move {
            with_live_snapshot(&snapshot, |state| {
                mem_replace_if_version(
                    &mut state.entries,
                    instance_id,
                    &key,
                    &expected,
                    value,
                    Some(&state.versions),
                )
            })
        })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let instance_id = self.inner.instance_id;
        let key = key.clone();
        Box::pin(async move {
            with_live_snapshot(&snapshot, |state| {
                mem_remove_if_version(
                    &mut state.entries,
                    instance_id,
                    &key,
                    &expected,
                    Some(&state.versions),
                )
            })
        })
    }
}

impl LeaseStorage for InMemTx {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        KvStorage::capabilities(self)
    }

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let next_fencing = Arc::clone(&self.inner.next_fencing);
        in_mem_lease_operation(move || {
            with_live_snapshot(&snapshot, |state| {
                mem_acquire(&mut state.leases, &next_fencing, key, ttl)
            })
        })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let lease = lease.clone();
        in_mem_lease_operation(move || {
            with_live_snapshot(&snapshot, |state| mem_renew(&mut state.leases, &lease, ttl))
        })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let snapshot = Arc::downgrade(&self.snapshot);
        let lease = lease.clone();
        in_mem_lease_operation(move || {
            with_live_snapshot(&snapshot, |state| mem_release(&mut state.leases, &lease))
        })
    }
}

#[cfg(test)]
pub(crate) mod capability_contract {
    use super::{Capabilities, KvStorage, LeaseStorage, TransactionalStorage, VersionedStorage};

    pub(crate) fn assert_cas_and_lease_views<S: KvStorage + VersionedStorage + LeaseStorage>(
        storage: &S,
        expected: Capabilities,
    ) {
        assert_eq!(KvStorage::capabilities(storage), expected, "KvStorage");
        assert_eq!(VersionedStorage::capabilities(storage), expected, "VersionedStorage");
        assert_eq!(LeaseStorage::capabilities(storage), expected, "LeaseStorage");
    }

    pub(crate) fn assert_all_backend_views<
        S: KvStorage + VersionedStorage + LeaseStorage + TransactionalStorage,
    >(
        storage: &S,
        leases: bool,
    ) {
        let expected = Capabilities { versioned_cas: true, leases, transactions: true };
        assert_cas_and_lease_views(storage, expected);
        assert_eq!(TransactionalStorage::capabilities(storage), expected, "TransactionalStorage");
    }

    pub(crate) fn assert_transaction_views<S: KvStorage + VersionedStorage + LeaseStorage>(
        transaction: &S,
        leases: bool,
    ) {
        let expected = Capabilities { versioned_cas: true, leases, transactions: false };
        assert_cas_and_lease_views(transaction, expected);
    }
}

#[cfg(test)]
pub(crate) async fn transaction_version_contract<S>(storage: &S, scope: &Scope)
where
    S: KvStorage<Error = StorageError>
        + VersionedStorage<Error = StorageError>
        + TransactionalStorage<Error = StorageError>,
    S::Tx: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    async fn observe_version<S: VersionedStorage<Error = StorageError>>(
        storage: &S,
        key: &ScopedKey,
        expected: &[u8],
    ) -> Version {
        match storage.observe(key).await.unwrap() {
            Observed::Present { value, version } => {
                assert_eq!(value, expected);
                version
            }
            Observed::Absent { .. } => panic!("missing expected value"),
        }
    }

    // Every public route yielding a version must carry its issuer, including
    // old read-back values returned on an insert/conditional mismatch.
    for finish in ["rollback", "drop", "unpolled-commit"] {
        let key = ScopedKey::new(scope.clone(), finish).unwrap();
        let aborted = storage.begin().await.unwrap();
        aborted.put(key.clone(), b"draft".to_vec()).await.unwrap();
        let first = observe_version(&aborted, &key, b"draft").await;
        let InsertOutcome::Existing { value, version: from_insert } =
            aborted.insert_if_absent(key.clone(), b"ignored".to_vec()).await.unwrap()
        else {
            panic!("expected duplicate insert");
        };
        assert_eq!(value, b"draft");
        let bad = Version::new(u64::MAX, key.clone(), 0);
        let ConditionalOutcome::Changed { current: Some((value, from_replace)) } =
            aborted.replace_if_version(&key, bad.clone(), Vec::new()).await.unwrap()
        else {
            panic!("expected conditional replace mismatch");
        };
        assert_eq!(value, b"draft");
        let ConditionalOutcome::Changed { current: Some((value, from_remove)) } =
            aborted.remove_if_version(&key, bad).await.unwrap()
        else {
            panic!("expected conditional remove mismatch");
        };
        assert_eq!(value, b"draft");
        match finish {
            "rollback" => aborted.rollback().await.unwrap(),
            "unpolled-commit" => drop(aborted.commit()),
            "drop" => drop(aborted),
            _ => unreachable!(),
        }

        storage.put(key.clone(), b"winner".to_vec()).await.unwrap();
        let winning = observe_version(storage, &key, b"winner").await;
        // Exact ABA through counter reuse, not a mismatch by chance.
        assert_eq!(first.counter(), winning.counter());
        for token in [first, from_insert, from_replace, from_remove] {
            for outcome in [
                storage.replace_if_version(&key, token.clone(), b"bad".to_vec()).await.unwrap(),
                storage.remove_if_version(&key, token).await.unwrap(),
            ] {
                assert!(
                    matches!(outcome,
                        ConditionalOutcome::Changed { current: Some((ref value, _)) }
                        if value == b"winner"
                    ),
                    "{finish}: {outcome:?}"
                );
            }
        }
        observe_version(storage, &key, b"winner").await;
    }

    // Also cover an update of an already committed row, not just the first
    // insertion of a key. The genuine prior version must still drive CAS.
    let key = ScopedKey::new(scope.clone(), "abort-update").unwrap();
    storage.put(key.clone(), b"base".to_vec()).await.unwrap();
    let base = observe_version(storage, &key, b"base").await;
    let tx = storage.begin().await.unwrap();
    tx.put(key.clone(), b"draft".to_vec()).await.unwrap();
    let draft = observe_version(&tx, &key, b"draft").await;
    tx.rollback().await.unwrap();
    assert!(matches!(
        storage.replace_if_version(&key, base, b"winner".to_vec()).await.unwrap(),
        ConditionalOutcome::Applied
    ));
    let winner = observe_version(storage, &key, b"winner").await;
    assert_eq!(draft.counter(), winner.counter());
    assert!(matches!(
        storage.remove_if_version(&key, draft).await.unwrap(),
        ConditionalOutcome::Changed { current: Some((ref value, _)) }
        if value == b"winner"
    ));

    // A prior committed revision remains usable after a read-only or
    // unrelated transaction rolls back. Definitive no-ops do not dirty it.
    for mixed in [false, true] {
        let key =
            ScopedKey::new(scope.clone(), if mixed { "unmodified" } else { "read-only" }).unwrap();
        storage.put(key.clone(), b"prior".to_vec()).await.unwrap();
        let tx = storage.begin().await.unwrap();
        if mixed {
            let other = ScopedKey::new(scope.clone(), "unrelated-tx-write").unwrap();
            tx.put(other, b"draft".to_vec()).await.unwrap();
        }
        let InsertOutcome::Existing { value, version } =
            tx.insert_if_absent(key.clone(), b"ignored".to_vec()).await.unwrap()
        else {
            panic!("existing key");
        };
        assert_eq!(value, b"prior");
        tx.rollback().await.unwrap();
        assert!(matches!(
            storage.remove_if_version(&key, version).await.unwrap(),
            ConditionalOutcome::Applied
        ));
    }

    let key = ScopedKey::new(scope.clone(), "committed").unwrap();
    let tx = storage.begin().await.unwrap();
    tx.put(key.clone(), b"draft".to_vec()).await.unwrap();
    let provisional = observe_version(&tx, &key, b"draft").await;
    assert!(matches!(
        tx.replace_if_version(&key, provisional, b"committed".to_vec()).await.unwrap(),
        ConditionalOutcome::Applied
    ));
    let committed = observe_version(&tx, &key, b"committed").await;
    tx.commit().await.unwrap();
    let other = storage.begin().await.unwrap();
    assert!(matches!(
        other.replace_if_version(&key, committed, b"final".to_vec()).await.unwrap(),
        ConditionalOutcome::Applied
    ));
    let final_version = observe_version(&other, &key, b"final").await;
    other.commit().await.unwrap();
    assert!(matches!(
        storage.remove_if_version(&key, final_version).await.unwrap(),
        ConditionalOutcome::Applied
    ));
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn cas_rejects_aborted_transaction_versions() {
        let storage = InMemKvStorage::new();
        let scope = ScopedKey::new(Scope::new("tx-cas").unwrap(), "conflict").unwrap();
        transaction_version_contract(&*storage, scope.scope()).await;

        // A concurrent committed mutation gives the same counter but also
        // prevents this snapshot from committing.
        let tx = storage.begin().await.unwrap();
        tx.put(scope.clone(), b"draft".to_vec()).await.unwrap();
        let Observed::Present { version, .. } = tx.observe(&scope).await.unwrap() else {
            panic!("missing draft");
        };
        storage.put(scope.clone(), b"winner".to_vec()).await.unwrap();
        assert!(matches!(
            storage.remove_if_version(&scope, version.clone()).await.unwrap(),
            ConditionalOutcome::Changed { .. }
        ));
        assert!(matches!(tx.commit().await, Err(StorageError::VersionConflict)));
        assert!(matches!(
            storage.remove_if_version(&scope, version).await.unwrap(),
            ConditionalOutcome::Changed { .. }
        ));
        assert_eq!(storage.get(&scope).await.unwrap().as_deref(), Some(b"winner".as_slice()));
    }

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
    fn namespace_and_key_validators_match_the_character_contract() {
        let scope = Scope::new("reference").unwrap();
        let allows_scope = |value: &str| {
            (1..=128).contains(&value.len())
                && !value.starts_with(['_', '-', '.', ':'])
                && !value.ends_with(['_', '-', '.', ':'])
                && value.chars().all(|c| c.is_ascii_alphanumeric() || "_-.:".contains(c))
        };
        for c in (0..=0x10ffff).filter_map(char::from_u32) {
            let mut raw = [0; 4];
            let encoded: &str = c.encode_utf8(&mut raw);
            assert_eq!(Scope::new(encoded).is_ok(), allows_scope(encoded), "U+{:04X}", c as u32);
            assert_eq!(scoped_key_is_valid(encoded), !c.is_control(), "U+{:04X}", c as u32);
            if c.is_ascii() {
                for value in [format!("{c}a"), format!("a{c}z"), format!("a{c}")] {
                    assert_eq!(Scope::new(&value).is_ok(), allows_scope(&value), "{value:?}");
                }
            }
        }
        for value in ["é".repeat(256), "é".repeat(257), "🦀".repeat(128), "🦀".repeat(129)] {
            assert_eq!(ScopedKey::new(scope.clone(), &value).is_ok(), value.len() <= 512);
        }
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

    #[tokio::test]
    async fn inmem_capability_views_match() {
        let storage = InMemKvStorage::new();
        capability_contract::assert_all_backend_views(&*storage, IN_MEM_LEASES);
        let tx = storage.begin().await.unwrap();
        capability_contract::assert_transaction_views(&tx, IN_MEM_LEASES);
        tx.rollback().await.unwrap();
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
    async fn transaction_operations_release_the_snapshot_after_completion() {
        let storage = InMemKvStorage::new();
        let k = key("dialogue", "chat-1");
        storage.put(k.clone(), b"base".to_vec()).await.unwrap();

        for completion in 0..4 {
            let tx = storage.begin().await.unwrap();
            let snapshot = Arc::downgrade(&tx.snapshot);
            let read = tx.get(&k);
            let write = tx.put(k.clone(), b"late".to_vec());
            let observe = tx.observe(&k);
            let acquire = tx.acquire(k.clone(), Duration::from_secs(60));

            match completion {
                0 => drop(tx),
                1 => tx.rollback().await.unwrap(),
                2 => tx.commit().await.unwrap(),
                _ => drop(tx.commit()),
            }

            assert!(snapshot.upgrade().is_none());
            assert!(matches!(read.await, Err(StorageError::Unsupported(_))));
            assert!(matches!(write.await, Err(StorageError::Unsupported(_))));
            assert!(matches!(observe.await, Err(StorageError::Unsupported(_))));
            assert!(matches!(acquire.await, Err(StorageError::Unsupported(_))));
            assert_eq!(storage.get(&k).await.unwrap().as_deref(), Some(b"base".as_slice()));
        }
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
    async fn tx_commit_rejects_cross_key_read_dependencies() {
        let storage = InMemKvStorage::new();
        let k1 = key("dialogue", "left");
        let k2 = key("dialogue", "right");
        storage.put(k1.clone(), b"left-base".to_vec()).await.unwrap();

        let left = storage.begin().await.unwrap();
        let right = storage.begin().await.unwrap();
        assert!(matches!(left.observe(&k2).await.unwrap(), Observed::Absent { .. }));
        assert_eq!(right.get(&k1).await.unwrap().as_deref(), Some(b"left-base".as_slice()));
        left.put(k1.clone(), b"left-committed".to_vec()).await.unwrap();
        right.put(k2.clone(), b"right-stale".to_vec()).await.unwrap();

        left.commit().await.unwrap();
        // The writes were disjoint, but right's read of k1 is stale.
        assert!(matches!(right.commit().await, Err(StorageError::VersionConflict)));
        assert_eq!(storage.get(&k1).await.unwrap().as_deref(), Some(b"left-committed".as_slice()));
        assert!(storage.get(&k2).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn tx_commit_conflict_applies_none_of_its_writes() {
        async fn value_and_version(
            storage: &InMemKvStorage,
            key: &ScopedKey,
        ) -> (Option<Vec<u8>>, u64) {
            let (value, version) = match storage.observe(key).await.unwrap() {
                Observed::Present { value, version } => (Some(value), version),
                Observed::Absent { version } => (None, version),
            };
            (value, version.counter_for(storage.inner.instance_id, key).unwrap())
        }

        let storage = InMemKvStorage::new();
        let first = key("dialogue", "first");
        let second = key("dialogue", "second");
        let new = key("dialogue", "new");
        storage.put(first.clone(), b"first-base".to_vec()).await.unwrap();
        storage.put(second.clone(), b"second-base".to_vec()).await.unwrap();
        let first_before = value_and_version(&storage, &first).await;
        let new_before = value_and_version(&storage, &new).await;

        let tx = storage.begin().await.unwrap();
        tx.remove(&first).await.unwrap();
        tx.put(second.clone(), b"second-stale".to_vec()).await.unwrap();
        tx.put(new.clone(), b"new-stale".to_vec()).await.unwrap();
        storage.put(second.clone(), b"outside".to_vec()).await.unwrap();
        let second_outside = value_and_version(&storage, &second).await;

        assert!(matches!(tx.commit().await, Err(StorageError::VersionConflict)));
        assert_eq!(value_and_version(&storage, &first).await, first_before);
        assert_eq!(value_and_version(&storage, &second).await, second_outside);
        assert_eq!(value_and_version(&storage, &new).await, new_before);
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
