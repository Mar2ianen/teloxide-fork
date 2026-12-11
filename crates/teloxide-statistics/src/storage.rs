//! Stateful statistics storage over [`teloxide_storage`] V2 contracts.
//!
//! Opt-in (`storage` feature): the pure computation API is unchanged and
//! remains the default. This layer persists facts and projections in a
//! backend-neutral way (any `teloxide-storage` backend: InMem, SQLite,
//! PostgreSQL, Redis, Turso) under one consumer-chosen [`Scope`].
//!
//! Ownership boundaries:
//! - Day boundaries, eligibility (bots/service/channel populations),
//!   cutoff and completeness policy are **consumer-supplied data**, never
//!   inferred here. [`DayBoundary`] only converts timestamps to indices.
//! - UI, sanctions and community policy stay in the consuming application.
//! - No SQL schema is imposed: records are opaque JSON values in scoped KV.
//!
//! Storage layout (keys inside the consumer scope):
//! - `msg:{source_id}` — deduplication record per message event.
//! - `author:{author_id}` — eligible activity projection (sorted day set +
//!   message count + set of applied source ids), updated by CAS.
//! - `authors-index` — all author ids with eligible activity (CAS-maintained;
//!   the V2 layer has no prefix scan yet, so enumeration goes through the
//!   index).
//! - `rx-ev:{source_id}` — reaction-addition dedup record.
//! - `rx-day:{day}` — per-day emoji→count addition aggregates plus the set
//!   of applied reaction source ids (CAS).
//! - `rx-snap:{message_len}:{message_source_id}:{emoji}` — latest reaction
//!   snapshot per (message, emoji); older observations are stale no-ops.
//! - `meta` — schema version + day-boundary fingerprint; a scope reopened
//!   with a different boundary (or an unknown schema version) fails closed.
//!
//! Delivery is at-least-once. Effects converge exactly-once because the
//! projection records carry the set of applied source ids, updated in the
//! same CAS as the counts: a crash or cancellation between the dedup
//! insert and the projection write, or a `VersionConflict` return, is
//! healed by replaying the identical event (the duplicate path compares
//! the stored payload, then idempotently re-applies). Known limitation:
//! the applied-source sets grow with each author's / day's history and
//! every ingest re-encodes the whole set under CAS — O(history) write
//! amplification per prolific author; acceptable at current scale, revisit
//! if a single author record approaches backend value-size limits. A
//! replay whose
//! payload *conflicts* with the stored record (same source id, different
//! author/day/eligibility/emoji) is a typed error, never a silent
//! `Duplicate`. Callers may safely retry a whole ingestion after any
//! error; replays converge.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use teloxide_storage::v2::{
    ConditionalOutcome, InsertOutcome, KvStorage, Observed, Scope, ScopedKey, StorageError,
    VersionedStorage,
};

use crate::engagement::{CumulativeReturn, day_index_for};

/// Consumer-supplied reporting-day boundary: UTC offset of the reporting
/// timezone plus the local second-of-day at which a reporting day starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayBoundary {
    pub utc_offset_seconds: i64,
    pub day_start_seconds: i64,
}

impl DayBoundary {
    pub fn day_index(&self, unix_seconds: i64) -> i64 {
        day_index_for(
            unix_seconds,
            self.utc_offset_seconds,
            self.day_start_seconds,
        )
    }
}

/// One ingested message fact. `source_id` is the consumer's stable
/// deduplication id (e.g. the Telegram message id within the scope).
/// `eligible` is the consumer's population decision (human message):
/// ineligible events are deduplicated but never enter author projections.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageEvent {
    pub source_id: String,
    pub author_id: i64,
    pub unix_seconds: i64,
    pub eligible: bool,
}

/// One observed reaction addition (not the latest snapshot count).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionAddition {
    pub source_id: String,
    pub emoji: String,
    pub unix_seconds: i64,
}

/// One latest-snapshot observation for a (message, emoji) pair.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionSnapshot {
    pub message_source_id: String,
    pub emoji: String,
    pub count: u64,
    pub observed_at_unix: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IngestOutcome {
    Applied,
    Duplicate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotOutcome {
    Applied,
    Stale,
}

/// Errors from the statistics storage layer.
#[derive(Debug)]
pub enum StatsError {
    Storage(StorageError),
    /// Same source id replayed with a payload that conflicts with the
    /// stored record (different author/day/eligibility/emoji).
    ConflictingDuplicate,
    /// Stored meta (schema version or day boundary) does not match this
    /// store's configuration.
    SchemaMismatch(&'static str),
    /// Stored bytes do not decode into the expected record shape.
    CorruptRecord,
}

impl std::fmt::Display for StatsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(err) => write!(f, "storage error: {err}"),
            Self::ConflictingDuplicate => {
                f.write_str("duplicate source id with conflicting payload")
            }
            Self::SchemaMismatch(what) => write!(f, "stored schema mismatch: {what}"),
            Self::CorruptRecord => f.write_str("stored record is corrupt"),
        }
    }
}

impl std::error::Error for StatsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Storage(err) => Some(err),
            _ => None,
        }
    }
}

impl From<StorageError> for StatsError {
    fn from(err: StorageError) -> Self {
        Self::Storage(err)
    }
}

/// Eligible-activity projection for one author.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorActivity {
    pub author_id: i64,
    pub first_day: Option<i64>,
    pub last_day: Option<i64>,
    pub active_days: u64,
    pub messages: u64,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct StoredMessage {
    author_id: i64,
    day: i64,
    eligible: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredAuthor {
    days: Vec<i64>,
    messages: u64,
    /// Message source ids already folded into days/messages. Updated in
    /// the same CAS as the counts, which is what makes replay converge
    /// after a crash between dedup insert and projection write.
    #[serde(default)]
    applied: BTreeSet<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredDayCounts {
    counts: BTreeMap<String, u64>,
    #[serde(default)]
    applied: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StoredMeta {
    schema_version: u32,
    utc_offset_seconds: i64,
    day_start_seconds: i64,
}

const SCHEMA_VERSION: u32 = 1;

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct StoredReaction {
    day: i64,
    emoji: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredSnapshot {
    count: u64,
    observed_at_unix: i64,
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, StorageError> {
    serde_json::to_vec(value).map_err(|err| StorageError::Backend(Box::new(err)))
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, StatsError> {
    serde_json::from_slice(bytes).map_err(|_| StatsError::CorruptRecord)
}

/// Stateful statistics store over a caller-provided V2 backend and scope.
pub struct StatsStore<S> {
    storage: Arc<S>,
    scope: Scope,
    boundary: DayBoundary,
    meta_checked: std::sync::OnceLock<()>,
}

impl<S> StatsStore<S>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    /// Creates a store. The schema/boundary check is lazy: it runs (and
    /// is cached) on the first operation — including reads, which
    /// therefore write the `meta` record into a fresh scope —
    /// which also verifies the backend reports versioned-CAS capability.
    pub fn new(storage: Arc<S>, scope: Scope, boundary: DayBoundary) -> Self {
        Self {
            storage,
            scope,
            boundary,
            meta_checked: std::sync::OnceLock::new(),
        }
    }

    async fn ensure_meta(&self) -> Result<(), StatsError> {
        if self.meta_checked.get().is_some() {
            return Ok(());
        }
        if !VersionedStorage::capabilities(&*self.storage).versioned_cas {
            return Err(StorageError::Unsupported("backend does not support versioned CAS").into());
        }
        let mine = StoredMeta {
            schema_version: SCHEMA_VERSION,
            utc_offset_seconds: self.boundary.utc_offset_seconds,
            day_start_seconds: self.boundary.day_start_seconds,
        };
        let key = self.key("meta".to_owned())?;
        match self.storage.get(&key).await? {
            Some(bytes) => {
                let stored: StoredMeta = decode(&bytes)?;
                if stored != mine {
                    return Err(StatsError::SchemaMismatch(
                        "scope meta (schema version or day boundary) does not match this store",
                    ));
                }
            }
            None => match self.storage.insert_if_absent(key, encode(&mine)?).await? {
                InsertOutcome::Inserted => {}
                InsertOutcome::Existing { value, .. } => {
                    let stored: StoredMeta = decode(&value)?;
                    if stored != mine {
                        return Err(StatsError::SchemaMismatch(
                            "scope meta (schema version or day boundary) does not match this store",
                        ));
                    }
                }
            },
        }
        let _ = self.meta_checked.set(());
        Ok(())
    }

    fn key(&self, suffix: String) -> Result<ScopedKey, StorageError> {
        ScopedKey::new(self.scope.clone(), suffix)
    }

    /// CAS read-modify-write loop: `apply` returns `None` for "no change
    /// needed" (converged) or the next value to install. Bounded retries.
    async fn cas_loop<T>(
        &self,
        key: &ScopedKey,
        default: T,
        mut apply: impl FnMut(&mut T) -> bool,
    ) -> Result<(), StatsError>
    where
        T: Serialize + serde::de::DeserializeOwned + Clone,
    {
        for _ in 0..64 {
            match self.storage.observe(key).await? {
                Observed::Present { value, version } => {
                    let mut current: T = decode(&value)?;
                    if !apply(&mut current) {
                        return Ok(());
                    }
                    let bytes = encode(&current)?;
                    match self.storage.replace_if_version(key, version, bytes).await? {
                        ConditionalOutcome::Applied => return Ok(()),
                        ConditionalOutcome::Changed { .. } => continue,
                    }
                }
                Observed::Absent { .. } => {
                    let mut fresh = default.clone();
                    if !apply(&mut fresh) {
                        return Ok(());
                    }
                    let bytes = encode(&fresh)?;
                    match self.storage.insert_if_absent(key.clone(), bytes).await? {
                        InsertOutcome::Inserted => return Ok(()),
                        InsertOutcome::Existing { .. } => continue,
                    }
                }
            }
        }
        Err(StatsError::Storage(StorageError::VersionConflict))
    }

    async fn ensure_author_indexed(&self, author_id: i64) -> Result<(), StatsError> {
        let key = self.key("authors-index".to_owned())?;
        self.cas_loop(&key, Vec::<i64>::new(), |index| {
            if index.contains(&author_id) {
                false
            } else {
                index.push(author_id);
                true
            }
        })
        .await
    }

    /// Idempotently ingests one message fact. The first delivery applies
    /// author-projection effects; replays (same `source_id` and identical
    /// payload) are duplicates and never double-count — they also heal a
    /// projection/index write lost to crash or cancellation. A replay
    /// with a conflicting payload is [`StatsError::ConflictingDuplicate`].
    pub async fn ingest_message(&self, event: &MessageEvent) -> Result<IngestOutcome, StatsError> {
        if event.source_id.is_empty() {
            return Err(StorageError::InvalidKey.into());
        }
        self.ensure_meta().await?;
        let day = self.boundary.day_index(event.unix_seconds);
        let stored = StoredMessage {
            author_id: event.author_id,
            day,
            eligible: event.eligible,
        };
        let ev_key = self.key(format!("msg:{}", event.source_id))?;
        let (payload, outcome) = match self
            .storage
            .insert_if_absent(ev_key, encode(&stored)?)
            .await?
        {
            InsertOutcome::Inserted => (stored, IngestOutcome::Applied),
            InsertOutcome::Existing { value, .. } => {
                let existing: StoredMessage = decode(&value)?;
                if existing != stored {
                    return Err(StatsError::ConflictingDuplicate);
                }
                (existing, IngestOutcome::Duplicate)
            }
        };
        if payload.eligible {
            // Idempotent: the applied-source set lives in the same CAS as
            // the counts, so replay after any interruption converges.
            self.apply_message_projection(&event.source_id, payload.author_id, payload.day)
                .await?;
            self.ensure_author_indexed(payload.author_id).await?;
        }
        Ok(outcome)
    }

    async fn apply_message_projection(
        &self,
        source_id: &str,
        author_id: i64,
        day: i64,
    ) -> Result<(), StatsError> {
        let author_key = self.key(format!("author:{author_id}"))?;
        let source = source_id.to_owned();
        self.cas_loop(
            &author_key,
            StoredAuthor {
                days: Vec::new(),
                messages: 0,
                applied: BTreeSet::new(),
            },
            |author| {
                if author.applied.contains(&source) {
                    return false;
                }
                author.applied.insert(source.clone());
                author.messages = author.messages.saturating_add(1);
                if !author.days.contains(&day) {
                    author.days.push(day);
                    author.days.sort_unstable();
                }
                true
            },
        )
        .await
    }

    /// Idempotently ingests one reaction addition into the per-day
    /// emoji aggregate for its reporting day. Replay semantics mirror
    /// [`Self::ingest_message`]: identical replays heal and never
    /// double-count; conflicting payloads are
    /// [`StatsError::ConflictingDuplicate`].
    pub async fn ingest_reaction_addition(
        &self,
        event: &ReactionAddition,
    ) -> Result<IngestOutcome, StatsError> {
        if event.source_id.is_empty() || event.emoji.is_empty() {
            return Err(StorageError::InvalidKey.into());
        }
        self.ensure_meta().await?;
        let day = self.boundary.day_index(event.unix_seconds);
        let stored = StoredReaction {
            day,
            emoji: event.emoji.clone(),
        };
        let ev_key = self.key(format!("rx-ev:{}", event.source_id))?;
        let (payload, outcome) = match self
            .storage
            .insert_if_absent(ev_key, encode(&stored)?)
            .await?
        {
            InsertOutcome::Inserted => (stored, IngestOutcome::Applied),
            InsertOutcome::Existing { value, .. } => {
                let existing: StoredReaction = decode(&value)?;
                if existing != stored {
                    return Err(StatsError::ConflictingDuplicate);
                }
                (existing, IngestOutcome::Duplicate)
            }
        };
        let day_key = self.key(format!("rx-day:{}", payload.day))?;
        let source = event.source_id.clone();
        let emoji = payload.emoji;
        self.cas_loop(
            &day_key,
            StoredDayCounts {
                counts: BTreeMap::new(),
                applied: BTreeSet::new(),
            },
            |day_record| {
                if day_record.applied.contains(&source) {
                    return false;
                }
                day_record.applied.insert(source.clone());
                let count = day_record.counts.entry(emoji.clone()).or_insert(0);
                *count = count.saturating_add(1);
                true
            },
        )
        .await?;
        Ok(outcome)
    }

    /// Applies a latest-snapshot observation. Older observations than the
    /// stored one are stale no-ops; at equal timestamps only a strictly
    /// greater count replaces (arrival-order independent).
    pub async fn put_reaction_snapshot(
        &self,
        snapshot: &ReactionSnapshot,
    ) -> Result<SnapshotOutcome, StatsError> {
        if snapshot.message_source_id.is_empty() || snapshot.emoji.is_empty() {
            return Err(StorageError::InvalidKey.into());
        }
        self.ensure_meta().await?;
        let key = self.key(format!(
            "rx-snap:{}:{}:{}",
            snapshot.message_source_id.len(),
            snapshot.message_source_id,
            snapshot.emoji
        ))?;
        for _ in 0..64 {
            match self.storage.observe(&key).await? {
                Observed::Present { value, version } => {
                    let current: StoredSnapshot = decode(&value)?;
                    if snapshot.observed_at_unix < current.observed_at_unix
                        || (snapshot.observed_at_unix == current.observed_at_unix
                            && snapshot.count <= current.count)
                    {
                        return Ok(SnapshotOutcome::Stale);
                    }
                    let next = StoredSnapshot {
                        count: snapshot.count,
                        observed_at_unix: snapshot.observed_at_unix,
                    };
                    match self
                        .storage
                        .replace_if_version(&key, version, encode(&next)?)
                        .await?
                    {
                        ConditionalOutcome::Applied => return Ok(SnapshotOutcome::Applied),
                        ConditionalOutcome::Changed { .. } => continue,
                    }
                }
                Observed::Absent { .. } => {
                    let next = StoredSnapshot {
                        count: snapshot.count,
                        observed_at_unix: snapshot.observed_at_unix,
                    };
                    match self
                        .storage
                        .insert_if_absent(key.clone(), encode(&next)?)
                        .await?
                    {
                        InsertOutcome::Inserted => return Ok(SnapshotOutcome::Applied),
                        InsertOutcome::Existing { .. } => continue,
                    }
                }
            }
        }
        Err(StatsError::Storage(StorageError::VersionConflict))
    }

    /// Eligible-activity projection for one author, if any was ingested.
    pub async fn author_activity(
        &self,
        author_id: i64,
    ) -> Result<Option<AuthorActivity>, StatsError> {
        self.ensure_meta().await?;
        let key = self.key(format!("author:{author_id}"))?;
        match self.storage.get(&key).await? {
            Some(bytes) => {
                let stored: StoredAuthor = decode(&bytes)?;
                // Defensive: writers maintain sorted-unique days, but a
                // legacy/corrupt record must not silently misreport.
                let mut days = stored.days;
                days.sort_unstable();
                days.dedup();
                Ok(Some(AuthorActivity {
                    author_id,
                    first_day: days.first().copied(),
                    last_day: days.last().copied(),
                    active_days: days.len() as u64,
                    messages: stored.messages,
                }))
            }
            None => Ok(None),
        }
    }

    /// Cumulative new-author returns over all indexed authors, computed by
    /// the pure [`crate::engagement::cumulative_returns`] over stored
    /// eligible activity. `cutoff_day` is the last *completely observed*
    /// reporting day (consumer policy).
    pub async fn cumulative_returns(
        &self,
        cutoff_day: i64,
        min_first_day: i64,
        horizons: &[i64],
    ) -> Result<Vec<CumulativeReturn>, StatsError> {
        self.ensure_meta().await?;
        let index_key = self.key("authors-index".to_owned())?;
        let index: Vec<i64> = match self.storage.get(&index_key).await? {
            Some(bytes) => decode(&bytes)?,
            None => Vec::new(),
        };
        let mut activity: Vec<(i64, i64)> = Vec::new();
        for author_id in index {
            let key = self.key(format!("author:{author_id}"))?;
            // An indexed author without a record is corruption, not a
            // quiet "no eligible authors": fail closed.
            let Some(bytes) = self.storage.get(&key).await? else {
                return Err(StatsError::CorruptRecord);
            };
            let stored: StoredAuthor = decode(&bytes)?;
            for day in stored.days {
                activity.push((author_id, day));
            }
        }
        Ok(crate::engagement::cumulative_returns(
            &activity,
            cutoff_day,
            min_first_day,
            horizons,
        ))
    }

    /// Reaction addition counts by emoji over an inclusive day window,
    /// summed from per-day aggregates. Costs one backend read per day in
    /// the window; bound the window at the call site.
    pub async fn reaction_additions_in_window(
        &self,
        from_day: i64,
        to_day: i64,
    ) -> Result<BTreeMap<String, u64>, StatsError> {
        self.ensure_meta().await?;
        let mut totals: BTreeMap<String, u64> = BTreeMap::new();
        if to_day < from_day {
            return Ok(totals);
        }
        for day in from_day..=to_day {
            let key = self.key(format!("rx-day:{day}"))?;
            if let Some(bytes) = self.storage.get(&key).await? {
                let day_record: StoredDayCounts = decode(&bytes)?;
                for (emoji, count) in day_record.counts {
                    *totals.entry(emoji).or_insert(0) += count;
                }
            }
        }
        Ok(totals)
    }

    /// Latest stored snapshot for one (message, emoji) pair:
    /// `(count, observed_at_unix)`.
    pub async fn reaction_snapshot(
        &self,
        message_source_id: &str,
        emoji: &str,
    ) -> Result<Option<(u64, i64)>, StatsError> {
        self.ensure_meta().await?;
        let key = self.key(format!(
            "rx-snap:{}:{}:{}",
            message_source_id.len(),
            message_source_id,
            emoji
        ))?;
        match self.storage.get(&key).await? {
            Some(bytes) => {
                let stored: StoredSnapshot = decode(&bytes)?;
                Ok(Some((stored.count, stored.observed_at_unix)))
            }
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use teloxide_storage::v2::{InMemKvStorage, Scope};

    fn store() -> StatsStore<InMemKvStorage> {
        StatsStore::new(
            InMemKvStorage::new(),
            Scope::new("stats-test").unwrap(),
            DayBoundary {
                utc_offset_seconds: 0,
                day_start_seconds: 0,
            },
        )
    }

    fn msg(source_id: &str, author_id: i64, day: i64, eligible: bool) -> MessageEvent {
        MessageEvent {
            source_id: source_id.to_owned(),
            author_id,
            unix_seconds: day * 86_400 + 3_600,
            eligible,
        }
    }

    #[tokio::test]
    async fn ingest_deduplicates_and_projects_author_activity() {
        let store = store();
        let ev = msg("m1", 7, 10, true);
        assert_eq!(
            store.ingest_message(&ev).await.unwrap(),
            IngestOutcome::Applied
        );
        assert_eq!(
            store.ingest_message(&ev).await.unwrap(),
            IngestOutcome::Duplicate
        );
        let activity = store.author_activity(7).await.unwrap().unwrap();
        assert_eq!(activity.messages, 1);
        assert_eq!(activity.first_day, Some(10));
        assert_eq!(activity.active_days, 1);

        store.ingest_message(&msg("m2", 7, 10, true)).await.unwrap();
        store.ingest_message(&msg("m3", 7, 13, true)).await.unwrap();
        let activity = store.author_activity(7).await.unwrap().unwrap();
        assert_eq!(
            (activity.first_day, activity.last_day),
            (Some(10), Some(13))
        );
        assert_eq!((activity.active_days, activity.messages), (2, 3));
    }

    #[tokio::test]
    async fn ineligible_events_never_enter_projections() {
        let store = store();
        store
            .ingest_message(&msg("bot1", 99, 5, false))
            .await
            .unwrap();
        assert!(store.author_activity(99).await.unwrap().is_none());
        let results = store.cumulative_returns(100, 0, &[7]).await.unwrap();
        let [r] = results.as_slice() else {
            panic!("one horizon");
        };
        assert_eq!(r.eligible, 0);
        assert_eq!(r.rate, None);
    }

    #[tokio::test]
    async fn cumulative_returns_over_stored_activity() {
        let store = store();
        // Author 1: first day 0, returns day 1. Author 2: first day 0 only.
        // Author 3: first day 10, returns day 13 (D3) only.
        for ev in [
            msg("a1", 1, 0, true),
            msg("a2", 1, 1, true),
            msg("b1", 2, 0, true),
            msg("c1", 3, 10, true),
            msg("c2", 3, 13, true),
        ] {
            store.ingest_message(&ev).await.unwrap();
        }
        let results = store.cumulative_returns(100, 0, &[1, 7, 30]).await.unwrap();
        assert_eq!((results[0].eligible, results[0].returned), (3, 1));
        assert_eq!((results[1].eligible, results[1].returned), (3, 2));
        assert_eq!((results[2].eligible, results[2].returned), (3, 2));
        // Replay does not change projections.
        store.ingest_message(&msg("a2", 1, 1, true)).await.unwrap();
        let again = store.cumulative_returns(100, 0, &[1, 7, 30]).await.unwrap();
        assert_eq!(again, results);
    }

    #[tokio::test]
    async fn reaction_additions_deduplicate_and_window_sum() {
        let store = store();
        let rx = |id: &str, emoji: &str, day: i64| ReactionAddition {
            source_id: id.to_owned(),
            emoji: emoji.to_owned(),
            unix_seconds: day * 86_400 + 3_600,
        };
        assert_eq!(
            store
                .ingest_reaction_addition(&rx("r1", "👍", 10))
                .await
                .unwrap(),
            IngestOutcome::Applied
        );
        assert_eq!(
            store
                .ingest_reaction_addition(&rx("r1", "👍", 10))
                .await
                .unwrap(),
            IngestOutcome::Duplicate
        );
        store
            .ingest_reaction_addition(&rx("r2", "👍", 10))
            .await
            .unwrap();
        store
            .ingest_reaction_addition(&rx("r3", "❤️", 12))
            .await
            .unwrap();
        let window = store.reaction_additions_in_window(10, 11).await.unwrap();
        assert_eq!(window.get("👍"), Some(&2));
        assert_eq!(window.get("❤️"), None);
        let window = store.reaction_additions_in_window(10, 12).await.unwrap();
        assert_eq!(window.get("❤️"), Some(&1));
    }

    #[tokio::test]
    async fn reaction_snapshot_stale_observation_is_noop() {
        let store = store();
        let snap = |count: u64, at: i64| ReactionSnapshot {
            message_source_id: "42".to_owned(),
            emoji: "👍".to_owned(),
            count,
            observed_at_unix: at,
        };
        assert_eq!(
            store.put_reaction_snapshot(&snap(3, 200)).await.unwrap(),
            SnapshotOutcome::Applied
        );
        assert_eq!(
            store.put_reaction_snapshot(&snap(9, 100)).await.unwrap(),
            SnapshotOutcome::Stale
        );
        assert_eq!(
            store.reaction_snapshot("42", "👍").await.unwrap(),
            Some((3, 200))
        );
        assert_eq!(
            store.put_reaction_snapshot(&snap(4, 200)).await.unwrap(),
            SnapshotOutcome::Applied
        );
        assert_eq!(
            store.reaction_snapshot("42", "👍").await.unwrap(),
            Some((4, 200))
        );
    }

    #[tokio::test]
    async fn crash_between_dedup_and_projection_heals_on_replay() {
        let backend = InMemKvStorage::new();
        let store = StatsStore::new(
            backend.clone(),
            Scope::new("stats-test").unwrap(),
            DayBoundary {
                utc_offset_seconds: 0,
                day_start_seconds: 0,
            },
        );
        // Simulate a crash after the dedup insert, before any projection.
        let key = ScopedKey::new(Scope::new("stats-test").unwrap(), "msg:m-crash").unwrap();
        let planted = StoredMessage {
            author_id: 7,
            day: 10,
            eligible: true,
        };
        backend.put(key, encode(&planted).unwrap()).await.unwrap();
        let outcome = store
            .ingest_message(&msg("m-crash", 7, 10, true))
            .await
            .unwrap();
        assert_eq!(outcome, IngestOutcome::Duplicate);
        let activity = store.author_activity(7).await.unwrap().unwrap();
        assert_eq!(activity.messages, 1);
        // And the author is indexed (cumulative sees them).
        let results = store.cumulative_returns(100, 0, &[7]).await.unwrap();
        assert_eq!(results[0].eligible, 1);
    }

    #[tokio::test]
    async fn reaction_crash_between_dedup_and_aggregate_heals_on_replay() {
        let backend = InMemKvStorage::new();
        let store = StatsStore::new(
            backend.clone(),
            Scope::new("stats-test").unwrap(),
            DayBoundary {
                utc_offset_seconds: 0,
                day_start_seconds: 0,
            },
        );
        let key = ScopedKey::new(Scope::new("stats-test").unwrap(), "rx-ev:r-crash").unwrap();
        let planted = StoredReaction {
            day: 10,
            emoji: "👍".to_owned(),
        };
        backend.put(key, encode(&planted).unwrap()).await.unwrap();
        let rx = ReactionAddition {
            source_id: "r-crash".to_owned(),
            emoji: "👍".to_owned(),
            unix_seconds: 10 * 86_400 + 3_600,
        };
        assert_eq!(
            store.ingest_reaction_addition(&rx).await.unwrap(),
            IngestOutcome::Duplicate
        );
        let window = store.reaction_additions_in_window(10, 10).await.unwrap();
        assert_eq!(window.get("👍"), Some(&1));
    }

    #[tokio::test]
    async fn conflicting_duplicate_payload_is_typed_error() {
        let store = store();
        store.ingest_message(&msg("m1", 7, 10, true)).await.unwrap();
        // Same source id, different author/day: conflict, not silent Duplicate.
        let err = store
            .ingest_message(&msg("m1", 8, 99, true))
            .await
            .unwrap_err();
        assert!(matches!(err, StatsError::ConflictingDuplicate), "{err:?}");
        // No dangling projection/index for the conflicting author.
        assert!(store.author_activity(8).await.unwrap().is_none());
        let results = store.cumulative_returns(100, 0, &[7]).await.unwrap();
        assert_eq!(results[0].eligible, 1);
        // Reactions: same source id, different emoji conflicts too.
        let rx = |emoji: &str| ReactionAddition {
            source_id: "r1".to_owned(),
            emoji: emoji.to_owned(),
            unix_seconds: 10 * 86_400 + 3_600,
        };
        store.ingest_reaction_addition(&rx("👍")).await.unwrap();
        let err = store.ingest_reaction_addition(&rx("❤️")).await.unwrap_err();
        assert!(matches!(err, StatsError::ConflictingDuplicate), "{err:?}");
    }

    #[tokio::test]
    async fn concurrent_ingestion_same_author_and_many_authors_converges() {
        let store = std::sync::Arc::new(store());
        let mut handles = Vec::new();
        for i in 0..32 {
            let store = store.clone();
            handles.push(tokio::spawn(async move {
                store
                    .ingest_message(&msg(&format!("c{i}"), 7, 10, true))
                    .await
            }));
        }
        for handle in handles {
            handle.await.unwrap().unwrap();
        }
        assert_eq!(
            store.author_activity(7).await.unwrap().unwrap().messages,
            32
        );

        let mut handles = Vec::new();
        for i in 0..32 {
            let store = store.clone();
            handles.push(tokio::spawn(async move {
                store
                    .ingest_message(&msg(&format!("d{i}"), 100 + i, 10, true))
                    .await
            }));
        }
        for handle in handles {
            handle.await.unwrap().unwrap();
        }
        for author in 100..132 {
            assert!(
                store.author_activity(author).await.unwrap().is_some(),
                "author {author} missing from index/projection"
            );
        }
    }

    #[tokio::test]
    async fn dangling_author_index_is_corrupt_not_silent_skip() {
        let backend = InMemKvStorage::new();
        let store = StatsStore::new(
            backend.clone(),
            Scope::new("stats-test").unwrap(),
            DayBoundary {
                utc_offset_seconds: 0,
                day_start_seconds: 0,
            },
        );
        let key = ScopedKey::new(Scope::new("stats-test").unwrap(), "authors-index").unwrap();
        backend
            .put(key, encode(&vec![42_i64]).unwrap())
            .await
            .unwrap();
        let err = store.cumulative_returns(100, 0, &[7]).await.unwrap_err();
        assert!(matches!(err, StatsError::CorruptRecord), "{err:?}");
    }

    #[tokio::test]
    async fn boundary_mismatch_on_same_scope_fails_closed() {
        let backend = InMemKvStorage::new();
        let scope = Scope::new("stats-test").unwrap();
        let a = StatsStore::new(
            backend.clone(),
            scope.clone(),
            DayBoundary {
                utc_offset_seconds: 0,
                day_start_seconds: 0,
            },
        );
        a.ingest_message(&msg("m1", 1, 0, true)).await.unwrap();
        let b = StatsStore::new(
            backend,
            scope,
            DayBoundary {
                utc_offset_seconds: 3_600,
                day_start_seconds: 0,
            },
        );
        let err = b.ingest_message(&msg("m2", 1, 0, true)).await.unwrap_err();
        assert!(matches!(err, StatsError::SchemaMismatch(_)), "{err:?}");
    }

    #[tokio::test]
    async fn malformed_author_record_is_corrupt_and_empty_ids_rejected() {
        let backend = InMemKvStorage::new();
        let store = StatsStore::new(
            backend.clone(),
            Scope::new("stats-test").unwrap(),
            DayBoundary {
                utc_offset_seconds: 0,
                day_start_seconds: 0,
            },
        );
        let key = ScopedKey::new(Scope::new("stats-test").unwrap(), "author:7").unwrap();
        backend.put(key, b"garbage".to_vec()).await.unwrap();
        let err = store.author_activity(7).await.unwrap_err();
        assert!(matches!(err, StatsError::CorruptRecord), "{err:?}");
        let err = store
            .ingest_message(&msg("", 7, 10, true))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StatsError::Storage(StorageError::InvalidKey)),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn concurrent_identical_deliveries_apply_exactly_once() {
        let store = std::sync::Arc::new(store());
        let mut handles = Vec::new();
        for _ in 0..16 {
            let store = store.clone();
            handles.push(tokio::spawn(async move {
                store.ingest_message(&msg("same-1", 7, 10, true)).await
            }));
        }
        let mut applied = 0;
        for handle in handles {
            match handle.await.unwrap().unwrap() {
                IngestOutcome::Applied => applied += 1,
                IngestOutcome::Duplicate => {}
            }
        }
        assert_eq!(applied, 1);
        assert_eq!(store.author_activity(7).await.unwrap().unwrap().messages, 1);
    }

    #[tokio::test]
    async fn eligibility_flip_on_replay_is_conflict_not_projection() {
        let store = store();
        store
            .ingest_message(&msg("m1", 7, 10, false))
            .await
            .unwrap();
        let err = store
            .ingest_message(&msg("m1", 7, 10, true))
            .await
            .unwrap_err();
        assert!(matches!(err, StatsError::ConflictingDuplicate), "{err:?}");
        assert!(store.author_activity(7).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn scopes_are_isolated() {
        let backend = InMemKvStorage::new();
        let a = StatsStore::new(
            backend.clone(),
            Scope::new("scope-a").unwrap(),
            DayBoundary {
                utc_offset_seconds: 0,
                day_start_seconds: 0,
            },
        );
        let b = StatsStore::new(
            backend,
            Scope::new("scope-b").unwrap(),
            DayBoundary {
                utc_offset_seconds: 0,
                day_start_seconds: 0,
            },
        );
        a.ingest_message(&msg("m1", 1, 0, true)).await.unwrap();
        assert!(b.author_activity(1).await.unwrap().is_none());
    }
}
