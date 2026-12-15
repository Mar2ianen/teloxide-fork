//! GOAL #394 closure measurements: `claim_due` cost as a function of
//! retained terminal history, driven through the public `OutboxStore`
//! API of `InMemoryOutboxStore` (no production internals copied here).
//!
//! Reproduce (candidate, this tree):
//! `cargo bench -p teloxide-core --bench outbox_claim_index`
//! Baseline: run the same file at the pre-index parent of the indexed
//! claim implementation (see the #394 report for the exact rev).
//!
//! Phases:
//! - `empty_poll`: no due records; repeated `claim_due(limit=5)`.
//! - `claim5`: 5 due records claimed once per freshly seeded store.
//! - `claim1000`: 1000 due records claimed with limit 1000, per store.
//! - `ordering` (invariant, not a timing): due records seeded with distinct
//!   `available_at` in shuffled insertion order must be claimed in
//!   `(available_at, id)` order across successive calls.
//! - `inspected` empty poll: expiry-sweep and ready-scan paths with
//!   claimed-not-completed and/or pending-not-due records retained, versus
//!   completed-retained history (proxy, see below).
//! - `expiry_only`: `claim_due(limit=1)` at a `now` after every seeded lease
//!   has expired, as a function of the expired-claimed count. Fresh store per
//!   rep (the first timed call sweeps all expired leases, so the work cannot be
//!   repeated on one store).
//! - `claim_grid`: due {0,5,1000} x limit {1,5,1000} x payload {16B,4KiB,64KiB}
//!   at 100,000 retained completed records, fresh store per rep plus one
//!   discarded warm-up rep. Retained history is seeded with 16B payloads and
//!   only the due records carry the grid payload: 100,000 x 64KiB of retained
//!   payloads would be ~6.4GiB per rep, which measures allocator/RAM pressure
//!   rather than claim behaviour.
//! - `concurrent`: multi-thread runtime, 1/4/16 workers concurrently looping
//!   `claim_due(limit=5)` for a fixed total number of calls (12,000 calls /
//!   60,000 records), at retained completed history 0 vs 100,000. Reports total
//!   claims/sec and per-call latency.
//!
//! Proxy honesty: there is no direct lock-hold instrumentation here.
//! The `concurrent` phase's per-call latency under contention (vs the
//! 1-worker uncontended baseline, and 100k retained vs 0 retained) is
//! a *proxy* for lock queueing plus work done inside the lock: a
//! contended caller waits for every preceding claim's critical
//! section, so growing latency with retained history would indicate
//! lock-held work scaling with retained records. Direct lock-hold
//! timing (e.g. an instrumented store) is still NOT measured.
//! Likewise `empty_poll`/`inspected` are proxies for records
//! inspected per claim: they show the observable cost of the expiry
//! sweep's first-entry check and the ready index's first-entry check,
//! not an instrumented count of inspected records.
//! Seeding itself is batched (claim in batches of 1000, then
//! complete) but never timed; the resulting store shape (records,
//! ready/expiring indexes) is the same as one-by-one seeding.
//!
//! Measured 2026-12-15 on AMD Ryzen AI 9 H 365, rustc 1.96.0-nightly
//! (repo-pinned toolchain), `--release`, median of reps as printed:
//!
//! | phase | retained | base (pre-index) | candidate (indexed) |
//! |---|---|---|---|
//! | empty_poll 16B | 0 | 121 ns | 80 ns |
//! | empty_poll 16B | 1,000 | 2,625 ns | 80 ns |
//! | empty_poll 16B | 100,000 | 220,403 ns | 80 ns |
//! | empty_poll 4KiB | 100,000 | 344,476 ns | 60 ns |
//! | claim5 | 100,000 | 347,201 ns | 1,543 ns |
//! | claim1000 | 0 | 226,345 ns | 91,291 ns |
//! | claim1000 | 100,000 | 775,525 ns | 111,289 ns |
//!
//! Extended phases (candidate only), from the run that last updated
//! this header: overall wall 41.6s, loadavg at start
//! `27.91 25.74 14.49` / end `25.04 25.26 14.86` on a 20-core box
//! (heavy co-tenant load; absolute values are inflated vs the quieter
//! legacy table above, comparisons within this run are the signal).
//! The bench also prints loadavg at start/end on every run.
//!
//! `concurrent` (16B payload, 12,000 calls of limit 5 = 60,000 claims
//! per row; latency is per claim_due call):
//!
//! | workers | retained | claims/sec | median | p95 |
//! |---|---|---|---|---|
//! | 1 | 0 | 1,380,475 | 3,386 ns | 5,300 ns |
//! | 4 | 0 | 1,594,041 | 2,866 ns | 23,995 ns |
//! | 16 | 0 | 1,205,324 | 3,587 ns | 183,915 ns |
//! | 1 | 100,000 | 1,252,068 | 3,627 ns | 5,179 ns |
//! | 4 | 100,000 | 920,480 | 5,461 ns | 41,548 ns |
//! | 16 | 100,000 | 1,020,534 | 4,218 ns | 139,642 ns |
//!
//! Median latency is roughly flat in workers and retained history;
//! the p95 tail grows with worker count (queueing for the store
//! lock), and 100k retained costs a modest throughput/p95 penalty,
//! not a scan-proportional one. This is the lock-hold *proxy*:
//! direct lock-hold instrumentation is still NOT measured.
//!
//! `inspected` empty poll (16B, 200 reps, median):
//!
//! | variant | retained records | median |
//! |---|---|---|
//! | completed_100k | 100,000 completed | 80 ns |
//! | claimed_100k | 100,000 claimed-not-completed | 150 ns |
//! | future_100k | 100,000 pending-not-due | 131 ns |
//! | claimed_100k_plus_future_100k | 100,000 + 100,000 | 120 ns |
//!
//! Non-empty expiring/ready indexes cost the same order of
//! nanoseconds as completed-retained history (BTree first-entry
//! checks), vs 220,403 ns pre-index in the legacy table.
//!
//! `expiry_only` (limit=1 at a `now` past all seeded leases):
//!
//! | expired claimed | reps | median |
//! |---|---|---|
//! | 0 | 20 | 80 ns |
//! | 1,000 | 10 | 193,253 ns |
//! | 10,000 | 5 | 4,125,557 ns |
//! | 100,000 | 3 | 44,086,222 ns |
//!
//! Sweep cost scales with the *expired* count (~0.2-0.4 us/record
//! under the load above: each expired record moves expiring->ready),
//! not with total retained history.
//!
//! `claim_grid` medians (ns), 100,000 retained completed (16B);
//! rows = due, columns = limit 1 / 5 / 1000. 3 timed reps per cell
//! (+1 discarded warm-up), fresh store per rep:
//!
//! | payload | due=0 | due=5 | due=1000 |
//! |---|---|---|---|
//! | 16B, limit 1 | 671 | 1,062 | 712 |
//! | 16B, limit 5 | 511 | 1,683 | 2,124 |
//! | 16B, limit 1000 | 431 | 1,783 | 243,978 |
//! | 4KiB, limit 1 | 330 | 1,603 | 2,084 |
//! | 4KiB, limit 5 | 431 | 3,146 | 6,182 |
//! | 4KiB, limit 1000 | 571 | 3,667 | 1,819,072 |
//! | 64KiB, limit 1 | 421 | 14,376 | 44,954 |
//! | 64KiB, limit 5 | 391 | 29,255 | 113,362 |
//! | 64KiB, limit 1000 | 421 | 38,963 | 24,061,697 |
//!
//! Cost scales with records actually claimed, min(due, limit), and
//! their payload bytes (payload copies out of the lock-held state);
//! with due=0 the limit does not matter. Full per-cell p95/max values
//! are printed by the bench (`claim_grid` rows).
//!
//! Ordering invariant: PASS (100 records, shuffled distinct
//! `available_at`, claimed in `(available_at, id)` order in batches
//! of 30; the bench panics on any mismatch).
//!
//! Baseline built by copying this file into a detached worktree at
//! `45c00326b^` (parent of the indexed-claim commit) with a temporary
//! `[[bench]]` entry; candidate at `origin/next` b977bf7c9 + this file.
//! Empty-poll allocations: 1 alloc / 64 B per claim on both.
//!
//! Allocation counts come from the counting allocator below and are
//! measured separately from timing (counting disabled while timing).

use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    num::{NonZeroU32, NonZeroUsize},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant, SystemTime},
};

use teloxide_core::outbound::{
    InMemoryOutboxStore, NewOutboxRequest, OutboundClass, OutboundMetadata, OutboundPriority,
    OutboundScope, OutboxEnqueueResult, OutboxStore, OutboxWorkerId,
};

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

fn record(bytes: usize, succeeded: bool) {
    if succeeded && COUNTING.load(Ordering::Relaxed) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        record(layout.size(), !pointer.is_null());
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        record(layout.size(), !pointer.is_null());
        pointer
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let result = unsafe { System.realloc(pointer, layout, new_size) };
        record(new_size, !result.is_null());
        result
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn now() -> SystemTime {
    // Real clock: lease currency is checked against SystemTime::now()
    // inside the store, so a fixed past instant would look expired.
    SystemTime::now()
}

fn metadata() -> OutboundMetadata {
    OutboundMetadata {
        scope: OutboundScope::Global,
        class: OutboundClass::new(1),
        priority: OutboundPriority::NORMAL,
        weight: NonZeroU32::new(1).unwrap(),
    }
}

fn request_at(key: String, payload_len: usize, available_at: SystemTime) -> NewOutboxRequest {
    NewOutboxRequest::new(key, vec![7_u8; payload_len], metadata())
        .with_available_at(available_at)
        .with_max_attempts(NonZeroU32::new(3).unwrap())
}

fn request(key: String, payload_len: usize) -> NewOutboxRequest {
    request_at(key, payload_len, SystemTime::UNIX_EPOCH)
}

fn worker() -> OutboxWorkerId {
    OutboxWorkerId::new(1)
}

fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .unwrap_or_else(|_| "unavailable".to_owned())
        .trim()
        .to_owned()
}

/// Seed `count` completed (retained terminal) records. Batched
/// claim+complete; seeding is never timed.
async fn seed_completed(store: &InMemoryOutboxStore, count: usize, payload_len: usize) {
    for i in 0..count {
        store.enqueue(request(format!("done-{i}"), payload_len)).await.unwrap();
    }
    let mut remaining = count;
    while remaining > 0 {
        let batch = remaining.min(1000);
        let claimed = store
            .claim_due(worker(), now(), Duration::from_secs(60), NonZeroUsize::new(batch).unwrap())
            .await
            .unwrap();
        assert_eq!(claimed.len(), batch);
        for record in claimed {
            store.complete(record.id, record.lease, now()).await.unwrap();
        }
        remaining -= batch;
    }
}

async fn seed_due(store: &InMemoryOutboxStore, count: usize, payload_len: usize, prefix: &str) {
    for i in 0..count {
        store.enqueue(request(format!("{prefix}-{i}"), payload_len)).await.unwrap();
    }
}

/// Seed `count` records and claim them (all at `seed_now` with
/// `lease_for`), leaving them claimed-not-completed in the store.
async fn seed_claimed(
    store: &InMemoryOutboxStore,
    count: usize,
    payload_len: usize,
    prefix: &str,
    seed_now: SystemTime,
    lease_for: Duration,
) {
    seed_due(store, count, payload_len, prefix).await;
    let mut remaining = count;
    while remaining > 0 {
        let batch = remaining.min(1000);
        let claimed = store
            .claim_due(worker(), seed_now, lease_for, NonZeroUsize::new(batch).unwrap())
            .await
            .unwrap();
        assert_eq!(claimed.len(), batch);
        black_box(claimed);
        remaining -= batch;
    }
}

async fn seed_future(
    store: &InMemoryOutboxStore,
    count: usize,
    payload_len: usize,
    prefix: &str,
    available_at: SystemTime,
) {
    for i in 0..count {
        store
            .enqueue(request_at(format!("{prefix}-{i}"), payload_len, available_at))
            .await
            .unwrap();
    }
}

fn median_and_p95(mut samples: Vec<u128>) -> (u128, u128) {
    // NOTE: for the small-rep phases (claim5/claim1000) the returned
    // second value is effectively the sample max; treat it as such.
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    let p95 = samples[((samples.len() as f64 * 0.95) as usize).min(samples.len() - 1)];
    (median, p95)
}

async fn empty_poll_samples(store: &InMemoryOutboxStore, reps: usize) -> Vec<u128> {
    for _ in 0..10 {
        let claimed = store
            .claim_due(worker(), now(), Duration::from_secs(60), NonZeroUsize::new(5).unwrap())
            .await
            .unwrap();
        assert!(claimed.is_empty());
    }
    let mut samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let started = Instant::now();
        let claimed = store
            .claim_due(worker(), now(), Duration::from_secs(60), NonZeroUsize::new(5).unwrap())
            .await
            .unwrap();
        samples.push(started.elapsed().as_nanos());
        assert!(claimed.is_empty());
    }
    samples
}

fn measure_empty_poll(
    runtime: &tokio::runtime::Runtime,
    retained: usize,
    payload_len: usize,
) -> Vec<u128> {
    runtime.block_on(async {
        let store = InMemoryOutboxStore::new();
        seed_completed(&store, retained, payload_len).await;
        empty_poll_samples(&store, 200).await
    })
}

fn measure_claim(
    runtime: &tokio::runtime::Runtime,
    retained: usize,
    payload_len: usize,
    due: usize,
    limit: usize,
    reps: usize,
) -> Vec<u128> {
    runtime.block_on(async {
        let mut samples = Vec::with_capacity(reps);
        // One discarded warm-up rep (fresh store, same shape) so the
        // first timed rep is not paying cold-code/allocator costs.
        for rep in 0..=reps {
            let store = InMemoryOutboxStore::new();
            seed_completed(&store, retained, payload_len).await;
            seed_due(&store, due, payload_len, "due").await;
            let started = Instant::now();
            let claimed = store
                .claim_due(
                    worker(),
                    now(),
                    Duration::from_secs(60),
                    NonZeroUsize::new(limit).unwrap(),
                )
                .await
                .unwrap();
            if rep > 0 {
                samples.push(started.elapsed().as_nanos());
            }
            assert_eq!(claimed.len(), due.min(limit));
            black_box(claimed);
        }
        samples
    })
}

/// Independent grid: 100k retained completed history (16B payloads),
/// due records carry the grid payload. Fresh store per rep plus one
/// discarded warm-up rep, 3 timed reps.
fn measure_claim_grid(
    runtime: &tokio::runtime::Runtime,
    due: usize,
    limit: usize,
    payload_len: usize,
) -> Vec<u128> {
    runtime.block_on(async {
        let mut samples = Vec::with_capacity(3);
        for rep in 0..=3 {
            let store = InMemoryOutboxStore::new();
            seed_completed(&store, 100_000, 16).await;
            seed_due(&store, due, payload_len, "grid").await;
            let started = Instant::now();
            let claimed = store
                .claim_due(
                    worker(),
                    now(),
                    Duration::from_secs(60),
                    NonZeroUsize::new(limit).unwrap(),
                )
                .await
                .unwrap();
            if rep > 0 {
                samples.push(started.elapsed().as_nanos());
            }
            assert_eq!(claimed.len(), due.min(limit));
            black_box(claimed);
        }
        samples
    })
}

fn measure_expiry_only(
    runtime: &tokio::runtime::Runtime,
    expired: usize,
    reps: usize,
) -> Vec<u128> {
    runtime.block_on(async {
        let mut samples = Vec::with_capacity(reps);
        for rep in 0..=reps {
            let store = InMemoryOutboxStore::new();
            let seed_now = now();
            if expired > 0 {
                // Tiny lease, all batches claimed at the same
                // `seed_now`, so leases expire at seed_now + 1ms.
                seed_claimed(&store, expired, 16, "expired", seed_now, Duration::from_millis(1))
                    .await;
            }
            // Later `now`: every seeded lease is expired. limit=1 so
            // after the sweep only one record is actually claimed.
            let later = seed_now + Duration::from_secs(10);
            let started = Instant::now();
            let claimed = store
                .claim_due(worker(), later, Duration::from_secs(60), NonZeroUsize::new(1).unwrap())
                .await
                .unwrap();
            if rep > 0 {
                samples.push(started.elapsed().as_nanos());
            }
            assert_eq!(claimed.len(), usize::from(expired > 0));
            black_box(claimed);
        }
        samples
    })
}

struct ConcurrentResult {
    total_claims: usize,
    total_calls: usize,
    wall: Duration,
    samples: Vec<u128>,
}

fn measure_concurrent(workers: usize, retained: usize) -> ConcurrentResult {
    const TOTAL_CALLS: usize = 12_000;
    const LIMIT: usize = 5;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = InMemoryOutboxStore::new();
        seed_completed(&store, retained, 16).await;
        seed_due(&store, TOTAL_CALLS * LIMIT, 16, "conc").await;
        let calls_per_worker = TOTAL_CALLS / workers;
        assert_eq!(calls_per_worker * workers, TOTAL_CALLS);
        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(workers));
        let started = Instant::now();
        let mut handles = Vec::with_capacity(workers);
        for idx in 0..workers {
            let store = store.clone();
            let barrier = barrier.clone();
            handles.push(tokio::spawn(async move {
                barrier.wait().await;
                let mut samples = Vec::with_capacity(calls_per_worker);
                let mut total = 0_usize;
                for _ in 0..calls_per_worker {
                    let call_started = Instant::now();
                    let claimed = store
                        .claim_due(
                            OutboxWorkerId::new(idx as u64 + 1),
                            now(),
                            Duration::from_secs(60),
                            NonZeroUsize::new(LIMIT).unwrap(),
                        )
                        .await
                        .unwrap();
                    samples.push(call_started.elapsed().as_nanos());
                    total += claimed.len();
                    black_box(claimed);
                }
                (samples, total)
            }));
        }
        let mut samples = Vec::with_capacity(TOTAL_CALLS);
        let mut total_claims = 0_usize;
        for handle in handles {
            let (mut worker_samples, worker_total) = handle.await.unwrap();
            samples.append(&mut worker_samples);
            total_claims += worker_total;
        }
        let wall = started.elapsed();
        assert_eq!(total_claims, TOTAL_CALLS * LIMIT);
        assert_eq!(samples.len(), TOTAL_CALLS);
        ConcurrentResult { total_claims, total_calls: TOTAL_CALLS, wall, samples }
    })
}

/// Ordering invariant: claimed ids must come back in
/// `(available_at, id)` order, across successive `claim_due` calls.
fn check_ordering(runtime: &tokio::runtime::Runtime) {
    runtime.block_on(async {
        let store = InMemoryOutboxStore::new();
        let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let n = 100_usize;
        let mut expected: Vec<(SystemTime, teloxide_core::outbound::OutboxId)> =
            Vec::with_capacity(n);
        // Shuffled insertion: stride 37 is coprime with 100, so the
        // offsets are a permutation of 0..100 inserted out of order.
        for step in 0..n {
            let offset = (step * 37) % n;
            let available_at = base + Duration::from_secs(offset as u64);
            let inserted =
                store.enqueue(request_at(format!("ord-{offset}"), 16, available_at)).await.unwrap();
            let id = match inserted {
                OutboxEnqueueResult::Inserted(id) => id,
                OutboxEnqueueResult::Existing(_) => panic!("unique key expected"),
            };
            expected.push((available_at, id));
        }
        expected.sort_unstable();
        let claim_now = base + Duration::from_secs(200);
        let mut got = Vec::with_capacity(n);
        while got.len() < n {
            let batch = (n - got.len()).min(30);
            let claimed = store
                .claim_due(
                    worker(),
                    claim_now,
                    Duration::from_secs(60),
                    NonZeroUsize::new(batch).unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(claimed.len(), batch);
            for record in &claimed {
                got.push(record.id);
            }
            let available: Vec<SystemTime> =
                claimed.iter().map(|record| record.available_at).collect();
            assert!(available.windows(2).all(|pair| pair[0] <= pair[1]));
        }
        let expected_ids: Vec<_> = expected.iter().map(|&(_, id)| id).collect();
        assert_eq!(got, expected_ids, "claims must follow available_at order");
        println!("ordering_assertion,n={n},result=PASS");
    });
}

/// Returns ((claimed, future, completed) retained counts, samples).
fn measure_inspected(
    runtime: &tokio::runtime::Runtime,
    variant: &str,
) -> ((usize, usize, usize), Vec<u128>) {
    let counts = match variant {
        "completed_100k" => (0, 0, 100_000),
        "claimed_100k" => (100_000, 0, 0),
        "future_100k" => (0, 100_000, 0),
        _ => (100_000, 100_000, 0),
    };
    let samples = runtime.block_on(async {
        let store = InMemoryOutboxStore::new();
        if counts.2 > 0 {
            seed_completed(&store, counts.2, 16).await;
        }
        if counts.0 > 0 {
            seed_claimed(&store, counts.0, 16, "claimed", now(), Duration::from_secs(60)).await;
        }
        if counts.1 > 0 {
            seed_future(&store, counts.1, 16, "future", now() + Duration::from_secs(3600)).await;
        }
        empty_poll_samples(&store, 200).await
    });
    (counts, samples)
}

async fn measure_allocations_empty_poll(store: &InMemoryOutboxStore) -> (usize, usize) {
    // One warm call, then count a single claim.
    let _ = store
        .claim_due(worker(), now(), Duration::from_secs(60), NonZeroUsize::new(5).unwrap())
        .await
        .unwrap();
    ALLOCATIONS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::SeqCst);
    let claimed = store
        .claim_due(worker(), now(), Duration::from_secs(60), NonZeroUsize::new(5).unwrap())
        .await
        .unwrap();
    COUNTING.store(false, Ordering::SeqCst);
    black_box(claimed);
    (ALLOCATIONS.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed))
}

fn main() {
    let overall_started = Instant::now();
    println!("# loadavg_before={loadavg}", loadavg = loadavg());
    println!("# os={} arch={}", std::env::consts::OS, std::env::consts::ARCH);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();

    check_ordering(&runtime);

    println!(
        "phase,retained_completed,payload_bytes,due,reps,median_ns,p95_or_max_ns,allocs,bytes"
    );
    for payload_len in [16_usize, 4096] {
        for retained in [0_usize, 1_000, 100_000] {
            let samples = measure_empty_poll(&runtime, retained, payload_len);
            let (median, p95) = median_and_p95(samples);
            let store = InMemoryOutboxStore::new();
            let (allocs, bytes) = runtime.block_on(async {
                seed_completed(&store, retained, payload_len).await;
                measure_allocations_empty_poll(&store).await
            });
            println!("empty_poll,{retained},{payload_len},0,200,{median},{p95},{allocs},{bytes}");
        }
    }
    for retained in [0_usize, 100_000] {
        let samples = measure_claim(&runtime, retained, 16, 5, 5, 20);
        let (median, p95) = median_and_p95(samples);
        println!("claim5,{retained},16,5,20,{median},{p95},-,-");
    }
    for retained in [0_usize, 100_000] {
        let samples = measure_claim(&runtime, retained, 16, 1_000, 1_000, 5);
        let (median, p95) = median_and_p95(samples);
        println!("claim1000,{retained},16,1000,5,{median},{p95},-,-");
    }

    // Inspected-records proxy: empty poll with non-empty expiring /
    // ready indexes vs completed-retained history. All payloads 16B.
    println!(
        "phase,variant,claimed_retained,future_retained,completed_retained,reps,median_ns,p95_ns"
    );
    for variant in
        ["completed_100k", "claimed_100k", "future_100k", "claimed_100k_plus_future_100k"]
    {
        let ((claimed_retained, future_retained, completed_retained), samples) =
            measure_inspected(&runtime, variant);
        let (median, p95) = median_and_p95(samples);
        println!(
            "inspected,{variant},{claimed_retained},{future_retained},{completed_retained},200,\
             {median},{p95}"
        );
    }

    // Expiry-only sweep at a later `now`, limit=1 claim.
    println!("phase,expired_claimed,reps,median_ns,p95_or_max_ns");
    for (expired, reps) in [(0_usize, 20_usize), (1_000, 10), (10_000, 5), (100_000, 3)] {
        let samples = measure_expiry_only(&runtime, expired, reps);
        let (median, p95) = median_and_p95(samples);
        println!("expiry_only,{expired},{reps},{median},{p95}");
    }

    // Independent variation grid at 100k retained completed (16B).
    println!("phase,retained_completed,payload_bytes,due,limit,reps,median_ns,p95_or_max_ns");
    for payload_len in [16_usize, 4096, 65_536] {
        for due in [0_usize, 5, 1_000] {
            for limit in [1_usize, 5, 1_000] {
                let samples = measure_claim_grid(&runtime, due, limit, payload_len);
                let (median, p95) = median_and_p95(samples);
                println!("claim_grid,100000,{payload_len},{due},{limit},3,{median},{p95}");
            }
        }
    }

    // Concurrent clients vs uncontended; retained-history contrast is
    // the lock-hold proxy (no direct lock-hold instrumentation).
    println!(
        "phase,workers,retained_completed,payload_bytes,total_calls,total_claims,wall_ms,\
         claims_per_sec,median_ns,p95_ns"
    );
    for retained in [0_usize, 100_000] {
        for workers in [1_usize, 4, 16] {
            let result = measure_concurrent(workers, retained);
            let (median, p95) = median_and_p95(result.samples);
            let claims_per_sec =
                result.total_claims as f64 / result.wall.as_secs_f64().max(f64::MIN_POSITIVE);
            println!(
                "concurrent,{workers},{retained},16,{},{},{},{claims_per_sec:.0},{median},{p95}",
                result.total_calls,
                result.total_claims,
                result.wall.as_millis(),
            );
        }
    }

    println!("# loadavg_after={loadavg}", loadavg = loadavg());
    println!("# overall_wall_ms={}", overall_started.elapsed().as_millis());
}
