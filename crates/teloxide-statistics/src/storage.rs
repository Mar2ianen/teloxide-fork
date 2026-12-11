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
//!   message count), updated by CAS so concurrent ingestion converges.
//! - `authors-index` — all author ids with eligible activity (CAS-maintained;
//!   the V2 layer has no prefix scan yet, so enumeration goes through the
//!   index). Known limitation: an author whose first ingestion is
//!   interrupted between the author write and the index write is healed on
//!   duplicate replay (the duplicate path re-ensures the index).
//! - `rx-ev:{source_id}` — reaction-addition dedup record.
//! - `rx-day:{day}` — per-day emoji→count addition aggregates (CAS).
//! - `rx-snap:{message_len}:{message_source_id}:{emoji}` — latest reaction
//!   snapshot per (message, emoji); older observations are stale no-ops.
//!
//! Exactly-once effect per event is gated by `insert_if_absent` on the
//! dedup record: only the winning ingestion applies projection updates.

use std::collections::BTreeMap;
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

/// Eligible-activity projection for one author.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorActivity {
    pub author_id: i64,
    pub first_day: Option<i64>,
    pub last_day: Option<i64>,
    pub active_days: u64,
    pub messages: u64,
}

#[derive(Serialize, Deserialize)]
struct StoredMessage {
    author_id: i64,
    day: i64,
    eligible: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredAuthor {
    days: Vec<i64>,
    messages: u64,
}

#[derive(Serialize, Deserialize)]
struct StoredReaction {
    day: i64,
    emoji: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredSnapshot {
    count: u64,
    observed_at_unix: i64,
}

fn json_err(err: serde_json::Error) -> StorageError {
    StorageError::Backend(Box::new(err))
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, StorageError> {
    serde_json::to_vec(value).map_err(json_err)
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, StorageError> {
    serde_json::from_slice(bytes).map_err(json_err)
}

/// Stateful statistics store over a caller-provided V2 backend and scope.
pub struct StatsStore<S> {
    storage: Arc<S>,
    scope: Scope,
    boundary: DayBoundary,
}

impl<S> StatsStore<S>
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
{
    pub fn new(storage: Arc<S>, scope: Scope, boundary: DayBoundary) -> Self {
        Self {
            storage,
            scope,
            boundary,
        }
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
    ) -> Result<(), StorageError>
    where
        T: Serialize + serde::de::DeserializeOwned + Clone,
    {
        for _ in 0..16 {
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
        Err(StorageError::VersionConflict)
    }

    async fn ensure_author_indexed(&self, author_id: i64) -> Result<(), StorageError> {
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
    /// author-projection effects; replays (same `source_id`) are duplicates
    /// and never double-count.
    pub async fn ingest_message(
        &self,
        event: &MessageEvent,
    ) -> Result<IngestOutcome, StorageError> {
        let day = self.boundary.day_index(event.unix_seconds);
        let stored = StoredMessage {
            author_id: event.author_id,
            day,
            eligible: event.eligible,
        };
        let ev_key = self.key(format!("msg:{}", event.source_id))?;
        match self
            .storage
            .insert_if_absent(ev_key, encode(&stored)?)
            .await?
        {
            InsertOutcome::Inserted => {}
            InsertOutcome::Existing { .. } => {
                if event.eligible {
                    // Heal the crash window between author write and index
                    // write on replay.
                    self.ensure_author_indexed(event.author_id).await?;
                }
                return Ok(IngestOutcome::Duplicate);
            }
        }
        if event.eligible {
            let author_key = self.key(format!("author:{}", event.author_id))?;
            self.cas_loop(
                &author_key,
                StoredAuthor {
                    days: Vec::new(),
                    messages: 0,
                },
                |author| {
                    if !author.days.contains(&day) {
                        author.days.push(day);
                        // Days arrive out of order only across concurrent
                        // ingestions; keep the set sorted for first/last.
                        author.days.sort_unstable();
                    }
                    author.messages += 1;
                    true
                },
            )
            .await?;
            self.ensure_author_indexed(event.author_id).await?;
        }
        Ok(IngestOutcome::Applied)
    }

    /// Idempotently ingests one reaction addition into the per-day
    /// emoji aggregate for its reporting day.
    pub async fn ingest_reaction_addition(
        &self,
        event: &ReactionAddition,
    ) -> Result<IngestOutcome, StorageError> {
        let day = self.boundary.day_index(event.unix_seconds);
        let stored = StoredReaction {
            day,
            emoji: event.emoji.clone(),
        };
        let ev_key = self.key(format!("rx-ev:{}", event.source_id))?;
        match self
            .storage
            .insert_if_absent(ev_key, encode(&stored)?)
            .await?
        {
            InsertOutcome::Inserted => {}
            InsertOutcome::Existing { .. } => return Ok(IngestOutcome::Duplicate),
        }
        let day_key = self.key(format!("rx-day:{day}"))?;
        let emoji = event.emoji.clone();
        self.cas_loop(&day_key, BTreeMap::<String, u64>::new(), |counts| {
            *counts.entry(emoji.clone()).or_insert(0) += 1;
            true
        })
        .await?;
        Ok(IngestOutcome::Applied)
    }

    /// Applies a latest-snapshot observation. Older observations than the
    /// stored one are stale no-ops; equal timestamps replace (idempotent
    /// replay of the same observation converges).
    pub async fn put_reaction_snapshot(
        &self,
        snapshot: &ReactionSnapshot,
    ) -> Result<SnapshotOutcome, StorageError> {
        let key = self.key(format!(
            "rx-snap:{}:{}:{}",
            snapshot.message_source_id.len(),
            snapshot.message_source_id,
            snapshot.emoji
        ))?;
        for _ in 0..16 {
            match self.storage.observe(&key).await? {
                Observed::Present { value, version } => {
                    let current: StoredSnapshot = decode(&value)?;
                    if snapshot.observed_at_unix < current.observed_at_unix {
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
        Err(StorageError::VersionConflict)
    }

    /// Eligible-activity projection for one author, if any was ingested.
    pub async fn author_activity(
        &self,
        author_id: i64,
    ) -> Result<Option<AuthorActivity>, StorageError> {
        let key = self.key(format!("author:{author_id}"))?;
        match self.storage.get(&key).await? {
            Some(bytes) => {
                let stored: StoredAuthor = decode(&bytes)?;
                Ok(Some(AuthorActivity {
                    author_id,
                    first_day: stored.days.first().copied(),
                    last_day: stored.days.last().copied(),
                    active_days: stored.days.len() as u64,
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
    ) -> Result<Vec<CumulativeReturn>, StorageError> {
        let index_key = self.key("authors-index".to_owned())?;
        let index: Vec<i64> = match self.storage.get(&index_key).await? {
            Some(bytes) => decode(&bytes)?,
            None => Vec::new(),
        };
        let mut activity: Vec<(i64, i64)> = Vec::new();
        for author_id in index {
            let key = self.key(format!("author:{author_id}"))?;
            if let Some(bytes) = self.storage.get(&key).await? {
                let stored: StoredAuthor = decode(&bytes)?;
                for day in stored.days {
                    activity.push((author_id, day));
                }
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
    /// summed from per-day aggregates.
    pub async fn reaction_additions_in_window(
        &self,
        from_day: i64,
        to_day: i64,
    ) -> Result<BTreeMap<String, u64>, StorageError> {
        let mut totals: BTreeMap<String, u64> = BTreeMap::new();
        if to_day < from_day {
            return Ok(totals);
        }
        for day in from_day..=to_day {
            let key = self.key(format!("rx-day:{day}"))?;
            if let Some(bytes) = self.storage.get(&key).await? {
                let counts: BTreeMap<String, u64> = decode(&bytes)?;
                for (emoji, count) in counts {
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
    ) -> Result<Option<(u64, i64)>, StorageError> {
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
