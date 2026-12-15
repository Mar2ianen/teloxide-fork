use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Instant,
};

use teloxide_core::types::InputMessageContent;

const DEFAULT_ITERATIONS: usize = 200;
const SAMPLES: usize = 9;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the requested layout is forwarded unchanged to `System`.
        let pointer = unsafe { System.alloc(layout) };
        record(layout.size(), !pointer.is_null());
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the requested layout is forwarded unchanged to `System`.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        record(layout.size(), !pointer.is_null());
        pointer
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the pointer and old layout are forwarded to `System`.
        let result = unsafe { System.realloc(pointer, layout, new_size) };
        record(new_size, !result.is_null());
        result
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the pointer and layout came from this allocator.
        unsafe { System.dealloc(pointer, layout) };
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn record(bytes: usize, succeeded: bool) {
    if succeeded && COUNTING.load(Ordering::Relaxed) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

fn depth_wire(depth: usize) -> String {
    let mut wire = String::from(r#"{"rich_message":{"blocks":["#);
    for _ in 0..depth {
        wire.push_str(r#"{"type":"details","summary":"s","blocks":["#);
    }
    wire.push_str(r#"{"type":"paragraph","text":"leaf"}"#);
    for _ in 0..depth {
        wire.push_str("]}");
    }
    wire.push_str("]}}");
    wire
}

fn breadth_wire(count: usize) -> String {
    let mut wire = String::from(r#"{"rich_message":{"blocks":["#);
    for index in 0..count {
        if index != 0 {
            wire.push(',');
        }
        wire.push_str(r#"{"type":"paragraph","text":"x"}"#);
    }
    wire.push_str("]}}");
    wire
}

fn decode(wire: &str) {
    let parsed = serde_json::from_str::<InputMessageContent>(black_box(wire))
        .expect("benchmark input must decode");
    let InputMessageContent::Rich(parsed) = parsed else {
        panic!("benchmark input must decode as rich content");
    };
    black_box(parsed.rich_message.blocks_ref().map(<[_]>::len));
}

fn measure(wire: &str, iterations: usize) -> f64 {
    decode(wire);
    let start = Instant::now();
    for _ in 0..iterations {
        decode(wire);
    }
    start.elapsed().as_nanos() as f64 / iterations as f64
}

fn allocations(wire: &str) -> (usize, usize) {
    decode(wire);
    ALLOCATIONS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::SeqCst);
    decode(wire);
    COUNTING.store(false, Ordering::SeqCst);
    (ALLOCATIONS.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed))
}

fn run(shape: &str, size: usize, wire: &str, iterations: usize) {
    let mut timings = Vec::with_capacity(SAMPLES);
    for sample in 1..=SAMPLES {
        let nanoseconds = measure(wire, iterations);
        timings.push(nanoseconds);
        println!("{shape},{size},{},{sample},{nanoseconds:.2}", wire.len());
    }
    timings.sort_by(f64::total_cmp);
    let p50 = timings[SAMPLES / 2];
    let p95 = timings[SAMPLES - 1];
    let (allocations, bytes) = allocations(wire);
    eprintln!(
        "{shape},{size},{},p50-p95,{p50:.2}-{p95:.2},allocations={allocations},bytes={bytes}",
        wire.len()
    );
}

fn main() {
    let iterations =
        std::env::var("TELOXIDE_RICH_BENCH_ITERATIONS").map_or(DEFAULT_ITERATIONS, |value| {
            let count = value.parse::<usize>().expect("positive iteration count");
            assert!(count > 0, "positive iteration count");
            count
        });
    println!("shape,size,wire_bytes,sample,ns_per_decode");
    eprintln!("iterations_per_sample={iterations} samples={SAMPLES} p95=nearest-rank");
    // Two JSON nesting levels per `details` object keep every case below
    // serde_json's default recursion limit of 128.
    for depth in [8, 16, 32, 48, 60] {
        let wire = depth_wire(depth);
        run("depth", depth, &wire, iterations);
    }
    for count in [128, 256, 512, 1024, 2048, 4096] {
        let wire = breadth_wire(count);
        run("breadth", count, &wire, iterations);
    }
}
