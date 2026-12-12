//! Stateful reputation and detector-window persistence over
//! [`teloxide_storage`] V2 contracts (opt-in `storage` feature).
//!
//! The pure scoring/EWMA/window primitives in `flood` remain the default
//! surface; this layer only persists them. Semantics are deliberately
//! fail-closed:
//! - delivery is **at-least-once**: there is no event-id deduplication in
//!   this layer, so replaying one delivery double-counts. Dedupe upstream
//!   by update/message id before calling, and never blindly retry after an
//!   ambiguous backend error (the write may have applied);
//! - all timestamps are whole seconds expanded to microseconds; event
//!   times per subject must be nondecreasing — backwards timestamps error
//!   and change nothing, and sub-second ordering is collapsed to the
//!   one-second grid;
//! - the consumer encodes instance+chat isolation into `Scope` and
//!   subject uniqueness into `subject`; this layer cannot enforce it.
//!   Subjects/detectors must fit the V2 key budget (<= 512 bytes, no
//!   control characters); violations surface as `InvalidKey` per call;
//! - stored state with an unknown `state_version`, a configuration
//!   mismatch (tau/minimum weight/window/capacity), or a record that
//!   fails structural validation is an error, never silently reset;
//! - EWMA/window ordering violations surface as typed errors and leave
//!   stored state untouched;
//! - window capacity overflow surfaces as `Ok(None)` counts (the stored
//!   window becomes explicitly incomplete per `ExactWindow` semantics),
//!   never as a fabricated low count.
//!
//! No sanctions, thresholds-as-policy, or community rules live here:
//! consumers decide what scores mean.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use teloxide_storage::v2::{
    ConditionalOutcome, InsertOutcome, KvStorage, Observed, Scope, ScopedKey, StorageError,
    VersionedStorage,
};

use crate::flood::{DecayedMean, EwmaError, ExactWindow, WindowError};

/// Schema version of stored reputation/window records.
pub const STATE_VERSION: u32 = 1;

/// Errors from the reputation storage layer.
#[derive(Debug)]
pub enum ReputationError {
    Storage(StorageError),
    Ewma(EwmaError),
    Window(WindowError),
    InvalidStateVersion(u32),
    /// Stored tau/minimum-weight/window/capacity disagrees with config.
    IncompatibleState,
    /// Stored bytes do not decode, or decode into a state violating the
    /// primitive invariants (permanently poisoned record; retrying the
    /// same read/write will fail the same way until cleared/repaired).
    CorruptRecord,
    InvalidTimestamp,
    InvalidConfig(&'static str),
}

impl fmt::Display for ReputationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(err) => write!(f, "storage error: {err}"),
            Self::Ewma(err) => write!(f, "ewma error: {err}"),
            Self::Window(err) => write!(f, "window error: {err}"),
            Self::InvalidStateVersion(v) => write!(f, "unsupported stored state version: {v}"),
            Self::IncompatibleState => {
                f.write_str("stored state configuration does not match the configured one")
            }
            Self::CorruptRecord => f.write_str("stored record is corrupt"),
            Self::InvalidTimestamp => f.write_str("timestamp out of representable range"),
            Self::InvalidConfig(what) => write!(f, "invalid reputation config: {what}"),
        }
    }
}

impl std::error::Error for ReputationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Storage(err) => Some(err),
            Self::Ewma(err) => Some(err),
            Self::Window(err) => Some(err),
            _ => None,
        }
    }
}

impl From<StorageError> for ReputationError {
    fn from(err: StorageError) -> Self {
        Self::Storage(err)
    }
}

impl From<EwmaError> for ReputationError {
    fn from(err: EwmaError) -> Self {
        Self::Ewma(err)
    }
}

impl From<WindowError> for ReputationError {
    fn from(err: WindowError) -> Self {
        Self::Window(err)
    }
}

/// Consumer-supplied detector configuration (all durations in microseconds
/// to match the `flood` primitives' event-time timeline).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReputationConfig {
    /// EWMA time constant for reputation means (`DecayedMean` tau).
    pub tau_micros: u64,
    /// Minimum decayed effective weight before a mean is exposed.
    pub minimum_effective_weight: f64,
    /// Exact sliding-window length for detector windows.
    pub window_micros: u64,
    /// Maximum retained events per detector window.
    pub window_capacity: usize,
}

#[derive(Serialize, Deserialize)]
struct StoredReputation {
    state_version: u32,
    mean: DecayedMean,
}

#[derive(Serialize, Deserialize)]
struct StoredWindow {
    state_version: u32,
    window_micros: u64,
    capacity: usize,
    window: ExactWindow,
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, StorageError> {
    serde_json::to_vec(value).map_err(|err| StorageError::Backend(Box::new(err)))
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, ReputationError> {
    serde_json::from_slice(bytes).map_err(|_| ReputationError::CorruptRecord)
}

fn to_micros(unix_seconds: i64) -> Result<u64, ReputationError> {
    let micros = unix_seconds
        .checked_mul(1_000_000)
        .and_then(|v| u64::try_from(v).ok())
        .ok_or(ReputationError::InvalidTimestamp)?;
    Ok(micros)
}

/// Persistent reputation + detector windows over a V2 backend.
pub struct ReputationStore<S> {
    storage: Arc<S>,
    scope: Scope,
    config: ReputationConfig,
}

impl<S> ReputationStore<S>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    /// Creates a store over `storage`. Fails closed when the backend does
    /// not report versioned-CAS capability.
    ///
    /// `scope` is the consumer's isolation namespace (encode instance and
    /// chat into it): subjects are only unique within one scope.
    pub fn new(
        storage: Arc<S>,
        scope: Scope,
        config: ReputationConfig,
    ) -> Result<Self, ReputationError> {
        if config.tau_micros == 0 {
            return Err(ReputationError::InvalidConfig(
                "tau_micros must be positive",
            ));
        }
        if !config.minimum_effective_weight.is_finite() || config.minimum_effective_weight <= 0.0 {
            return Err(ReputationError::InvalidConfig(
                "minimum_effective_weight must be finite and positive",
            ));
        }
        if config.window_micros == 0 {
            return Err(ReputationError::InvalidConfig(
                "window_micros must be positive",
            ));
        }
        if config.window_capacity == 0 {
            return Err(ReputationError::InvalidConfig(
                "window_capacity must be positive",
            ));
        }
        if !VersionedStorage::capabilities(&*storage).versioned_cas {
            return Err(ReputationError::Storage(StorageError::Unsupported(
                "backend does not support versioned CAS",
            )));
        }
        Ok(Self {
            storage,
            scope,
            config,
        })
    }

    fn key(&self, suffix: String) -> Result<ScopedKey, StorageError> {
        ScopedKey::new(self.scope.clone(), suffix)
    }

    fn reputation_key(&self, subject: &str) -> Result<ScopedKey, StorageError> {
        if subject.is_empty() {
            return Err(StorageError::InvalidKey);
        }
        self.key(format!("rep:{subject}"))
    }

    fn window_key(&self, detector: &str, subject: &str) -> Result<ScopedKey, StorageError> {
        if detector.is_empty() || subject.is_empty() {
            return Err(StorageError::InvalidKey);
        }
        // Length-prefixed detector segment keeps composite keys injective.
        self.key(format!("win:{}:{}:{}", detector.len(), detector, subject))
    }

    fn fresh_mean(&self) -> Result<DecayedMean, ReputationError> {
        Ok(DecayedMean::new(
            self.config.tau_micros,
            self.config.minimum_effective_weight,
        )?)
    }

    fn fresh_window(&self) -> Result<ExactWindow, ReputationError> {
        Ok(ExactWindow::new(
            self.config.window_micros,
            self.config.window_capacity,
        )?)
    }

    fn check_reputation(
        stored: &StoredReputation,
        config: &ReputationConfig,
    ) -> Result<(), ReputationError> {
        if stored.state_version != STATE_VERSION {
            return Err(ReputationError::InvalidStateVersion(stored.state_version));
        }
        stored
            .mean
            .validate_state()
            .map_err(|_| ReputationError::CorruptRecord)?;
        if stored.mean.tau_micros() != config.tau_micros {
            return Err(ReputationError::IncompatibleState);
        }
        if stored.mean.minimum_effective_weight().to_bits()
            != config.minimum_effective_weight.to_bits()
        {
            return Err(ReputationError::IncompatibleState);
        }
        Ok(())
    }

    fn check_window(
        stored: &StoredWindow,
        config: &ReputationConfig,
    ) -> Result<(), ReputationError> {
        if stored.state_version != STATE_VERSION {
            return Err(ReputationError::InvalidStateVersion(stored.state_version));
        }
        if stored.window_micros != config.window_micros
            || stored.capacity != config.window_capacity
            || stored.window.window_micros() != config.window_micros
            || stored.window.capacity() != config.window_capacity
        {
            return Err(ReputationError::IncompatibleState);
        }
        stored
            .window
            .validate_state()
            .map_err(|_| ReputationError::CorruptRecord)?;
        Ok(())
    }

    /// Applies one reputation observation and returns the current decayed
    /// mean at that instant (`None` while below the configured warmup
    /// weight). Out-of-order or invalid samples error and change nothing.
    pub async fn observe_reputation(
        &self,
        subject: &str,
        value: f64,
        weight: f64,
        at_unix_seconds: i64,
    ) -> Result<Option<f64>, ReputationError> {
        let at = to_micros(at_unix_seconds)?;
        let key = self.reputation_key(subject)?;
        for _ in 0..64 {
            match self.storage.observe(&key).await? {
                Observed::Present {
                    value: bytes,
                    version,
                } => {
                    let mut stored: StoredReputation = decode(&bytes)?;
                    Self::check_reputation(&stored, &self.config)?;
                    stored.mean.observe(at, value, weight)?;
                    let mean_at = stored.mean.mean_at(at)?;
                    let next = StoredReputation {
                        state_version: STATE_VERSION,
                        mean: stored.mean,
                    };
                    match self
                        .storage
                        .replace_if_version(&key, version, encode(&next)?)
                        .await?
                    {
                        ConditionalOutcome::Applied => return Ok(mean_at),
                        ConditionalOutcome::Changed { .. } => continue,
                    }
                }
                Observed::Absent { .. } => {
                    let mut mean = self.fresh_mean()?;
                    mean.observe(at, value, weight)?;
                    let mean_at = mean.mean_at(at)?;
                    let next = StoredReputation {
                        state_version: STATE_VERSION,
                        mean,
                    };
                    match self
                        .storage
                        .insert_if_absent(key.clone(), encode(&next)?)
                        .await?
                    {
                        InsertOutcome::Inserted => return Ok(mean_at),
                        InsertOutcome::Existing { .. } => continue,
                    }
                }
            }
        }
        Err(ReputationError::Storage(StorageError::VersionConflict))
    }

    /// Current decayed reputation mean for `subject` at `at_unix_seconds`,
    /// or `None` when unobserved or below the warmup weight.
    pub async fn reputation(
        &self,
        subject: &str,
        at_unix_seconds: i64,
    ) -> Result<Option<f64>, ReputationError> {
        let at = to_micros(at_unix_seconds)?;
        let key = self.reputation_key(subject)?;
        match self.storage.get(&key).await? {
            Some(bytes) => {
                let stored: StoredReputation = decode(&bytes)?;
                Self::check_reputation(&stored, &self.config)?;
                Ok(stored.mean.mean_at(at)?)
            }
            None => Ok(None),
        }
    }

    /// Removes the stored reputation for `subject` (idempotent). Race:
    /// an in-flight observe may re-insert after the clear returns (see
    /// `clear_window`); clear between deliveries.
    pub async fn clear_reputation(&self, subject: &str) -> Result<(), ReputationError> {
        let key = self.reputation_key(subject)?;
        self.storage.remove(&key).await?;
        Ok(())
    }

    /// Removes the stored detector window for `subject` (idempotent).
    /// This is the recovery path for a corrupt or incompatible window
    /// record. Note the race shared with `clear_reputation`: an
    /// in-flight write that already observed the old record fails its CAS,
    /// re-observes absence, and may re-insert after the clear returned —
    /// clear between deliveries, not concurrently with them.
    pub async fn clear_window(&self, detector: &str, subject: &str) -> Result<(), ReputationError> {
        let key = self.window_key(detector, subject)?;
        self.storage.remove(&key).await?;
        Ok(())
    }

    /// Records one detector-window event and returns the exact count at
    /// that instant (`None` while the window is incomplete due to capacity
    /// overflow, per `ExactWindow` semantics). Per-subject event times
    /// must be nondecreasing on the one-second grid; backwards timestamps
    /// error and change nothing.
    pub async fn record_window_event(
        &self,
        detector: &str,
        subject: &str,
        weight: u32,
        at_unix_seconds: i64,
    ) -> Result<Option<u64>, ReputationError> {
        let at = to_micros(at_unix_seconds)?;
        let key = self.window_key(detector, subject)?;
        for _ in 0..64 {
            match self.storage.observe(&key).await? {
                Observed::Present {
                    value: bytes,
                    version,
                } => {
                    let mut stored: StoredWindow = decode(&bytes)?;
                    Self::check_window(&stored, &self.config)?;
                    // CapacityExceeded still mutates (prune + taint) and must
                    // be persisted; the caller sees Ok(None) (incomplete).
                    let count = match stored.window.observe(at, weight) {
                        Ok(count) => count,
                        Err(WindowError::CapacityExceeded) => None,
                        Err(err) => return Err(err.into()),
                    };
                    let next = StoredWindow {
                        state_version: STATE_VERSION,
                        window_micros: self.config.window_micros,
                        capacity: self.config.window_capacity,
                        window: stored.window,
                    };
                    match self
                        .storage
                        .replace_if_version(&key, version, encode(&next)?)
                        .await?
                    {
                        ConditionalOutcome::Applied => return Ok(count),
                        ConditionalOutcome::Changed { .. } => continue,
                    }
                }
                Observed::Absent { .. } => {
                    let mut window = self.fresh_window()?;
                    let count = match window.observe(at, weight) {
                        Ok(count) => count,
                        Err(WindowError::CapacityExceeded) => None,
                        Err(err) => return Err(err.into()),
                    };
                    let next = StoredWindow {
                        state_version: STATE_VERSION,
                        window_micros: self.config.window_micros,
                        capacity: self.config.window_capacity,
                        window,
                    };
                    match self
                        .storage
                        .insert_if_absent(key.clone(), encode(&next)?)
                        .await?
                    {
                        InsertOutcome::Inserted => return Ok(count),
                        InsertOutcome::Existing { .. } => continue,
                    }
                }
            }
        }
        Err(ReputationError::Storage(StorageError::VersionConflict))
    }

    /// Exact detector-window count for `subject` at `at_unix_seconds`
    /// (`None` when absent or incomplete). Backwards reads error.
    pub async fn window_count(
        &self,
        detector: &str,
        subject: &str,
        at_unix_seconds: i64,
    ) -> Result<Option<u64>, ReputationError> {
        let at = to_micros(at_unix_seconds)?;
        let key = self.window_key(detector, subject)?;
        match self.storage.get(&key).await? {
            Some(bytes) => {
                let stored: StoredWindow = decode(&bytes)?;
                Self::check_window(&stored, &self.config)?;
                Ok(stored.window.count_at(at)?)
            }
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use teloxide_storage::v2::{InMemKvStorage, Scope};

    fn config() -> ReputationConfig {
        ReputationConfig {
            tau_micros: 3_600_000_000,
            minimum_effective_weight: 0.5,
            window_micros: 60_000_000,
            window_capacity: 4,
        }
    }

    fn store() -> ReputationStore<InMemKvStorage> {
        ReputationStore::new(
            InMemKvStorage::new(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn reputation_observes_decays_and_recovers_across_handles() {
        let backend = InMemKvStorage::new();
        let scope = Scope::new("antispam-test").unwrap();
        let store1 = ReputationStore::new(backend.clone(), scope.clone(), config()).unwrap();
        // Warmup: weight 0.4 below minimum effective weight 0.5.
        assert_eq!(
            store1
                .observe_reputation("u1", 0.8, 0.4, 1_700_000_000)
                .await
                .unwrap(),
            None
        );
        // Second sample crosses warmup; mean is weighted average.
        let mean = store1
            .observe_reputation("u1", 0.4, 0.4, 1_700_000_000)
            .await
            .unwrap()
            .unwrap();
        assert!((mean - 0.6).abs() < 1e-9, "mean={mean}");

        // Recovery: a fresh store handle over the same backend reads state.
        let store2 = ReputationStore::new(backend, scope, config()).unwrap();
        let recovered = store2
            .reputation("u1", 1_700_000_000)
            .await
            .unwrap()
            .unwrap();
        assert!((recovered - 0.6).abs() < 1e-9, "recovered={recovered}");
    }

    #[tokio::test]
    async fn reputation_out_of_order_errors_and_preserves_state() {
        let store = store();
        store
            .observe_reputation("u1", 0.5, 1.0, 2_000)
            .await
            .unwrap();
        let err = store
            .observe_reputation("u1", 0.9, 1.0, 1_000)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            ReputationError::Ewma(EwmaError::OutOfOrder { .. })
        ));
        let mean = store.reputation("u1", 2_000).await.unwrap().unwrap();
        assert!((mean - 0.5).abs() < 1e-9);
    }

    #[tokio::test]
    async fn reputation_unknown_state_version_fails_closed() {
        let backend = InMemKvStorage::new();
        let store = ReputationStore::new(
            backend.clone(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap();
        // Seed a foreign-version record directly through the backend.
        let key = ScopedKey::new(Scope::new("antispam-test").unwrap(), "rep:u9").unwrap();
        let bogus = StoredReputation {
            state_version: 999,
            mean: DecayedMean::new(1, 0.5).unwrap(),
        };
        backend.put(key, encode(&bogus).unwrap()).await.unwrap();
        let err = store.reputation("u9", 1_700_000_000).await.unwrap_err();
        assert!(matches!(err, ReputationError::InvalidStateVersion(999)));
    }

    #[tokio::test]
    async fn reputation_tau_mismatch_fails_closed() {
        let backend = InMemKvStorage::new();
        let store = ReputationStore::new(
            backend.clone(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap();
        let key = ScopedKey::new(Scope::new("antispam-test").unwrap(), "rep:u9").unwrap();
        let bogus = StoredReputation {
            state_version: STATE_VERSION,
            mean: DecayedMean::new(123, 0.5).unwrap(),
        };
        backend.put(key, encode(&bogus).unwrap()).await.unwrap();
        let err = store.reputation("u9", 1_700_000_000).await.unwrap_err();
        assert!(matches!(err, ReputationError::IncompatibleState));
    }

    #[tokio::test]
    async fn window_counts_prune_and_report_incomplete_on_overflow() {
        let store = store();
        // Capacity 4 within 60s window: 4 events fit.
        for i in 0..4 {
            let count = store
                .record_window_event("flood", "u1", 1, 1_700_000_000 + i)
                .await
                .unwrap();
            assert_eq!(count, Some(i as u64 + 1));
        }
        // Fifth event within capacity overflow -> incomplete (None), never a low count.
        assert_eq!(
            store
                .record_window_event("flood", "u1", 1, 1_700_000_004)
                .await
                .unwrap(),
            None
        );
        // After the window slides past all retained events, count is exact again.
        assert_eq!(
            store
                .window_count("flood", "u1", 1_700_000_004 + 61)
                .await
                .unwrap(),
            Some(0)
        );
    }

    #[tokio::test]
    async fn minimum_weight_mismatch_fails_closed_on_read_and_write() {
        let backend = InMemKvStorage::new();
        let store = ReputationStore::new(
            backend.clone(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap();
        let key = ScopedKey::new(Scope::new("antispam-test").unwrap(), "rep:u9").unwrap();
        // Same tau/version as config, different warmup weight (2.0 vs 0.5).
        let bogus = StoredReputation {
            state_version: STATE_VERSION,
            mean: DecayedMean::new(config().tau_micros, 2.0).unwrap(),
        };
        backend
            .put(key.clone(), encode(&bogus).unwrap())
            .await
            .unwrap();
        let err = store.reputation("u9", 1_700_000_000).await.unwrap_err();
        assert!(matches!(err, ReputationError::IncompatibleState), "{err:?}");
        let err = store
            .observe_reputation("u9", 0.9, 1.0, 1_700_000_000)
            .await
            .unwrap_err();
        assert!(matches!(err, ReputationError::IncompatibleState), "{err:?}");
        // Failed checks leave bytes untouched.
        let raw = backend.get(&key).await.unwrap().unwrap();
        assert_eq!(raw, encode(&bogus).unwrap());
    }

    #[tokio::test]
    async fn garbage_record_is_corrupt_not_backend_error() {
        let backend = InMemKvStorage::new();
        let store = ReputationStore::new(
            backend.clone(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap();
        let key = ScopedKey::new(Scope::new("antispam-test").unwrap(), "rep:u9").unwrap();
        backend.put(key, b"not json".to_vec()).await.unwrap();
        let err = store.reputation("u9", 1_700_000_000).await.unwrap_err();
        assert!(matches!(err, ReputationError::CorruptRecord), "{err:?}");
    }

    #[tokio::test]
    async fn window_internal_dims_mismatch_fails_closed() {
        let backend = InMemKvStorage::new();
        let store = ReputationStore::new(
            backend.clone(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap();
        let key = store.window_key("flood", "u1").unwrap();
        // External dims match config; internal window does not.
        let bogus = StoredWindow {
            state_version: STATE_VERSION,
            window_micros: config().window_micros,
            capacity: config().window_capacity,
            window: ExactWindow::new(123, config().window_capacity).unwrap(),
        };
        backend.put(key, encode(&bogus).unwrap()).await.unwrap();
        let err = store
            .window_count("flood", "u1", 1_700_000_000)
            .await
            .unwrap_err();
        assert!(matches!(err, ReputationError::IncompatibleState), "{err:?}");
    }

    async fn tamper_window_record(
        backend: &InMemKvStorage,
        store: &ReputationStore<InMemKvStorage>,
        mutate: impl Fn(&mut serde_json::Value),
    ) {
        let key = store.window_key("flood", "u1").unwrap();
        let raw = backend.get(&key).await.unwrap().unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        mutate(&mut value);
        backend
            .put(key, serde_json::to_vec(&value).unwrap())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn retained_weight_tamper_is_corrupt_instead_of_panic() {
        let backend = InMemKvStorage::new();
        let store = ReputationStore::new(
            backend.clone(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap();
        store
            .record_window_event("flood", "u1", 5, 1_700_000_000)
            .await
            .unwrap();
        tamper_window_record(&backend, &store, |value| {
            value["window"]["retained_weight"] = serde_json::json!(0);
        })
        .await;
        // count_at past the window would previously underflow retained−expired.
        let err = store
            .window_count("flood", "u1", 1_700_000_000 + 61)
            .await
            .unwrap_err();
        assert!(matches!(err, ReputationError::CorruptRecord), "{err:?}");
    }

    #[tokio::test]
    async fn over_capacity_retained_events_are_corrupt() {
        let backend = InMemKvStorage::new();
        let store = ReputationStore::new(
            backend.clone(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap();
        store
            .record_window_event("flood", "u1", 1, 1_700_000_000)
            .await
            .unwrap();
        tamper_window_record(&backend, &store, |value| {
            // Capacity is 4: five retained events of weight 1, retained agrees.
            let events = value["window"]["events"].as_array_mut().unwrap();
            for _ in 0..4 {
                events.push(serde_json::json!([1_700_000_000_000_000u64, 1]));
            }
            value["window"]["retained_weight"] = serde_json::json!(5);
        })
        .await;
        let err = store
            .window_count("flood", "u1", 1_700_000_000)
            .await
            .unwrap_err();
        assert!(matches!(err, ReputationError::CorruptRecord), "{err:?}");
    }

    #[tokio::test]
    async fn clear_window_recovers_from_corrupt_record() {
        let backend = InMemKvStorage::new();
        let store = ReputationStore::new(
            backend.clone(),
            Scope::new("antispam-test").unwrap(),
            config(),
        )
        .unwrap();
        store
            .record_window_event("flood", "u1", 1, 1_700_000_000)
            .await
            .unwrap();
        let key = store.window_key("flood", "u1").unwrap();
        backend.put(key, b"garbage".to_vec()).await.unwrap();
        assert!(
            store
                .window_count("flood", "u1", 1_700_000_000)
                .await
                .is_err()
        );
        store.clear_window("flood", "u1").await.unwrap();
        store.clear_window("flood", "u1").await.unwrap(); // idempotent
        assert_eq!(
            store
                .window_count("flood", "u1", 1_700_000_000)
                .await
                .unwrap(),
            None
        );
        let count = store
            .record_window_event("flood", "u1", 1, 1_700_000_000)
            .await
            .unwrap();
        assert_eq!(count, Some(1));
    }

    #[tokio::test]
    async fn empty_subject_and_detector_are_rejected() {
        let store = store();
        let err = store.reputation("", 1_700_000_000).await.unwrap_err();
        assert!(
            matches!(err, ReputationError::Storage(StorageError::InvalidKey)),
            "{err:?}"
        );
        let err = store
            .record_window_event("", "u1", 1, 1_700_000_000)
            .await
            .unwrap_err();
        assert!(
            matches!(err, ReputationError::Storage(StorageError::InvalidKey)),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn concurrent_writers_same_subject_all_apply() {
        let store = std::sync::Arc::new(store());
        let mut handles = Vec::new();
        for i in 0..16 {
            let store = store.clone();
            handles.push(tokio::spawn(async move {
                // Distinct values at equal weight: any lost update moves
                // the mean off the exact average 7.5.
                store
                    .observe_reputation("u1", i as f64, 1.0, 1_700_000_000)
                    .await
            }));
        }
        for handle in handles {
            handle.await.unwrap().unwrap();
        }
        let mean = store
            .reputation("u1", 1_700_000_000)
            .await
            .unwrap()
            .unwrap();
        assert!((mean - 7.5).abs() < 1e-9, "mean={mean} (lost update?)");
    }

    #[tokio::test]
    async fn scopes_are_isolated() {
        let backend = InMemKvStorage::new();
        let a = ReputationStore::new(backend.clone(), Scope::new("scope-a").unwrap(), config())
            .unwrap();
        let b = ReputationStore::new(backend, Scope::new("scope-b").unwrap(), config()).unwrap();
        a.observe_reputation("u1", 0.9, 1.0, 1_700_000_000)
            .await
            .unwrap();
        assert_eq!(b.reputation("u1", 1_700_000_000).await.unwrap(), None);
    }
}
