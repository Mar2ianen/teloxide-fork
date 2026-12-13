#![cfg(not(target_arch = "wasm32"))]

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use teloxide_statistics::storage::{
    AuthorActivity, DayBoundary, IngestOutcome, MessageEvent, ReactionAddition, ReactionSnapshot,
    SnapshotOutcome, StatsError, StatsStore,
};
use teloxide_storage::v2::{InMemKvStorage, KvStorage, Scope, StorageError, VersionedStorage};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn unique_name() -> String {
    let epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    format!("stats-{}-{epoch}-{}", std::process::id(), SEQUENCE.fetch_add(1, Ordering::Relaxed))
}

fn event(id: impl Into<String>, author_id: i64, day: i64, eligible: bool) -> MessageEvent {
    MessageEvent { source_id: id.into(), author_id, unix_seconds: day * 86_400, eligible }
}

async fn conformance<S, Open, Fut>(open: Open)
where
    S: KvStorage<Error = StorageError> + VersionedStorage<Error = StorageError>,
    Open: Fn() -> Fut,
    Fut: Future<Output = Arc<S>>,
{
    let boundary = DayBoundary { day_start_seconds: 0, utc_offset_seconds: 0 };
    let scope = Scope::new(&unique_name()).unwrap();
    let other = Scope::new(&unique_name()).unwrap();

    // Generate stable traces without a dependency on a random-number library.
    // The relational oracle below sees the input facts, not the backend's
    // serialized projection or the production cumulative_returns implementation.
    let mut trace = Vec::new();
    for seed in [11_u64, 5731, 773_323] {
        let mut state = seed;
        for i in 0..24 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let author = i64::try_from((state >> 32) % 8).unwrap() - 3;
            let day = i64::try_from((state >> 40) % 22).unwrap() - 2;
            let row = event(format!("m-{seed}-{i}"), author, day, i % 7 != 0);
            trace.push(row.clone());
            if i % 3 == 0 {
                trace.push(row);
            }
        }
    }

    let backend = open().await;
    let store = StatsStore::new(backend.clone(), scope.clone(), boundary);
    assert_eq!(store.cumulative_returns(30, 0, &[1]).await.unwrap()[0].rate, None);
    let zero_scope = Scope::new(&unique_name()).unwrap();
    let zero = StatsStore::new(backend.clone(), zero_scope, boundary);
    zero.ingest_message(&event("one", 1, 2, true)).await.unwrap();
    assert_eq!(zero.cumulative_returns(30, 0, &[1]).await.unwrap()[0].rate, Some(0.0));

    let mut facts = BTreeMap::new();
    for row in trace.iter().rev() {
        let first = facts.insert(row.source_id.clone(), row.clone()).is_none();
        let wanted = if first { IngestOutcome::Applied } else { IngestOutcome::Duplicate };
        assert_eq!(store.ingest_message(row).await.unwrap(), wanted, "{}", row.source_id);
    }

    // Different connections to the same database race; a duplicate can only
    // win once. A second key for the same author stresses the projection CAS.
    let peer = StatsStore::new(open().await, scope.clone(), boundary);
    let a = event("race-a", i64::MIN + 1, 4, true);
    let b = event("race-b", i64::MIN + 1, 5, true);
    let (left, right, independent) =
        tokio::join!(store.ingest_message(&a), peer.ingest_message(&a), peer.ingest_message(&b),);
    let pair = [left.unwrap(), right.unwrap()];
    assert_eq!(pair.iter().filter(|&&outcome| outcome == IngestOutcome::Applied).count(), 1);
    assert_eq!(independent.unwrap(), IngestOutcome::Applied);
    facts.insert(a.source_id.clone(), a.clone());
    facts.insert(b.source_id.clone(), b.clone());

    let reaction =
        ReactionAddition { source_id: "rx1".to_owned(), emoji: "👍".to_owned(), unix_seconds: 0 };
    assert_eq!(store.ingest_reaction_addition(&reaction).await.unwrap(), IngestOutcome::Applied);
    assert_eq!(peer.ingest_reaction_addition(&reaction).await.unwrap(), IngestOutcome::Duplicate);
    let mut snapshot = ReactionSnapshot {
        message_source_id: a.source_id.clone(),
        emoji: reaction.emoji.clone(),
        count: 7,
        observed_at_unix: 200,
    };
    assert_eq!(store.put_reaction_snapshot(&snapshot).await.unwrap(), SnapshotOutcome::Applied);
    snapshot.count = 42;
    snapshot.observed_at_unix = 100;
    assert_eq!(peer.put_reaction_snapshot(&snapshot).await.unwrap(), SnapshotOutcome::Stale);

    // Reopen after dropping handles, then read the same persisted projection.
    // In-memory uses a fresh StatsStore on the same backing map (not a restart).
    drop(peer);
    drop(store);
    drop(backend);
    drop(zero);

    let reopened = open().await;
    let store = StatsStore::new(reopened.clone(), scope, boundary);
    assert_eq!(store.ingest_message(&a).await.unwrap(), IngestOutcome::Duplicate);
    assert!(matches!(
        store.ingest_message(&event("race-a", i64::MIN + 1, 6, true)).await,
        Err(StatsError::ConflictingDuplicate)
    ));
    assert_eq!(
        store.reaction_snapshot(&a.source_id, &reaction.emoji).await.unwrap(),
        Some((7, 200))
    );
    assert_eq!(
        store.reaction_additions_in_window(0, 0).await.unwrap(),
        BTreeMap::from([(reaction.emoji, 1)])
    );
    let isolated = StatsStore::new(reopened, other, boundary);
    assert_eq!(isolated.author_activity(a.author_id).await.unwrap(), None);
    assert_eq!(isolated.cumulative_returns(30, 0, &[30]).await.unwrap()[0].rate, None);

    let mut per_author = BTreeMap::<i64, (BTreeSet<i64>, u64)>::new();
    for row in facts.into_values().filter(|row| row.eligible) {
        let author = per_author.entry(row.author_id).or_default();
        author.0.insert(row.unix_seconds / 86_400);
        author.1 += 1;
    }
    for (&id, (days, count)) in &per_author {
        assert_eq!(
            store.author_activity(id).await.unwrap(),
            Some(AuthorActivity {
                author_id: id,
                first_day: days.first().copied(),
                last_day: days.last().copied(),
                active_days: days.len() as u64,
                messages: *count,
            }),
        );
    }

    for metric in store.cumulative_returns(30, 0, &[1, 7, 30]).await.unwrap() {
        let n = metric.horizon_days;
        let mut expected = (0, 0);
        for (days, _) in per_author.values() {
            let first = *days.first().unwrap();
            if first >= 0 && first + n <= 30 {
                expected.0 += 1;
                expected.1 += u64::from(days.range(first + 1..=first + n).next().is_some());
            }
        }
        assert_eq!((metric.eligible, metric.returned), expected, "horizon={n}");
        let rate = if expected.0 == 0 { None } else { Some(expected.1 as f64 / expected.0 as f64) };
        assert_eq!(metric.rate, rate);
    }
}

#[tokio::test]
async fn in_memory() {
    let storage = InMemKvStorage::new();
    conformance(|| std::future::ready(storage.clone())).await;
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "turso-storage"
))]
struct TestDir(std::path::PathBuf);

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "turso-storage"
))]
impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(unique_name());
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "turso-storage"
))]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
#[tokio::test]
async fn sqlite_file() {
    let dir = TestDir::new();
    let path = dir.0.join("statistics.sqlite");
    let path = path.to_str().unwrap();
    conformance(|| async { teloxide_storage::SqliteKvStorage::open(path).await.unwrap() }).await;
}

#[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
#[cfg_attr(not(CI_POSTGRES), ignore = "requires a disposable PostgreSQL database")]
#[tokio::test]
async fn postgres() {
    let url = std::env::var("TELOXIDE_STORAGE_TEST_POSTGRES_URL").unwrap_or_else(|_| {
        "postgres://teloxide:rewrite_it_in_rust@localhost:5432/test_postgres_json".to_owned()
    });
    let url = url.as_str();
    conformance(|| async { teloxide_storage::PostgresKvStorage::open(url).await.unwrap() }).await;
}

#[cfg(feature = "redis-storage")]
#[cfg_attr(not(CI_REDIS), ignore = "requires a disposable Redis database")]
#[tokio::test]
async fn redis() {
    let url = std::env::var("TELOXIDE_STORAGE_TEST_REDIS_URL")
        .unwrap_or_else(|_| "redis://127.0.0.1:7779/15".to_owned());
    conformance(|| std::future::ready(teloxide_storage::RedisKvStorage::open(&url).unwrap())).await;
}

#[cfg(feature = "turso-storage")]
#[tokio::test]
async fn turso_wal() {
    let dir = TestDir::new();
    let path = dir.0.join("statistics.db");
    let path = path.to_str().unwrap();
    conformance(|| async { teloxide_storage::TursoKvStorage::open(path).await.unwrap() }).await;
}

#[cfg(feature = "turso-storage")]
#[tokio::test]
async fn turso_mvcc() {
    let dir = TestDir::new();
    let path = dir.0.join("statistics.db");
    let path = path.to_str().unwrap();
    conformance(|| async { teloxide_storage::TursoKvStorage::open_mvcc(path).await.unwrap() })
        .await;
}

fn single_author_value_bytes(n: u64) -> u64 {
    // All IDs are 11 ASCII bytes. Each JSON element is 13 bytes plus one
    // separator (except the last). Count the remaining fields independently.
    let overhead = format!(r#"{{"days":[0],"messages":{n},"applied":[]}}"#).len() as u64;
    overhead + n * 14 - 1
}

#[tokio::test]
#[ignore = "opt-in single-author serialized write amplification measurement"]
async fn statistics_single_author_amplification() {
    let backend = InMemKvStorage::new();
    let scope = Scope::new("perf-hot-author").unwrap();
    let store = StatsStore::new(
        backend.clone(),
        scope.clone(),
        DayBoundary { utc_offset_seconds: 0, day_start_seconds: 0 },
    );
    let key = teloxide_storage::v2::ScopedKey::new(scope, "author:1").unwrap();
    let start = std::time::Instant::now();
    for i in 1..=10_000_u64 {
        store
            .ingest_message(&MessageEvent {
                source_id: format!("m{i:010}"),
                author_id: 1,
                unix_seconds: 0,
                eligible: true,
            })
            .await
            .unwrap();
        if [1, 10, 100, 1000, 10_000].contains(&i) {
            let actual = KvStorage::get(&*backend, &key).await.unwrap().unwrap().len() as u64;
            assert_eq!(actual, single_author_value_bytes(i));
            println!("measured n={i} bytes={actual} elapsed_ms={}", start.elapsed().as_millis());
        }
    }
    for n in [10_000, 100_000, 1_000_000] {
        let amount: u64 = (1..=n).map(single_author_value_bytes).sum();
        println!(
            "single-author projection model n={n} last_record_bytes={} \
             cumulative_value_bytes={amount}",
            single_author_value_bytes(n)
        );
    }
}
