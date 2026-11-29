#[path = "support/utf16_entity_workloads.rs"]
mod workloads;

use std::hint::black_box;

use teloxide_core::types::MessageEntity;

const ITERATIONS: usize = 50_000;
const SAMPLES: usize = 9;

type Parse = fn(&str, &[MessageEntity]) -> usize;

fn measure(parse: Parse, text: &str, entities: &[MessageEntity]) -> f64 {
    let parse = black_box(parse);
    let start = std::time::Instant::now();
    let mut checksum = 0usize;
    for _ in 0..ITERATIONS {
        checksum = checksum.wrapping_add(black_box(parse(black_box(text), black_box(entities))));
    }
    black_box(checksum);
    start.elapsed().as_nanos() as f64 / ITERATIONS as f64
}

fn run_workload(workload: &workloads::Workload) {
    workloads::verify_equal(workload);
    let (mapped, discarded) = workloads::mapped_entity_counts(workload);
    let scalars = workload.text.chars().count();

    // Warm both implementations outside the paired samples.
    black_box(workloads::current_parse_checksum(&workload.text, &workload.entities));
    black_box(workloads::legacy_parse_checksum(&workload.text, &workload.entities));

    for sample in 0..SAMPLES {
        let (current_first, current_ns, legacy_ns) = if sample % 2 == 0 {
            (
                true,
                measure(workloads::current_parse_checksum, &workload.text, &workload.entities),
                measure(workloads::legacy_parse_checksum, &workload.text, &workload.entities),
            )
        } else {
            let legacy =
                measure(workloads::legacy_parse_checksum, &workload.text, &workload.entities);
            let current =
                measure(workloads::current_parse_checksum, &workload.text, &workload.entities);
            (false, current, legacy)
        };
        println!(
            "{},{},{},{},{},{},{},{},{current_ns:.2},{legacy_ns:.2},{:.6}",
            workload.name,
            workload.text.len(),
            scalars,
            workload.entities.len(),
            mapped,
            discarded,
            sample + 1,
            current_first,
            current_ns / legacy_ns,
        );
    }
}

fn main() {
    println!(
        "workload,text_bytes,scalars,entities,mapped,discarded,sample,current_first,current_ns,\
         legacy_ns,paired_ratio"
    );
    for workload in workloads::workloads() {
        run_workload(&workload);
    }
    eprintln!(
        "baseline={} iterations_per_sample={ITERATIONS} paired_samples={SAMPLES}",
        workloads::LEGACY_BASE_SHA
    );
}
