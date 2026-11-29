use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
};

use proptest::{
    prelude::*,
    strategy::ValueTree,
    test_runner::{Config, RngSeed, TestRunner},
};
use serde_json::{json, Value};
use teloxide_core::types::{
    CustomEmojiId, EntityRangeError, MessageEntity, MessageEntityKind, MessageEntityRef, User,
    UserId, Utf16OffsetMap,
};

const EDGE_SCALARS: [u32; 9] =
    [0x007F, 0x0080, 0x07FF, 0x0800, 0xD7FF, 0xE000, 0xFFFF, 0x10000, 0x10FFFF];

struct DifferentialCase {
    request: Value,
    text: String,
    offsets: Vec<usize>,
    entities: Vec<MessageEntity>,
}

fn edge_scalar_text() -> String {
    EDGE_SCALARS
        .iter()
        .map(|scalar| char::from_u32(*scalar).expect("each listed value is a Unicode scalar"))
        .collect()
}

fn test_user() -> User {
    User {
        id: UserId(987_654_321),
        is_bot: false,
        first_name: "UTF-16 oracle".to_owned(),
        last_name: Some("payload".to_owned()),
        username: Some("utf16_oracle".to_owned()),
        language_code: Some("en".to_owned()),
        is_premium: true,
        added_to_attachment_menu: false,
    }
}

/// Kind generation is separate from range-coordinate generation so payload
/// variants are not coupled to offset or length choices.
fn kind_strategy() -> impl Strategy<Value = MessageEntityKind> {
    let text_link = MessageEntityKind::TextLink {
        url: "https://example.com/utf16".parse().expect("static URL is valid"),
    };
    let text_mention = MessageEntityKind::TextMention { user: test_user() };
    prop_oneof![
        Just(MessageEntityKind::Bold),
        Just(MessageEntityKind::Italic),
        Just(MessageEntityKind::Code),
        Just(MessageEntityKind::Unknown),
        Just(MessageEntityKind::Pre { language: Some("lean".to_owned()) }),
        Just(text_link),
        Just(text_mention),
        Just(MessageEntityKind::CustomEmoji {
            custom_emoji_id: CustomEmojiId("emoji-id-42".to_owned()),
        }),
        Just(MessageEntityKind::DateTime {
            unix_time: Some(-1_234_567),
            date_time_format: Some("r".to_owned()),
        }),
    ]
}

/// UTF-16 offsets favor boundaries and nearby invalid points, while injecting
/// integer-limit values independently of the length generator.
fn offset_strategy(total_units: usize) -> impl Strategy<Value = usize> {
    let nearby = 0..=total_units.saturating_add(1);
    prop_oneof![
        6 => nearby,
        1 => Just(usize::MAX),
        1 => Just(usize::MAX.saturating_sub(1)),
        1 => any::<u16>().prop_map(usize::from),
    ]
}

/// Length generation deliberately has its own distribution, including empty,
/// one-unit, nearby and overflow-producing lengths.
fn length_strategy(total_units: usize) -> impl Strategy<Value = usize> {
    let nearby = 0..=total_units.saturating_add(1);
    prop_oneof![
        5 => nearby,
        1 => Just(0),
        1 => Just(1),
        1 => Just(usize::MAX),
        1 => any::<u16>().prop_map(usize::from),
    ]
}

fn text_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => prop::collection::vec(any::<char>(), 1..64)
            .prop_map(|characters| characters.into_iter().collect()),
        1 => Just(edge_scalar_text()),
    ]
}

fn case_strategy() -> impl Strategy<Value = (String, Vec<MessageEntity>)> {
    text_strategy().prop_flat_map(|text| {
        let total_units = text.chars().map(char::len_utf16).sum::<usize>();
        prop::collection::vec(
            (kind_strategy(), offset_strategy(total_units), length_strategy(total_units)),
            0..20,
        )
        .prop_map(move |specs| {
            let entities = specs
                .into_iter()
                .map(|(kind, offset, length)| MessageEntity::new(kind, offset, length))
                .collect();
            (text.clone(), entities)
        })
    })
}

fn all_utf16_offsets(text: &str) -> Vec<usize> {
    let total = text.chars().map(char::len_utf16).sum::<usize>();
    (0..=total).chain([usize::MAX, usize::MAX.saturating_sub(1)]).collect()
}

fn valid_batch(text: &str) -> Vec<MessageEntity> {
    let mut entities = Vec::new();
    let mut offset = 0;
    let mut kinds = payload_kinds().into_iter().cycle();
    for character in text.chars() {
        let length = character.len_utf16();
        entities.push(MessageEntity::new(
            kinds.next().expect("cycled iterator is infinite"),
            offset,
            length,
        ));
        offset += length;
    }

    // Every payload-bearing kind is exercised in a guaranteed-success batch,
    // even for short generated messages.
    let first_length = text.chars().next().expect("generated text is non-empty").len_utf16();
    entities
        .extend(payload_kinds().into_iter().map(|kind| MessageEntity::new(kind, 0, first_length)));
    entities
}

fn payload_kinds() -> Vec<MessageEntityKind> {
    vec![
        MessageEntityKind::Pre { language: Some("rust".to_owned()) },
        MessageEntityKind::TextLink {
            url: "https://example.com/payload".parse().expect("static URL is valid"),
        },
        MessageEntityKind::TextMention { user: test_user() },
        MessageEntityKind::CustomEmoji {
            custom_emoji_id: CustomEmojiId("custom-emoji-99".to_owned()),
        },
        MessageEntityKind::DateTime {
            unix_time: Some(1_700_000_000),
            date_time_format: Some("D".to_owned()),
        },
    ]
}

fn malformed_batch(
    text: &str,
    invalid_index: usize,
    offset: usize,
    length: usize,
) -> Vec<MessageEntity> {
    let first_length = text.chars().next().expect("generated text is non-empty").len_utf16();
    let valid = MessageEntity::new(MessageEntityKind::Bold, 0, first_length);
    let invalid = MessageEntity::new(
        MessageEntityKind::TextLink {
            url: "https://example.com/invalid".parse().expect("static URL is valid"),
        },
        offset,
        length,
    );
    (0..5)
        .map(|index| if index == invalid_index { invalid.clone() } else { valid.clone() })
        .collect()
}

fn surrogate_split_entities(text: &str) -> Vec<MessageEntity> {
    let mut entities = Vec::new();
    let mut offset = 0;
    for character in text.chars() {
        if character.len_utf16() == 2 {
            // Exercise both endpoints at the interior of every surrogate pair.
            entities.push(MessageEntity::new(MessageEntityKind::Italic, offset + 1, 1));
            entities.push(MessageEntity::new(MessageEntityKind::Code, offset, 1));
        }
        offset += character.len_utf16();
    }
    entities
}

fn push_case(
    cases: &mut Vec<DifferentialCase>,
    text: &str,
    entities: Vec<MessageEntity>,
    include_all_offsets: bool,
) {
    let offsets = if include_all_offsets { all_utf16_offsets(text) } else { Vec::new() };
    let json_entities = entities
        .iter()
        .map(|entity| {
            json!({
                "kind": serde_json::to_value(&entity.kind).expect("entity kind serializes"),
                "offset": entity.offset,
                "length": entity.length,
            })
        })
        .collect::<Vec<_>>();
    let request = json!({
        "text": text,
        "max": usize::MAX,
        "offsets": offsets,
        "entities": json_entities,
    });
    cases.push(DifferentialCase { request, text: text.to_owned(), offsets, entities });
}

fn parsed_entity_json(entity: &MessageEntityRef<'_>) -> Value {
    json!({
        "kind": serde_json::to_value(entity.kind()).expect("entity kind serializes"),
        "start": entity.start(),
        "end": entity.end(),
    })
}

fn reason_name(error: EntityRangeError) -> &'static str {
    match error {
        EntityRangeError::Empty => "empty",
        EntityRangeError::Overflow => "overflow",
        EntityRangeError::InvalidBoundary => "invalid_boundary",
    }
}

fn compare_case(case: &DifferentialCase, lean: &Value, index: usize) {
    let map = Utf16OffsetMap::new(&case.text);
    let rust_offsets = case
        .offsets
        .iter()
        .map(|offset| map.byte_offset(*offset).map_or(Value::Null, |byte| json!(byte)))
        .collect::<Vec<_>>();
    assert_eq!(lean["offsets"], json!(rust_offsets), "Lean offset mismatch in case {index}");

    let lossy =
        MessageEntityRef::parse_lossy(&case.text, &case.entities).into_iter().map(|entity| {
            json!({
                "kind": serde_json::to_value(entity.kind()).expect("entity kind serializes"),
                "start": entity.start(),
                "end": entity.end(),
            })
        });
    assert_eq!(
        lean["lossy"],
        json!(lossy.collect::<Vec<_>>()),
        "Lean lossy batch mismatch in case {index}"
    );

    let checked = match MessageEntityRef::parse_checked(&case.text, &case.entities) {
        Ok(entities) => json!({
            "ok": entities.iter().map(parsed_entity_json).collect::<Vec<_>>(),
        }),
        Err(error) => json!({
            "error": {
                "index": error.entity_index,
                "reason": reason_name(error.reason),
            },
        }),
    };
    assert_eq!(lean["checked"], checked, "Lean checked batch mismatch in case {index}");
}

fn run_lean_oracle(cases: &[DifferentialCase]) -> Vec<Value> {
    let executable = std::env::var_os("TELOXIDE_UTF16_LEAN_ORACLE")
        .expect("set TELOXIDE_UTF16_LEAN_ORACLE to the Lake-built utf16Oracle executable");
    let mut child = Command::new(executable)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start executable Lean UTF-16 oracle");

    let input = cases.iter().fold(Vec::new(), |mut input, case| {
        serde_json::to_writer(&mut input, &case.request).expect("serialize Lean oracle request");
        input.push(b'\n');
        input
    });
    let mut stdin = child.stdin.take().expect("oracle stdin is piped");
    let writer = thread::spawn(move || stdin.write_all(&input));

    let mut output = Vec::new();
    child
        .stdout
        .take()
        .expect("oracle stdout is piped")
        .read_to_end(&mut output)
        .expect("read Lean oracle responses");
    writer.join().expect("oracle input writer does not panic").expect("write oracle requests");

    let status = child.wait().expect("wait for Lean oracle");
    assert!(status.success(), "Lean UTF-16 oracle exited with {status}");
    serde_json::Deserializer::from_slice(&output)
        .into_iter::<Value>()
        .map(|response| response.expect("Lean oracle emits valid JSON"))
        .collect()
}

#[test]
#[ignore = "requires Lake-built Lean executable; run from the formal verification workflow"]
fn production_utf16_mapping_differentially_matches_executable_lean_spec() {
    let cases_count: usize =
        if std::env::var_os("TELOXIDE_DEEP_TESTING").is_some() { 10_000 } else { 2_048 };
    let strategy = case_strategy();
    let mut runner = TestRunner::new(Config {
        cases: u32::try_from(cases_count).expect("case count fits u32"),
        rng_seed: RngSeed::Fixed(0x5554_4631_365f_4c4e),
        failure_persistence: None,
        ..Config::default()
    });
    let mut cases = Vec::with_capacity(cases_count * 12 + 1);
    let edge_text = edge_scalar_text();
    push_case(&mut cases, &edge_text, valid_batch(&edge_text), true);

    for _ in 0..cases_count {
        let (text, random_entities) =
            strategy.new_tree(&mut runner).expect("generate property case").current();
        push_case(&mut cases, &text, random_entities, true);
        push_case(&mut cases, &text, valid_batch(&text), false);
        let total_units = text.chars().map(char::len_utf16).sum::<usize>();
        for invalid_index in [0, 2, 4] {
            // Exercise every strict-range error class at first, middle and
            // final batch positions, with preceding valid entries where
            // applicable.
            push_case(
                &mut cases,
                &text,
                malformed_batch(&text, invalid_index, usize::MAX, 0),
                false,
            );
            push_case(
                &mut cases,
                &text,
                malformed_batch(&text, invalid_index, usize::MAX, 1),
                false,
            );
            push_case(
                &mut cases,
                &text,
                malformed_batch(&text, invalid_index, total_units.saturating_add(1), 1),
                false,
            );
        }
        push_case(&mut cases, &text, surrogate_split_entities(&text), false);
    }

    let responses = run_lean_oracle(&cases);
    assert_eq!(responses.len(), cases.len(), "one Lean response per request");
    for (index, (case, response)) in cases.iter().zip(&responses).enumerate() {
        compare_case(case, response, index);
    }
}
