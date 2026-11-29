use std::ops::Range;

use teloxide_core::types::{
    CustomEmojiId, MessageEntity, MessageEntityKind, MessageEntityRef, User, UserId,
};

pub const LEGACY_BASE_SHA: &str = "b7bbee0b40f23767ef5ed61891d77b0f97f03009";

pub struct Workload {
    pub name: &'static str,
    pub text: String,
    pub entities: Vec<MessageEntity>,
}

pub struct LegacyEntityRef<'a> {
    pub message: &'a str,
    pub range: Range<usize>,
    pub kind: &'a MessageEntityKind,
}

/// Reproduces `MessageEntityRef::parse` at LEGACY_BASE_SHA.
pub fn legacy_parse<'a>(text: &'a str, entities: &'a [MessageEntity]) -> Vec<LegacyEntityRef<'a>> {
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

#[inline(never)]
pub fn current_parse_checksum(text: &str, entities: &[MessageEntity]) -> usize {
    MessageEntityRef::parse(text, entities).iter().fold(1, |hash, entity| {
        hash.wrapping_mul(31)
            .wrapping_add(entity.start())
            .wrapping_mul(31)
            .wrapping_add(entity.end())
            .wrapping_add(entity.message_text().len())
            .wrapping_add(entity.kind() as *const MessageEntityKind as usize)
    })
}

#[inline(never)]
pub fn legacy_parse_checksum(text: &str, entities: &[MessageEntity]) -> usize {
    legacy_parse(text, entities).iter().fold(1, |hash, entity| {
        hash.wrapping_mul(31)
            .wrapping_add(entity.range.start)
            .wrapping_mul(31)
            .wrapping_add(entity.range.end)
            .wrapping_add(entity.message.len())
            .wrapping_add(entity.kind as *const MessageEntityKind as usize)
    })
}

fn kind(index: usize) -> MessageEntityKind {
    match index % 11 {
        0 => MessageEntityKind::Bold,
        1 => MessageEntityKind::Italic,
        2 => MessageEntityKind::Underline,
        3 => MessageEntityKind::Strikethrough,
        4 => MessageEntityKind::Spoiler,
        5 => MessageEntityKind::Code,
        6 => MessageEntityKind::Pre { language: Some("rust".to_owned()) },
        7 => MessageEntityKind::TextLink {
            url: "https://example.com/utf16".parse().expect("static URL is valid"),
        },
        8 => MessageEntityKind::TextMention {
            user: User {
                id: UserId(42),
                is_bot: false,
                first_name: "benchmark".to_owned(),
                last_name: Some("payload".to_owned()),
                username: Some("utf16_benchmark".to_owned()),
                language_code: Some("en".to_owned()),
                is_premium: false,
                added_to_attachment_menu: false,
            },
        },
        9 => MessageEntityKind::CustomEmoji {
            custom_emoji_id: CustomEmojiId("benchmark-emoji".to_owned()),
        },
        _ => MessageEntityKind::DateTime {
            unix_time: Some(1_700_000_000),
            date_time_format: Some("r".to_owned()),
        },
    }
}

fn utf16_boundaries(text: &str) -> Vec<usize> {
    let mut boundaries = Vec::with_capacity(text.chars().count() + 1);
    let mut offset = 0;
    boundaries.push(offset);
    for character in text.chars() {
        offset += character.len_utf16();
        boundaries.push(offset);
    }
    boundaries
}

fn valid_entities(text: &str, count: usize, dense: bool) -> Vec<MessageEntity> {
    let boundaries = utf16_boundaries(text);
    let scalar_count = boundaries.len() - 1;
    if scalar_count == 0 || count == 0 {
        return Vec::new();
    }
    let span = if dense { 1 } else { (scalar_count / count.max(1)).clamp(1, 16) };
    let last_start = scalar_count - span;
    (0..count)
        .map(|index| {
            let start_scalar = if dense {
                index % scalar_count
            } else if count == 1 {
                last_start / 2
            } else {
                index * last_start / (count - 1)
            };
            let offset = boundaries[start_scalar];
            let end = boundaries[start_scalar + span];
            MessageEntity::new(kind(index), offset, end - offset)
        })
        .collect()
}

fn invalid_entities(text: &str, count: usize) -> Vec<MessageEntity> {
    let total = text.encode_utf16().count();
    (0..count)
        .map(|index| match index % 3 {
            0 => MessageEntity::new(kind(index), total + 1, 1),
            1 => MessageEntity::new(kind(index), usize::MAX, 1),
            _ => MessageEntity::new(kind(index), total, 1),
        })
        .collect()
}

fn mixed_entities(text: &str, count: usize) -> Vec<MessageEntity> {
    let mut entities = valid_entities(text, count, false);
    for index in (3..entities.len()).step_by(4) {
        let total = text.encode_utf16().count();
        entities[index] = MessageEntity::new(kind(index), total + 1, 1);
    }
    entities
}

fn overlap_and_duplicate_entities(text: &str) -> Vec<MessageEntity> {
    let boundaries = utf16_boundaries(text);
    let total = *boundaries.last().expect("text has an end boundary");
    if total == 0 {
        return Vec::new();
    }
    let middle = boundaries[boundaries.len() / 2];
    let mut entities = vec![
        MessageEntity::new(kind(0), 0, total),
        MessageEntity::new(kind(1), middle, total - middle),
        MessageEntity::new(kind(2), 0, middle),
        MessageEntity::new(kind(3), 0, total),
    ];
    entities.extend(valid_entities(text, 20, true));
    entities.reverse();
    entities
}

fn text_with_scalar(count: usize, scalar: char) -> String {
    std::iter::repeat_n(scalar, count).collect()
}

fn make(name: &'static str, text: String, entities: Vec<MessageEntity>) -> Workload {
    Workload { name, text, entities }
}

pub fn workloads() -> Vec<Workload> {
    let mut workloads = Vec::new();
    workloads.push(make("empty-zero", String::new(), Vec::new()));

    let threshold_texts = [
        ("bytes-1-ascii", "a".to_owned()),
        ("bytes-2-accent", "é".to_owned()),
        ("bytes-63-mixed", format!("{}é", "a".repeat(61))),
        ("bytes-64-emoji", format!("{}😀", "a".repeat(60))),
        ("bytes-65-emoji", format!("{}😀a", "a".repeat(60))),
    ];
    for (name, text) in threshold_texts {
        workloads.push(make(name, text.clone(), valid_entities(&text, 1, true)));
    }

    let scripts =
        [("ascii", 'a'), ("cyrillic", 'ж'), ("hebrew", 'א'), ("cjk", '中'), ("emoji-4byte", '🦀')];
    for (name, scalar) in scripts {
        let short = text_with_scalar(64, scalar);
        workloads.push(make(
            match name {
                "ascii" => "short-ascii-one",
                "cyrillic" => "short-cyrillic-one",
                "hebrew" => "short-hebrew-one",
                "cjk" => "short-cjk-one",
                _ => "short-emoji-one",
            },
            short.clone(),
            valid_entities(&short, 1, false),
        ));

        let long = text_with_scalar(2_048, scalar);
        workloads.push(make(
            match name {
                "ascii" => "long-ascii-sparse",
                "cyrillic" => "long-cyrillic-sparse",
                "hebrew" => "long-hebrew-sparse",
                "cjk" => "long-cjk-sparse",
                _ => "long-emoji-sparse",
            },
            long.clone(),
            valid_entities(&long, 32, false),
        ));
    }

    let dense_text = text_with_scalar(256, 'a');
    workloads.push(make(
        "short-dense-valid-256",
        dense_text.clone(),
        valid_entities(&dense_text, 256, true),
    ));
    let long_text = text_with_scalar(2_048, 'a');
    workloads.push(make(
        "long-dense-valid-256",
        long_text.clone(),
        valid_entities(&long_text, 256, true),
    ));
    workloads.push(make(
        "long-sparse-valid-64",
        long_text.clone(),
        valid_entities(&long_text, 64, false),
    ));
    workloads.push(make("long-invalid-64", long_text.clone(), invalid_entities(&long_text, 64)));
    workloads.push(make(
        "long-mixed-valid-invalid-128",
        long_text.clone(),
        mixed_entities(&long_text, 128),
    ));
    workloads.push(make(
        "long-payload-kinds-55",
        long_text.clone(),
        valid_entities(&long_text, 55, false),
    ));

    let complex_text = text_with_scalar(256, '😀');
    workloads.push(make(
        "emoji-dense-crossing-duplicates",
        complex_text.clone(),
        overlap_and_duplicate_entities(&complex_text),
    ));
    workloads.push(make(
        "emoji-surrogate-invalid-mixed",
        complex_text.clone(),
        mixed_entities(&complex_text, 128)
            .into_iter()
            .chain([MessageEntity::new(kind(0), 1, 1)])
            .collect(),
    ));

    workloads
}

pub fn verify_equal(workload: &Workload) {
    let current = MessageEntityRef::parse(&workload.text, &workload.entities);
    let legacy = legacy_parse(&workload.text, &workload.entities);
    assert_eq!(current.len(), legacy.len(), "mapped entity count differs for {}", workload.name);
    for (index, (current, legacy)) in current.iter().zip(&legacy).enumerate() {
        assert_eq!(
            current.range(),
            legacy.range,
            "mapped range differs for {} entity {index}",
            workload.name
        );
        assert_eq!(
            current.kind(),
            legacy.kind,
            "entity payload differs for {} entity {index}",
            workload.name
        );
        assert_eq!(current.message_text(), legacy.message);
        assert_eq!(current.text(), &legacy.message[legacy.range.clone()]);
    }
}

pub fn mapped_entity_counts(workload: &Workload) -> (usize, usize) {
    let mapped = legacy_parse(&workload.text, &workload.entities).len();
    (mapped, workload.entities.len() - mapped)
}
