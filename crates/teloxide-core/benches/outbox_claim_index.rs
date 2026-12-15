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
//!
//! Measured 2026-12-15 on AMD Ryzen AI 9 H 365, rustc 1.96.0-nightly
//! (repo-pinned toolchain), `--release`, median of reps as printed:
//!
//! | phase | retained | base (pre-index) | candidate (indexed) |
//! |---|---|---|
//! | empty_poll 16B | 0 | 121 ns | 80 ns |
//! | empty_poll 16B | 1,000 | 2,625 ns | 80 ns |
//! | empty_poll 16B | 100,000 | 220,403 ns | 80 ns |
//! | empty_poll 4KiB | 100,000 | 344,476 ns | 60 ns |
//! | claim5 | 100,000 | 347,201 ns | 1,543 ns |
//! | claim1000 | 0 | 226,345 ns | 91,291 ns |
//! | claim1000 | 100,000 | 775,525 ns | 111,289 ns |
//!
//! Baseline built by copying this file into a detached worktree at
//! `45c00326b^` (parent of the indexed-claim commit) with a temporary
//! `[[bench]]` entry; candidate at `origin/next` b977bf7c9 + this file.
//! Empty-poll allocations: 1 alloc / 64 B per claim on both.
//! Not measured: lock hold time under concurrent clients (single
//! current-thread runtime here), expiry-sweep-only cost.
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

fn request(key: String, payload_len: usize) -> NewOutboxRequest {
    NewOutboxRequest::new(key, vec![7_u8; payload_len], metadata())
        .with_available_at(SystemTime::UNIX_EPOCH)
        .with_max_attempts(NonZeroU32::new(3).unwrap())
}

fn worker() -> OutboxWorkerId {
    OutboxWorkerId::new(1)
}

async fn seed_completed(store: &InMemoryOutboxStore, count: usize, payload_len: usize) {
    for i in 0..count {
        let inserted = store.enqueue(request(format!("done-{i}"), payload_len)).await.unwrap();
        let id = match inserted {
            OutboxEnqueueResult::Inserted(id) => id,
            OutboxEnqueueResult::Existing(_) => panic!("unique key expected"),
        };
        let claimed = store
            .claim_due(worker(), now(), Duration::from_secs(60), NonZeroUsize::new(1).unwrap())
            .await
            .unwrap();
        assert_eq!(claimed.len(), 1);
        assert_eq!(claimed[0].id, id);
        store.complete(id, claimed[0].lease, now()).await.unwrap();
    }
}

async fn seed_due(store: &InMemoryOutboxStore, count: usize, payload_len: usize, prefix: &str) {
    for i in 0..count {
        store.enqueue(request(format!("{prefix}-{i}"), payload_len)).await.unwrap();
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

fn measure_empty_poll(
    runtime: &tokio::runtime::Runtime,
    retained: usize,
    payload_len: usize,
) -> Vec<u128> {
    runtime.block_on(async {
        let store = InMemoryOutboxStore::new();
        seed_completed(&store, retained, payload_len).await;
        // Warm-up.
        for _ in 0..10 {
            let _ = store
                .claim_due(worker(), now(), Duration::from_secs(60), NonZeroUsize::new(5).unwrap())
                .await
                .unwrap();
        }
        let mut samples = Vec::with_capacity(200);
        for _ in 0..200 {
            let started = Instant::now();
            let claimed = store
                .claim_due(worker(), now(), Duration::from_secs(60), NonZeroUsize::new(5).unwrap())
                .await
                .unwrap();
            samples.push(started.elapsed().as_nanos());
            assert!(claimed.is_empty());
        }
        samples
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
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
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
}
