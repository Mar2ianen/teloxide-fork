use std::{
    hint::black_box,
    ops::Range,
    time::{Duration, Instant},
};

use teloxide_core::types::{MessageEntity, MessageEntityKind, MessageEntityRef};

const ITERATIONS: usize = 50_000;
const SAMPLES: usize = 9;

struct LegacyEntityRef<'a> {
    message: &'a str,
    range: Range<usize>,
    kind: &'a MessageEntityKind,
}

// Reproduces the pre-offset-map parser from origin/next for valid ranges.
fn legacy_parse<'a>(text: &'a str, entities: &'a [MessageEntity]) -> Vec<LegacyEntityRef<'a>> {
    let mut boundaries = Vec::new();
    let (mut len_utf8, mut len_utf16) = (0, 0);
    for character in text.chars() {
        boundaries.push((len_utf16, len_utf8));
        len_utf8 += character.len_utf8();
        len_utf16 += character.len_utf16();
    }
    boundaries.push((len_utf16, len_utf8));

    let to_utf8 = |offset: usize| {
        boundaries
            .binary_search_by_key(&offset, |&(unit, _)| unit)
            .ok()
            .map(|index| boundaries[index].1)
    };

    entities
        .iter()
        .filter_map(|entity| {
            let end_utf16 = entity.offset.checked_add(entity.length)?;
            let start = to_utf8(entity.offset)?;
            let end = to_utf8(end_utf16)?;
            if start > end {
                return None;
            }
            Some(LegacyEntityRef { message: text, range: start..end, kind: &entity.kind })
        })
        .collect()
}

fn checksum(
    hash: usize,
    start: usize,
    end: usize,
    message_len: usize,
    kind: &MessageEntityKind,
) -> usize {
    hash.wrapping_mul(31)
        .wrapping_add(start)
        .wrapping_mul(31)
        .wrapping_add(end)
        .wrapping_add(message_len)
        .wrapping_add(kind as *const MessageEntityKind as usize)
}

#[inline(never)]
fn current_parse_checksum(text: &str, entities: &[MessageEntity]) -> usize {
    MessageEntityRef::parse(text, entities).iter().fold(1, |hash, entity| {
        checksum(hash, entity.start(), entity.end(), entity.message_text().len(), entity.kind())
    })
}

#[inline(never)]
fn legacy_parse_checksum(text: &str, entities: &[MessageEntity]) -> usize {
    legacy_parse(text, entities).iter().fold(1, |hash, entity| {
        checksum(hash, entity.range.start, entity.range.end, entity.message.len(), entity.kind)
    })
}

type Parse = for<'a> fn(&'a str, &'a [MessageEntity]) -> usize;

fn measure(parse: Parse, text: &str, entities: &[MessageEntity]) -> Duration {
    let parse = black_box(parse);
    let start = Instant::now();
    let mut checksum = 0usize;
    for _ in 0..ITERATIONS {
        checksum = checksum.wrapping_add(black_box(parse(black_box(text), black_box(entities))));
    }
    black_box(checksum);
    start.elapsed()
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn text_with_scalars(count: usize) -> String {
    (0..count)
        .map(|index| match index % 12 {
            0 => '🦀',
            5 => 'é',
            _ => 'a',
        })
        .collect()
}

fn emoji_text(count: usize) -> String {
    std::iter::repeat_n('🦀', count).collect()
}

fn entities_for(text: &str, count: usize) -> Vec<MessageEntity> {
    let mut utf16_boundaries = text
        .chars()
        .scan(0, |utf16, character| {
            let current = *utf16;
            *utf16 += character.len_utf16();
            Some(current)
        })
        .collect::<Vec<_>>();
    utf16_boundaries.push(text.encode_utf16().count());

    let scalar_count = utf16_boundaries.len() - 1;
    let entity_span = (scalar_count / (count * 2)).clamp(1, 16);
    let max_start = scalar_count - entity_span;
    (0..count)
        .map(|index| {
            let start_scalar =
                if count == 1 { max_start / 2 } else { index * max_start / (count - 1) };
            let start = utf16_boundaries[start_scalar];
            let end = utf16_boundaries[start_scalar + entity_span];
            MessageEntity::new(MessageEntityKind::Bold, start, end - start)
        })
        .collect()
}

fn verify_equal(text: &str, entities: &[MessageEntity]) {
    let current = MessageEntityRef::parse(text, entities)
        .iter()
        .map(|entity| entity.range())
        .collect::<Vec<_>>();
    let legacy =
        legacy_parse(text, entities).into_iter().map(|entity| entity.range).collect::<Vec<_>>();
    assert_eq!(current, legacy);
}

fn run_workload(label: &str, scalar_count: usize, entity_count: usize) {
    let text = text_with_scalars(scalar_count);
    run_workload_with_text(label, &text, entity_count);
}

fn run_workload_with_text(label: &str, text: &str, entity_count: usize) {
    let entities = entities_for(text, entity_count);
    verify_equal(text, &entities);
    let scalar_count = text.chars().count();

    let mut current_samples = Vec::with_capacity(SAMPLES);
    let mut legacy_samples = Vec::with_capacity(SAMPLES);
    black_box(measure(current_parse_checksum, text, &entities));
    black_box(measure(legacy_parse_checksum, text, &entities));
    for sample in 0..SAMPLES {
        let (current, legacy) = if sample % 2 == 0 {
            (
                measure(current_parse_checksum, text, &entities),
                measure(legacy_parse_checksum, text, &entities),
            )
        } else {
            let legacy = measure(legacy_parse_checksum, text, &entities);
            let current = measure(current_parse_checksum, text, &entities);
            (current, legacy)
        };
        current_samples.push(current);
        legacy_samples.push(legacy);
    }

    let current_ns = median(current_samples).as_nanos() as f64 / ITERATIONS as f64;
    let legacy_ns = median(legacy_samples).as_nanos() as f64 / ITERATIONS as f64;
    println!(
        "{label},{scalar_count},{entity_count},{current_ns:.2},{legacy_ns:.2},{:.3}",
        current_ns / legacy_ns
    );
}

fn main() {
    println!(
        "UTF-16 entity parse benchmark: {ITERATIONS} parses/sample, {SAMPLES} paired samples; \
         public production parser vs pre-offset-map parser"
    );
    println!("workload,scalars,entities,current_ns,legacy_ns,ratio");
    run_workload("tiny-one", 1, 1);
    run_workload("tiny-seven", 7, 3);
    run_workload("short-message", 32, 4);
    run_workload("typical-message", 128, 5);
    run_workload("caption", 256, 5);
    run_workload("long-message", 1024, 10);
    run_workload_with_text("emoji-short", &emoji_text(7), 3);
    run_workload_with_text("emoji-long", &emoji_text(1024), 10);
}
