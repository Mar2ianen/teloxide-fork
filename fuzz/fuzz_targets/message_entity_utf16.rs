#![no_main]

use std::ops::Range;

use libfuzzer_sys::fuzz_target;
use teloxide_core::types::{
    CustomEmojiId, EntityParseError, EntityRangeError, MessageEntity, MessageEntityKind,
    MessageEntityRef, User, UserId,
};

fn oracle_boundaries(text: &str) -> Vec<(usize, usize)> {
    let mut boundaries = Vec::with_capacity(text.chars().count() + 1);
    let mut utf16 = 0;
    for (byte, character) in text.char_indices() {
        boundaries.push((utf16, byte));
        let mut encoded = [0; 2];
        utf16 += character.encode_utf16(&mut encoded).len();
    }
    boundaries.push((utf16, text.len()));
    boundaries
}

fn oracle_offset(boundaries: &[(usize, usize)], utf16: usize) -> Option<usize> {
    boundaries.iter().find(|(unit, _)| *unit == utf16).map(|(_, byte)| *byte)
}

fn oracle_lossy_range(
    boundaries: &[(usize, usize)],
    offset: usize,
    length: usize,
) -> Option<Range<usize>> {
    let end = offset.checked_add(length)?;
    if length == 0 {
        let byte = oracle_offset(boundaries, offset)?;
        Some(byte..byte)
    } else {
        Some(oracle_offset(boundaries, offset)?..oracle_offset(boundaries, end)?)
    }
}

fn oracle_checked_range(
    boundaries: &[(usize, usize)],
    offset: usize,
    length: usize,
) -> Result<Range<usize>, EntityRangeError> {
    if length == 0 {
        return Err(EntityRangeError::Empty);
    }
    let end = offset.checked_add(length).ok_or(EntityRangeError::Overflow)?;
    let start = oracle_offset(boundaries, offset).ok_or(EntityRangeError::InvalidBoundary)?;
    let end = oracle_offset(boundaries, end).ok_or(EntityRangeError::InvalidBoundary)?;
    Ok(start..end)
}

fn kind(tag: u8) -> MessageEntityKind {
    match tag % 9 {
        0 => MessageEntityKind::Bold,
        1 => MessageEntityKind::Italic,
        2 => MessageEntityKind::Code,
        3 => serde_json::from_str::<MessageEntityKind>(r#"{"type":"unknown"}"#).unwrap(),
        4 => MessageEntityKind::Pre { language: Some("rust".to_owned()) },
        5 => MessageEntityKind::TextLink {
            url: "https://example.com/fuzz".parse().expect("static URL is valid"),
        },
        6 => MessageEntityKind::TextMention {
            user: User {
                id: UserId(987_654_321),
                is_bot: false,
                first_name: "fuzz".to_owned(),
                last_name: Some("payload".to_owned()),
                username: Some("utf16_fuzz".to_owned()),
                language_code: Some("en".to_owned()),
                is_premium: true,
                added_to_attachment_menu: false,
            },
        },
        7 => MessageEntityKind::CustomEmoji {
            custom_emoji_id: CustomEmojiId("fuzz-emoji".to_owned()),
        },
        _ => MessageEntityKind::DateTime {
            unix_time: Some(-123_456),
            date_time_format: Some("r".to_owned()),
        },
    }
}

fn generated_valid_text(bytes: &[u8]) -> String {
    bytes
        .chunks(4)
        .map(|chunk| {
            let mut scalar_bytes = [0; 4];
            scalar_bytes[..chunk.len()].copy_from_slice(chunk);
            let scalar = u32::from_le_bytes(scalar_bytes) % 0x11_0000;
            char::from_u32(scalar).unwrap_or('\u{fffd}')
        })
        .collect()
}

fuzz_target!(|data: &[u8]| {
    let Some((&text_mode, data)) = data.split_first() else {
        let _ = MessageEntityRef::parse_lossy("", &[]);
        return;
    };
    let Some(seed_bytes) = data.get(..2) else {
        return;
    };
    let split_seed = u16::from_le_bytes([seed_bytes[0], seed_bytes[1]]);
    let payload = &data[2..];
    let text_len = usize::from(split_seed) % payload.len().saturating_add(1);
    let text_payload = &payload[..text_len];
    let text = if text_mode & 1 == 0 {
        String::from_utf8_lossy(text_payload).into_owned()
    } else {
        generated_valid_text(text_payload)
    };
    let entity_bytes = &payload[text_len..];
    let boundaries = oracle_boundaries(&text);
    let utf16_len = boundaries.last().expect("end boundary").0;

    let entities: Vec<_> = entity_bytes
        .chunks_exact(17)
        .map(|chunk| {
            let offset_seed = u64::from_le_bytes(chunk[..8].try_into().expect("8 bytes"));
            let length_seed = u64::from_le_bytes(chunk[8..16].try_into().expect("8 bytes"));
            let tag = chunk[16];
            let offset_seed = usize::try_from(offset_seed).unwrap_or(usize::MAX);
            let length_seed = usize::try_from(length_seed).unwrap_or(usize::MAX);
            // Offset and length modes are derived independently of the kind
            // selector, so one payload-bearing kind does not imply a range
            // category.
            let offset = match offset_seed % 8 {
                0..=3 => offset_seed % (utf16_len + 2),
                4 => usize::MAX,
                5 => usize::MAX - offset_seed % 4,
                _ => offset_seed,
            };
            let length = match length_seed % 8 {
                0 => 0,
                1..=4 => length_seed % (utf16_len + 2),
                5 => usize::MAX,
                6 => 1,
                _ => length_seed,
            };
            MessageEntity::new(kind(tag), offset, length)
        })
        .collect();

    let expected_lossy: Vec<_> = entities
        .iter()
        .filter_map(|entity| {
            oracle_lossy_range(&boundaries, entity.offset, entity.length)
                .map(|range| (range, &entity.kind))
        })
        .collect();
    let actual_lossy = MessageEntityRef::parse_lossy(&text, &entities);
    assert_eq!(actual_lossy.len(), expected_lossy.len());
    for (actual, (range, expected_kind)) in actual_lossy.iter().zip(expected_lossy) {
        assert_eq!(actual.start(), range.start);
        assert_eq!(actual.end(), range.end);
        assert_eq!(actual.kind(), expected_kind);
        assert_eq!(actual.text(), &text[range]);
    }
    assert_eq!(MessageEntityRef::parse(&text, &entities), actual_lossy);

    let expected_checked = entities
        .iter()
        .enumerate()
        .map(|(entity_index, entity)| {
            oracle_checked_range(&boundaries, entity.offset, entity.length)
                .map(|range| (range, &entity.kind))
                .map_err(|reason| EntityParseError { entity_index, reason })
        })
        .collect::<Result<Vec<_>, _>>();
    match (MessageEntityRef::parse_checked(&text, &entities), expected_checked) {
        (Ok(actual), Ok(expected)) => {
            assert_eq!(actual.len(), expected.len());
            for (actual, (range, expected_kind)) in actual.iter().zip(expected) {
                assert_eq!(actual.start(), range.start);
                assert_eq!(actual.end(), range.end);
                assert_eq!(actual.kind(), expected_kind);
                assert_eq!(actual.text(), &text[range]);
            }
        }
        (Err(actual), Err(expected)) => assert_eq!(actual, expected),
        (actual, expected) => panic!("checked parser mismatch: {actual:?} vs {expected:?}"),
    }
});
