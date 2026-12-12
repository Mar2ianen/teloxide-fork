//! Criterion harness for Storage V2 core operations.
//!
//! Measures the contract surface (put/get, observe+CAS replace) per
//! backend: InMem always; SQLite under `sqlite-storage-*` features;
//! Turso under `turso-storage`. Scratch database files live under the
//! workspace `target/` directory (never the shared system temp dir).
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

fn scratch_path(name: &str) -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/bench-v2-",);
    let path = format!("{path}{name}.db");
    let _ = std::fs::remove_file(&path);
    path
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

    let path = scratch_path("sqlite");
    let storage = runtime().block_on(async { SqliteKvStorage::open(&path).await.unwrap() });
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
    let _ = std::fs::remove_file(&path);
}

#[cfg(not(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls")))]
fn bench_sqlite(_c: &mut Criterion) {}

#[cfg(feature = "turso-storage")]
fn bench_turso(c: &mut Criterion) {
    use teloxide_storage::TursoKvStorage;

    let path = scratch_path("turso");
    let storage = runtime().block_on(async { TursoKvStorage::open(&path).await.unwrap() });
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
    let _ = std::fs::remove_file(&path);
}

#[cfg(not(feature = "turso-storage"))]
fn bench_turso(_c: &mut Criterion) {}

fn v2_ops(c: &mut Criterion) {
    bench_inmem(c);
    bench_sqlite(c);
    bench_turso(c);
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
