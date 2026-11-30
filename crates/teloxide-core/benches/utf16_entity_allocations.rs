#[path = "support/utf16_entity_workloads.rs"]
mod workloads;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

use teloxide_core::types::MessageEntity;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

// This executable measures allocation behavior only; the timing executable
// uses the system allocator directly and never enables this instrumentation.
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

type Parse = fn(&str, &[MessageEntity]) -> usize;

fn allocations(parse: Parse, text: &str, entities: &[MessageEntity]) -> (usize, usize) {
    black_box(parse(text, entities));
    ALLOCATIONS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::SeqCst);
    let checksum = parse(black_box(text), black_box(entities));
    COUNTING.store(false, Ordering::SeqCst);
    black_box(checksum);
    (ALLOCATIONS.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed))
}

fn main() {
    println!(
        "workload,text_bytes,scalars,entities,mapped,discarded,current_allocs,current_bytes,\
         legacy_allocs,legacy_bytes"
    );
    for workload in workloads::workloads() {
        workloads::verify_equal(&workload);
        let (mapped, discarded) = workloads::mapped_entity_counts(&workload);
        let current =
            allocations(workloads::current_parse_checksum, &workload.text, &workload.entities);
        let legacy =
            allocations(workloads::legacy_parse_checksum, &workload.text, &workload.entities);
        println!(
            "{},{},{},{},{},{},{},{},{},{}",
            workload.name,
            workload.text.len(),
            workload.text.chars().count(),
            workload.entities.len(),
            mapped,
            discarded,
            current.0,
            current.1,
            legacy.0,
            legacy.1,
        );
    }
    eprintln!("allocation baseline={}", workloads::LEGACY_BASE_SHA);
}
