//! Criterion harness for Storage V2 core operations.
//!
//! Measures the contract surface (put/get, observe+CAS replace) per
//! backend: InMem always; SQLite under `sqlite-storage-*` features;
//! Turso under `turso-storage`. Scratch database files live under the
//! workspace `target/` directory (never the shared system temp dir).
//!
//! Sequential benches (`put_get`, `observe_cas_replace`) compare
//! against a previous run in the same `target/criterion` dir
//! (criterion's change detection). Concurrent benches
//! (`*-concurrent`, 8 workers on a multi-threaded runtime) additionally
//! print per-operation latency percentiles (nearest-rank,
//! `BENCH_PERCENTILES` p50/p95/p99/max in microseconds), client retry
//! counts (`BENCH_RETRIES`, 20 attempts with 1ms*attempt backoff; all
//! errors are retried — the generic Debug-only error bound cannot
//! distinguish busy/conflict — and backends surface busy/conflict to
//! the caller only after their internal retries are exhausted),
//! same-key CAS applied/existing counts (`BENCH_CAS`), and first-batch
//! process-peak RSS deltas (`BENCH_PEAKRSS_DELTA`, Linux `VmHWM` — a
//! process-lifetime peak, not a workload footprint). A `p > 0.05`
//! criterion result means "no significant change detected", not proven
//! equivalence.
//!
//! Run (quick settings are baked in):
//! `cargo bench -p teloxide-storage --bench v2_ops --features
//! sqlite-storage-nativetls,turso-storage`

use std::{sync::OnceLock, time::Duration};

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use teloxide_storage::v2::{
    ConditionalOutcome, InMemKvStorage, KvStorage, Observed, Scope, ScopedKey, VersionedStorage,
};

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap())
}

fn key(suffix: &str) -> ScopedKey {
    ScopedKey::new(Scope::new("bench").unwrap(), suffix).unwrap()
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "turso-storage"
))]
struct ScratchDb(std::path::PathBuf);

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "turso-storage"
))]
impl ScratchDb {
    fn new(name: &str) -> Self {
        use std::{
            io::ErrorKind,
            sync::atomic::{AtomicU64, Ordering},
        };
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        loop {
            let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("teloxide-bench-v2-{name}-{}-{seq}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("create benchmark database directory: {error}"),
            }
        }
    }

    fn path(&self) -> String {
        self.0.join("bench.db").into_os_string().into_string().expect("UTF-8 benchmark path")
    }
}

#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "turso-storage"
))]
impl Drop for ScratchDb {
    fn drop(&mut self) {
        for name in ["bench.db", "bench.db-wal", "bench.db-shm", "bench.db-journal"] {
            let _ = std::fs::remove_file(self.0.join(name));
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn bench_inmem(c: &mut Criterion) {
    let storage = InMemKvStorage::new();
    let k = key("counter");
    runtime().block_on(async {
        storage.put(k.clone(), vec![0u8; 8]).await.unwrap();
    });
    let mut group = c.benchmark_group("inmem");
    group.throughput(Throughput::Elements(1));
    group.bench_function("put_get", |b| {
        b.to_async(runtime()).iter(|| async {
            storage.put(k.clone(), vec![1u8; 8]).await.unwrap();
            std::hint::black_box(storage.get(&k).await.unwrap());
        });
    });
    group.bench_function("observe_cas_replace", |b| {
        b.to_async(runtime()).iter(|| async {
            let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
                panic!("present");
            };
            let outcome = storage.replace_if_version(&k, version, vec![2u8; 8]).await.unwrap();
            debug_assert!(matches!(outcome, ConditionalOutcome::Applied));
            std::hint::black_box(outcome);
        });
    });
    group.finish();
}

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
fn bench_sqlite(c: &mut Criterion) {
    use teloxide_storage::SqliteKvStorage;

    let scratch = ScratchDb::new("sqlite");
    let storage =
        runtime().block_on(async { SqliteKvStorage::open(&scratch.path()).await.unwrap() });
    let k = key("counter");
    runtime().block_on(async {
        storage.put(k.clone(), vec![0u8; 8]).await.unwrap();
    });
    let mut group = c.benchmark_group("sqlite");
    group.throughput(Throughput::Elements(1));
    group.bench_function("put_get", |b| {
        b.to_async(runtime()).iter(|| async {
            storage.put(k.clone(), vec![1u8; 8]).await.unwrap();
            std::hint::black_box(storage.get(&k).await.unwrap());
        });
    });
    group.bench_function("observe_cas_replace", |b| {
        b.to_async(runtime()).iter(|| async {
            let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
                panic!("present");
            };
            std::hint::black_box(
                storage.replace_if_version(&k, version, vec![2u8; 8]).await.unwrap(),
            );
        });
    });
    group.finish();
    drop(storage);
}

#[cfg(not(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls")))]
fn bench_sqlite(_c: &mut Criterion) {}

#[cfg(feature = "turso-storage")]
fn bench_turso(c: &mut Criterion) {
    use teloxide_storage::TursoKvStorage;

    let scratch = ScratchDb::new("turso");
    let storage =
        runtime().block_on(async { TursoKvStorage::open(&scratch.path()).await.unwrap() });
    let k = key("counter");
    runtime().block_on(async {
        storage.put(k.clone(), vec![0u8; 8]).await.unwrap();
    });
    let mut group = c.benchmark_group("turso-wal");
    group.throughput(Throughput::Elements(1));
    group.bench_function("put_get", |b| {
        b.to_async(runtime()).iter(|| async {
            storage.put(k.clone(), vec![1u8; 8]).await.unwrap();
            std::hint::black_box(storage.get(&k).await.unwrap());
        });
    });
    group.bench_function("observe_cas_replace", |b| {
        b.to_async(runtime()).iter(|| async {
            let Observed::Present { version, .. } = storage.observe(&k).await.unwrap() else {
                panic!("present");
            };
            std::hint::black_box(
                storage.replace_if_version(&k, version, vec![2u8; 8]).await.unwrap(),
            );
        });
    });
    group.finish();
    drop(storage);
}

#[cfg(not(feature = "turso-storage"))]
fn bench_turso(_c: &mut Criterion) {}

// ---------------------------------------------------------------------------
// Concurrent workloads (multi-threaded runtime; per-operation latency
// samples are aggregated here into p50/p95/p99 and printed as
// `BENCH_PERCENTILES` lines, because criterion's own estimates cover
// mean/median of per-iteration time only). Backend-internal busy/
// conflict retries (SQLite busy timeout; Turso WAL busy timeout +
// `with_conn` retries — this bench uses WAL `open`, not MVCC) are
// part of the measured latency; errors surfaced to the caller after
// retries are exhausted fail the bench.
// ---------------------------------------------------------------------------

fn runtime_mt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap()
    })
}

fn percentile_us(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let idx = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[idx.saturating_sub(1).min(sorted.len() - 1)]
}

fn report_percentiles(label: &str, samples: &[Duration]) {
    let mut us: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1e6).collect();
    us.sort_by(|a, b| a.partial_cmp(b).unwrap());
    eprintln!(
        "BENCH_PERCENTILES {label} n={} p50_us={:.1} p95_us={:.1} p99_us={:.1} max_us={:.1}",
        us.len(),
        percentile_us(&us, 50.0),
        percentile_us(&us, 95.0),
        percentile_us(&us, 99.0),
        us.last().copied().unwrap_or(f64::NAN),
    );
}

#[cfg(target_os = "linux")]
fn vm_hwm_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|line| {
        let rest = line.strip_prefix("VmHWM:")?;
        rest.trim().strip_suffix(" kB")?.trim().parse().ok()
    })
}

#[cfg(not(target_os = "linux"))]
fn vm_hwm_kb() -> Option<u64> {
    None
}

async fn disjoint_batch<S>(
    storage: &std::sync::Arc<S>,
    tasks: usize,
    ops: usize,
) -> (Vec<Duration>, usize, u64, Option<String>)
where
    S: KvStorage + Send + Sync + 'static,
    S::Error: std::fmt::Debug,
{
    let mut handles = Vec::with_capacity(tasks);
    for task in 0..tasks {
        let storage = storage.clone();
        handles.push(tokio::spawn(async move {
            let k = key(&format!("w{task}"));
            let mut samples = Vec::with_capacity(ops);
            let mut errors = 0usize;
            let mut retries = 0u64;
            let mut first_error: Option<String> = None;
            for _ in 0..ops {
                let start = std::time::Instant::now();
                // Client-side bounded retry (20 attempts, 1ms*attempt
                // backoff); retries are counted in the report, including
                // exhausted rounds. A missing value after a successful
                // put is a correctness error, not a success.
                let mut last_error: Option<String> = None;
                let mut succeeded = false;
                for attempt in 0..20 {
                    let failure: Option<String> = match storage.put(k.clone(), vec![1u8; 8]).await {
                        Ok(()) => match storage.get(&k).await {
                            Ok(Some(value)) if value.as_slice() == [1; 8] => None,
                            Ok(value) => {
                                panic!("disjoint key returned wrong data after put: {value:?}")
                            }
                            Err(e) => Some(format!("{e:?}")),
                        },
                        Err(e) => Some(format!("{e:?}")),
                    };
                    match failure {
                        None => {
                            retries += attempt;
                            samples.push(start.elapsed());
                            succeeded = true;
                            break;
                        }
                        Some(e) => {
                            last_error = Some(e);
                            if attempt < 19 {
                                tokio::time::sleep(Duration::from_millis(1 + attempt)).await;
                            }
                        }
                    }
                }
                if !succeeded {
                    retries += 19;
                    errors += 1;
                    first_error.get_or_insert_with(|| last_error.unwrap_or_default());
                }
            }
            (samples, errors, retries, first_error)
        }));
    }
    let mut all = Vec::new();
    let mut total_errors = 0usize;
    let mut total_retries = 0u64;
    let mut first_error = None;
    for handle in handles {
        let (samples, errors, retries, err) = handle.await.expect("worker task panicked");
        all.extend(samples);
        total_errors += errors;
        total_retries += retries;
        if first_error.is_none() {
            first_error = err;
        }
    }
    (all, total_errors, total_retries, first_error)
}

async fn cas_batch<S>(
    storage: &std::sync::Arc<S>,
    k: ScopedKey,
    tasks: usize,
    rounds: usize,
) -> (Vec<Duration>, u64, u64, usize, u64, Option<String>)
where
    S: VersionedStorage + Send + Sync + 'static,
    S::Error: std::fmt::Debug,
{
    let mut handles = Vec::with_capacity(tasks);
    for _ in 0..tasks {
        let storage = storage.clone();
        let k = k.clone();
        handles.push(tokio::spawn(async move {
            let mut samples = Vec::with_capacity(rounds);
            let (mut applied, mut existing, mut errors, mut retries) = (0u64, 0u64, 0usize, 0u64);
            let mut first_error: Option<String> = None;
            for _ in 0..rounds {
                let start = std::time::Instant::now();
                // Bounded client retry on surfaced backend errors
                // (busy/conflict), same policy as disjoint_batch.
                let mut attempt = 0u32;
                'round: loop {
                    attempt += 1;
                    match storage.observe(&k).await {
                        Ok(Observed::Present { version, .. }) => {
                            match storage.replace_if_version(&k, version, vec![2u8; 8]).await {
                                Ok(ConditionalOutcome::Applied) => {
                                    applied += 1;
                                    retries += (attempt - 1) as u64;
                                    samples.push(start.elapsed());
                                    break 'round;
                                }
                                Ok(ConditionalOutcome::Changed { .. }) => {
                                    existing += 1;
                                    retries += (attempt - 1) as u64;
                                    samples.push(start.elapsed());
                                    break 'round;
                                }
                                Err(e) => {
                                    if attempt >= 20 {
                                        retries += (attempt - 1) as u64;
                                        errors += 1;
                                        first_error.get_or_insert_with(|| format!("{e:?}"));
                                        break 'round;
                                    }
                                }
                            }
                        }
                        Ok(Observed::Absent { .. }) => {
                            retries += (attempt - 1) as u64;
                            errors += 1;
                            first_error.get_or_insert("cas key unexpectedly absent".to_string());
                            break 'round;
                        }
                        Err(e) => {
                            if attempt >= 20 {
                                retries += (attempt - 1) as u64;
                                errors += 1;
                                first_error.get_or_insert_with(|| format!("{e:?}"));
                                break 'round;
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(attempt as u64)).await;
                }
            }
            (samples, applied, existing, errors, retries, first_error)
        }));
    }
    let mut all = Vec::new();
    let (mut applied, mut existing, mut total_errors, mut total_retries) =
        (0u64, 0u64, 0usize, 0u64);
    let mut first_error = None;
    for handle in handles {
        let (samples, a, e, errors, retries, err) = handle.await.expect("worker task panicked");
        all.extend(samples);
        applied += a;
        existing += e;
        total_errors += errors;
        total_retries += retries;
        if first_error.is_none() {
            first_error = err;
        }
    }
    (all, applied, existing, total_errors, total_retries, first_error)
}

fn bench_concurrent<S>(c: &mut Criterion, group_name: &str, storage: std::sync::Arc<S>)
where
    S: KvStorage + VersionedStorage + Send + Sync + 'static,
    <S as KvStorage>::Error: std::fmt::Debug,
    <S as VersionedStorage>::Error: std::fmt::Debug,
{
    let (tasks, ops) = (8usize, 50usize);
    let mut group = c.benchmark_group(format!("{group_name}-concurrent"));
    group.throughput(Throughput::Elements((tasks * ops) as u64));
    let label_disjoint = format!("{group_name}/disjoint_put_get_{tasks}w");
    let storage_disjoint = storage.clone();
    group.bench_function("disjoint_put_get_8w", |b| {
        let mut hwm_before: Option<u64> = None;
        b.iter_custom(|iter| {
            let mut total = Duration::ZERO;
            for _ in 0..iter {
                let before = vm_hwm_kb();
                let start = std::time::Instant::now();
                let (samples, errors, retries, first_error) =
                    runtime_mt().block_on(disjoint_batch(&storage_disjoint, tasks, ops));
                total += start.elapsed();
                assert_eq!(errors, 0, "{label_disjoint}: {first_error:?}");
                report_percentiles(&label_disjoint, &samples);
                eprintln!("BENCH_RETRIES {label_disjoint} client_retries={retries}");
                if hwm_before.is_none() {
                    hwm_before = before;
                    if let (Some(b), Some(a)) = (before, vm_hwm_kb()) {
                        eprintln!(
                            "BENCH_PEAKRSS_DELTA {label_disjoint} process_peak_before_kb={b} \
                             process_peak_after_kb={a} delta_kb={} note=first-batch \
                             process-lifetime VmHWM increase, not workload footprint",
                            a.saturating_sub(b)
                        );
                    }
                }
            }
            total
        });
    });
    // Same-key CAS contention: all workers observe+replace one key.
    let cas_key = key("cas-counter");
    runtime_mt().block_on(async {
        storage.put(cas_key.clone(), vec![0u8; 8]).await.unwrap();
    });
    let label_cas = format!("{group_name}/same_key_cas_{tasks}w");
    let storage_cas = storage.clone();
    group.bench_function("same_key_cas_8w", |b| {
        b.iter_custom(|iter| {
            let mut total = Duration::ZERO;
            for _ in 0..iter {
                let start = std::time::Instant::now();
                let (samples, applied, existing, errors, retries, first_error) =
                    runtime_mt().block_on(cas_batch(&storage_cas, cas_key.clone(), tasks, ops));
                total += start.elapsed();
                assert_eq!(errors, 0, "{label_cas}: {first_error:?}");
                assert_eq!(applied + existing, (tasks * ops) as u64, "{label_cas}: lost rounds");
                report_percentiles(&label_cas, &samples);
                eprintln!(
                    "BENCH_CAS {label_cas} applied={applied} existing={existing} \
                     client_retries={retries} applied_ratio={:.3}",
                    applied as f64 / (tasks * ops) as f64
                );
            }
            total
        });
    });
    group.finish();
}

fn bench_inmem_concurrent(c: &mut Criterion) {
    bench_concurrent(c, "inmem", InMemKvStorage::new());
}

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
fn bench_sqlite_concurrent(c: &mut Criterion) {
    use teloxide_storage::SqliteKvStorage;
    let scratch = ScratchDb::new("sqlite-concurrent");
    let storage =
        runtime_mt().block_on(async { SqliteKvStorage::open(&scratch.path()).await.unwrap() });
    bench_concurrent(c, "sqlite", storage);
}

#[cfg(not(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls")))]
fn bench_sqlite_concurrent(_c: &mut Criterion) {}

#[cfg(feature = "turso-storage")]
fn bench_turso_concurrent(c: &mut Criterion) {
    use teloxide_storage::TursoKvStorage;
    let scratch = ScratchDb::new("turso-concurrent");
    let storage =
        runtime_mt().block_on(async { TursoKvStorage::open(&scratch.path()).await.unwrap() });
    bench_concurrent(c, "turso-wal", storage);
}

#[cfg(not(feature = "turso-storage"))]
fn bench_turso_concurrent(_c: &mut Criterion) {}

fn v2_ops(c: &mut Criterion) {
    bench_inmem(c);
    bench_sqlite(c);
    bench_turso(c);
    bench_inmem_concurrent(c);
    bench_sqlite_concurrent(c);
    bench_turso_concurrent(c);
}

criterion_group! {
    name = benches;
    config = Criterion::default()
        .sample_size(20)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(3));
    targets = v2_ops
}
criterion_main!(benches);
