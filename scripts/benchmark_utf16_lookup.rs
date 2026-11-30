#[path = "../crates/teloxide-core/src/types/utf16_offset.rs"]
mod utf16_offset;

use std::{
    hint::black_box,
    time::{Duration, Instant},
};

const QUERY_COUNT: usize = 256;
const ITERATIONS: usize = 1 << 20;
const SAMPLES: usize = 11;
const TABLE_SIZES: [usize; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 32, 128, 512, 2048, 8192];

// Exact copy of the production helper from the parent commit, retained as a
// benchmark baseline.
fn previous_production_lookup(boundaries: &[(usize, usize)], utf16: usize) -> Option<usize> {
    let (mut low, mut high) = (0, boundaries.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let (boundary, byte) = boundaries[middle];
        if boundary < utf16 {
            low = middle + 1;
        } else if boundary > utf16 {
            high = middle;
        } else {
            return Some(byte);
        }
    }
    None
}

// Lookup used by origin/next before the checked offset-map helper was added.
fn legacy_binary_search_lookup(boundaries: &[(usize, usize)], utf16: usize) -> Option<usize> {
    boundaries.binary_search_by_key(&utf16, |&(unit, _)| unit).ok().map(|index| boundaries[index].1)
}

type Lookup = fn(&[(usize, usize)], usize) -> Option<usize>;

fn measure(lookup: Lookup, boundaries: &[(usize, usize)], queries: &[usize]) -> Duration {
    let repetitions = ITERATIONS / queries.len();
    let mut checksum = 0usize;
    let lookup = black_box(lookup);
    let start = Instant::now();
    for _ in 0..repetitions {
        for &query in queries {
            checksum = checksum.wrapping_add(
                black_box(lookup(black_box(boundaries), black_box(query))).unwrap_or(usize::MAX),
            );
        }
    }
    black_box(checksum);
    start.elapsed()
}

fn median(mut durations: Vec<Duration>) -> Duration {
    durations.sort_unstable();
    durations[durations.len() / 2]
}

fn hit_queries(table_size: usize) -> Vec<usize> {
    (0..QUERY_COUNT)
        .map(|i| {
            let sample = i * (table_size - 1) / (QUERY_COUNT - 1);
            sample * 2
        })
        .collect()
}

fn mixed_queries(table_size: usize) -> Vec<usize> {
    (0..QUERY_COUNT)
        .map(|i| {
            let sample = (i / 2) * (table_size - 1) / (QUERY_COUNT / 2 - 1);
            sample * 2 + i % 2
        })
        .collect()
}

fn nanos_per_lookup(duration: Duration) -> f64 {
    duration.as_nanos() as f64 / ITERATIONS as f64
}

fn run_profile(name: &str, query_factory: fn(usize) -> Vec<usize>, expected_hits: usize) {
    println!("\nprofile={name}");
    println!("table_entries,production_ns,parent_ns,legacy_ns,parent_ratio,legacy_ratio");

    for table_size in TABLE_SIZES {
        let boundaries = (0..table_size).map(|i| (i * 2, i * 4)).collect::<Vec<_>>();
        let queries = query_factory(table_size);
        let hit_count = queries
            .iter()
            .filter(|&&query| previous_production_lookup(&boundaries, query).is_some())
            .count();
        assert_eq!(hit_count, expected_hits);
        for &query in &queries {
            assert_eq!(
                utf16_offset::byte_offset_in(&boundaries, query),
                previous_production_lookup(&boundaries, query)
            );
            assert_eq!(
                utf16_offset::byte_offset_in(&boundaries, query),
                legacy_binary_search_lookup(&boundaries, query)
            );
        }

        let mut production = Vec::with_capacity(SAMPLES);
        let mut parent = Vec::with_capacity(SAMPLES);
        let mut legacy = Vec::with_capacity(SAMPLES);
        black_box(measure(utf16_offset::byte_offset_in, &boundaries, &queries));
        black_box(measure(previous_production_lookup, &boundaries, &queries));
        black_box(measure(legacy_binary_search_lookup, &boundaries, &queries));
        for sample in 0..SAMPLES {
            let (production_duration, parent_duration, legacy_duration) = match sample % 3 {
                0 => (
                    measure(utf16_offset::byte_offset_in, &boundaries, &queries),
                    measure(previous_production_lookup, &boundaries, &queries),
                    measure(legacy_binary_search_lookup, &boundaries, &queries),
                ),
                1 => {
                    let parent = measure(previous_production_lookup, &boundaries, &queries);
                    let legacy = measure(legacy_binary_search_lookup, &boundaries, &queries);
                    let production = measure(utf16_offset::byte_offset_in, &boundaries, &queries);
                    (production, parent, legacy)
                }
                _ => {
                    let legacy = measure(legacy_binary_search_lookup, &boundaries, &queries);
                    let production = measure(utf16_offset::byte_offset_in, &boundaries, &queries);
                    let parent = measure(previous_production_lookup, &boundaries, &queries);
                    (production, parent, legacy)
                }
            };
            production.push(production_duration);
            parent.push(parent_duration);
            legacy.push(legacy_duration);
        }

        let production_ns = nanos_per_lookup(median(production));
        let parent_ns = nanos_per_lookup(median(parent));
        let legacy_ns = nanos_per_lookup(median(legacy));
        println!(
            "{table_size},{production_ns:.3},{parent_ns:.3},{legacy_ns:.3},{:.3},{:.3}",
            production_ns / parent_ns,
            production_ns / legacy_ns
        );
    }
}

fn main() {
    println!(
        "UTF-16 lookup benchmark: {ITERATIONS} lookups per sample, {SAMPLES} samples; current \
         production helper vs parent helper and origin/next binary_search_by_key"
    );
    run_profile("valid-boundary hits", hit_queries, QUERY_COUNT);
    run_profile("50% valid hits, 50% in-between misses", mixed_queries, QUERY_COUNT / 2);
}
