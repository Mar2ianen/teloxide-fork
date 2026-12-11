//! Storage V2 subject contracts: scoped keys, versioned CAS, leases.
//!
//! Additive layer over the legacy dialogue storage API (which is
//! unchanged). Backends implement only the guarantees they can prove and
//! report the rest through [`Capabilities`]; unsupported operations return
//! [`StorageError::Unsupported`] and are never emulated.
//!
//! Cancellation contract: dropping a future mid-operation can leave the
//! outcome unknown. Conditional operations are retry-safe with the same
//! version token (a retry converges to the winner's value instead of
//! overwriting it); blind retries after an ambiguous outcome are forbidden.
//!
//! Transactions are deliberately not defined yet: the trait shape will be
//! fixed by the Turso/SQLite implementations first, not designed blind.

use std::{
    collections::HashMap,
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};

use futures::future::BoxFuture;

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
            Err(StorageError::InvalidScope(scope.to_owned()))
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
        if key.is_empty() || key.len() > 512 {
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
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.scope, self.key)
    }
}

/// Opaque backend-defined version token for one observed key state.
///
/// Tokens distinguish delete→recreate of the same key even when the stored
/// bytes are identical (ABA protection), or the backend must not claim
/// versioned CAS support. Tokens are only comparable within the backend
/// instance that issued them and only for the same key.
#[derive(Clone)]
pub struct Version(Arc<dyn std::any::Any + Send + Sync>);

impl Version {
    pub(crate) fn new<T: Send + Sync + 'static>(version: T) -> Self {
        Self(Arc::new(version))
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
    /// A conditional operation lost a race or found a different version.
    VersionConflict,
    /// The lease expired or was fenced out by a newer acquisition.
    LeaseLost,
    Unsupported(&'static str),
    InvalidScope(String),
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
            Self::InvalidScope(scope) => write!(f, "invalid scope: {scope}"),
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
    /// The observed version changed underneath; carries the current state
    /// (`None` = key currently absent). Nothing was written.
    Changed {
        current: Option<(Vec<u8>, Version)>,
    },
}

/// Backend capability report. `false` means the operation returns
/// [`StorageError::Unsupported`] — never an emulation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub versioned_cas: bool,
    pub leases: bool,
    pub transactions: bool,
    pub prefix_scan: bool,
}

/// Raw byte access to scoped keys.
pub trait KvStorage: Send + Sync + 'static {
    type Error: std::error::Error + Send + Sync + 'static;

    fn capabilities(&self) -> Capabilities;

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, Self::Error>>;

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), Self::Error>>;

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), Self::Error>>;
}

/// Versioned compare-and-swap with ABA protection.
pub trait VersionedStorage: Send + Sync + 'static {
    type Error: std::error::Error + Send + Sync + 'static;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, Self::Error>>;

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, Self::Error>>;

    /// Replaces the value only if the current version still equals
    /// `expected`. On mismatch nothing is written.
    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, Self::Error>>;

    /// Removes the key only if the current version still equals `expected`.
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
    pub(crate) fn from_parts(key: ScopedKey, fencing: u64, deadline: Instant) -> Self {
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

    /// Acquires the lease iff it is free or expired. `None` = held by another
    /// live lease. Expiry is judged by the backend's clock at call time.
    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, Self::Error>>;

    /// Extends the lease iff it is still ours (same fencing token, not
    /// expired). `false` = lost; the caller must stop acting on the lease.
    fn renew(&self, lease: &Lease, ttl: Duration) -> BoxFuture<'static, Result<bool, Self::Error>>;

    /// Releases iff the fencing token is still ours. `false` = already lost.
    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, Self::Error>>;
}

struct InMemEntry {
    value: Option<Vec<u8>>,
    version: u64,
}

struct InMemLease {
    fencing: u64,
    deadline: Instant,
}

/// In-memory V2 storage (std only): full KV + versioned CAS + leases,
/// no transactions/scan (reported honestly via capabilities).
pub struct InMemKvStorage {
    entries: std::sync::Mutex<HashMap<ScopedKey, InMemEntry>>,
    leases: std::sync::Mutex<HashMap<ScopedKey, InMemLease>>,
    next_fencing: std::sync::Mutex<u64>,
}

impl InMemKvStorage {
    pub fn new() -> Self {
        Self {
            entries: std::sync::Mutex::new(HashMap::new()),
            leases: std::sync::Mutex::new(HashMap::new()),
            next_fencing: std::sync::Mutex::new(0),
        }
    }

    fn version_of(entry: &InMemEntry) -> Version {
        Version::new(entry.version)
    }

    /// Token equality for in-memory versions: both payloads must be `u64`.
    fn versions_match(a: &Version, b: u64) -> bool {
        a.downcast_ref::<u64>().is_some_and(|v| *v == b)
    }
}

impl Default for InMemKvStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl KvStorage for InMemKvStorage {
    type Error = StorageError;

    fn capabilities(&self) -> Capabilities {
        Capabilities { versioned_cas: true, leases: true, transactions: false, prefix_scan: false }
    }

    fn get(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Option<Vec<u8>>, StorageError>> {
        let entries = self.entries.lock().unwrap();
        let value = entries.get(key).and_then(|e| e.value.clone());
        Box::pin(async move { Ok(value) })
    }

    fn put(&self, key: ScopedKey, value: Vec<u8>) -> BoxFuture<'static, Result<(), StorageError>> {
        let mut entries = self.entries.lock().unwrap();
        let entry = entries.entry(key).or_insert_with(|| InMemEntry { value: None, version: 0 });
        entry.version += 1;
        entry.value = Some(value);
        Box::pin(async move { Ok(()) })
    }

    fn remove(&self, key: &ScopedKey) -> BoxFuture<'static, Result<(), StorageError>> {
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.get_mut(key) {
            entry.version += 1;
            entry.value = None;
        }
        Box::pin(async move { Ok(()) })
    }
}

impl VersionedStorage for InMemKvStorage {
    type Error = StorageError;

    fn observe(&self, key: &ScopedKey) -> BoxFuture<'static, Result<Observed, StorageError>> {
        let entries = self.entries.lock().unwrap();
        let observed = match entries.get(key) {
            Some(entry) if entry.value.is_some() => Observed::Present {
                value: entry.value.clone().unwrap(),
                version: Self::version_of(entry),
            },
            Some(entry) => Observed::Absent { version: Self::version_of(entry) },
            None => Observed::Absent { version: Version::new(0_u64) },
        };
        Box::pin(async move { Ok(observed) })
    }

    fn insert_if_absent(
        &self,
        key: ScopedKey,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<InsertOutcome, StorageError>> {
        let mut entries = self.entries.lock().unwrap();
        let entry =
            entries.entry(key.clone()).or_insert_with(|| InMemEntry { value: None, version: 0 });
        let outcome = if let Some(existing) = &entry.value {
            InsertOutcome::Existing { value: existing.clone(), version: Self::version_of(entry) }
        } else {
            entry.version += 1;
            entry.value = Some(value);
            InsertOutcome::Inserted
        };
        let _ = &key;
        Box::pin(async move { Ok(outcome) })
    }

    fn replace_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
        value: Vec<u8>,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let mut entries = self.entries.lock().unwrap();
        let outcome = match entries.get_mut(key) {
            Some(entry) if Self::versions_match(&expected, entry.version) => {
                entry.version += 1;
                entry.value = Some(value);
                ConditionalOutcome::Applied
            }
            Some(entry) => ConditionalOutcome::Changed {
                current: entry.value.clone().map(|value| (value, Self::version_of(entry))),
            },
            None => ConditionalOutcome::Changed { current: None },
        };
        Box::pin(async move { Ok(outcome) })
    }

    fn remove_if_version(
        &self,
        key: &ScopedKey,
        expected: Version,
    ) -> BoxFuture<'static, Result<ConditionalOutcome, StorageError>> {
        let mut entries = self.entries.lock().unwrap();
        let outcome = match entries.get_mut(key) {
            Some(entry) if Self::versions_match(&expected, entry.version) => {
                entry.version += 1;
                entry.value = None;
                ConditionalOutcome::Applied
            }
            Some(entry) => ConditionalOutcome::Changed {
                current: entry.value.clone().map(|value| (value, Self::version_of(entry))),
            },
            None => ConditionalOutcome::Changed { current: None },
        };
        Box::pin(async move { Ok(outcome) })
    }
}

impl LeaseStorage for InMemKvStorage {
    type Error = StorageError;

    fn acquire(
        &self,
        key: ScopedKey,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<Option<Lease>, StorageError>> {
        let mut leases = self.leases.lock().unwrap();
        let now = Instant::now();
        let held = leases.get(&key).is_some_and(|current| current.deadline > now);
        let result = if held {
            None
        } else {
            let mut next = self.next_fencing.lock().unwrap();
            *next += 1;
            let fencing = *next;
            let deadline = now + ttl;
            leases.insert(key.clone(), InMemLease { fencing, deadline });
            Some(Lease { key, fencing, deadline })
        };
        Box::pin(async move { Ok(result) })
    }

    fn renew(
        &self,
        lease: &Lease,
        ttl: Duration,
    ) -> BoxFuture<'static, Result<bool, StorageError>> {
        let mut leases = self.leases.lock().unwrap();
        let now = Instant::now();
        let renewed = matches!(leases.get_mut(&lease.key), Some(current)
            if current.fencing == lease.fencing && current.deadline > now);
        if renewed {
            leases.get_mut(&lease.key).unwrap().deadline = now + ttl;
        }
        Box::pin(async move { Ok(renewed) })
    }

    fn release(&self, lease: &Lease) -> BoxFuture<'static, Result<bool, StorageError>> {
        let mut leases = self.leases.lock().unwrap();
        let released = matches!(leases.get(&lease.key), Some(current)
            if current.fencing == lease.fencing);
        if released {
            leases.remove(&lease.key);
        }
        Box::pin(async move { Ok(released) })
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
        let first = storage.acquire(k.clone(), Duration::from_millis(30)).await.unwrap().unwrap();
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

    #[test]
    fn inmem_capabilities_are_honest() {
        let caps = InMemKvStorage::new().capabilities();
        assert!(caps.versioned_cas && caps.leases);
        assert!(!caps.transactions && !caps.prefix_scan);
    }
}
