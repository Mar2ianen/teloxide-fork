use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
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
const PRIMARY_SEED: u64 = 0x5554_4631_365f_4c4e;
const DEEP_SEEDS: [u64; 3] = [PRIMARY_SEED, 0x0123_4567_89ab_cdef, 0xfeed_face_cafe_beef];
const MAX_ORACLE_BATCH_CASES: usize = 2_048;
const MAX_ORACLE_BATCH_BYTES: usize = 8 * 1024 * 1024;
const MAX_ORACLE_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_ORACLE_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const ORACLE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_SHRINK_ORACLE_RUNS: usize = 24;
const MAX_SHRINK_DURATION: Duration = Duration::from_secs(60);

#[derive(Clone)]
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
        Just(MessageEntityKind::Unknown {
            type_: "some_future_kind".to_owned(),
            data: serde_json::Map::new(),
        }),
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

fn push_seeded_case(
    cases: &mut Vec<DifferentialCase>,
    seeds: &mut Vec<u64>,
    seed: u64,
    text: &str,
    entities: Vec<MessageEntity>,
    include_all_offsets: bool,
) {
    let old_len = cases.len();
    push_case(cases, text, entities, include_all_offsets);
    seeds.extend(std::iter::repeat_n(seed, cases.len() - old_len));
}

fn pinned_unicode_cases() -> Vec<DifferentialCase> {
    let mut cases = Vec::new();
    let ucd = include_str!("data/utf16_unicode_17_0_0.tsv");
    for (line_number, line) in ucd.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (category, encoded) = line
            .split_once('\t')
            .unwrap_or_else(|| panic!("UCD fixture line {} has no tab", line_number + 1));
        let text = encoded
            .split_ascii_whitespace()
            .map(|codepoint| {
                let value = u32::from_str_radix(codepoint, 16)
                    .unwrap_or_else(|error| panic!("invalid U+{codepoint}: {error}"));
                char::from_u32(value)
                    .unwrap_or_else(|| panic!("UCD fixture contains non-scalar U+{value:04X}"))
            })
            .collect::<String>();
        assert!(!text.is_empty(), "UCD fixture {category} must not be empty");
        push_case(&mut cases, &text, valid_batch(&text), true);
        let utf16_len = text.encode_utf16().count();
        let zero_length = all_utf16_offsets(&text)
            .into_iter()
            .filter(|offset| *offset <= utf16_len)
            .map(|offset| MessageEntity::new(MessageEntityKind::Italic, offset, 0))
            .collect();
        push_case(&mut cases, &text, zero_length, false);
    }

    let semantic: Value = serde_json::from_str(include_str!("data/utf16_semantic_seeds.json"))
        .expect("pinned semantic JSON is valid");
    assert_eq!(semantic["unicode_version"], "17.0.0");
    for case in semantic["cases"].as_array().expect("semantic cases array") {
        let id = case["id"].as_str().expect("semantic seed id");
        let text = case["codepoints"]
            .as_array()
            .expect("semantic seed codepoints")
            .iter()
            .map(|value| {
                let encoded = value.as_str().expect("codepoint is hexadecimal");
                let scalar = u32::from_str_radix(encoded, 16)
                    .unwrap_or_else(|error| panic!("invalid U+{encoded}: {error}"));
                char::from_u32(scalar)
                    .unwrap_or_else(|| panic!("semantic seed contains U+{scalar:04X}"))
            })
            .collect::<String>();
        assert!(!text.is_empty(), "semantic seed {id} must not be empty");
        push_case(&mut cases, &text, valid_batch(&text), true);
        let split = surrogate_split_entities(&text);
        if !split.is_empty() {
            push_case(&mut cases, &text, split, false);
        }
    }
    cases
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

fn rust_result(case: &DifferentialCase) -> Value {
    let map = Utf16OffsetMap::new(&case.text);
    let rust_offsets = case
        .offsets
        .iter()
        .map(|offset| map.byte_offset(*offset).map_or(Value::Null, |byte| json!(byte)))
        .collect::<Vec<_>>();

    let lossy =
        MessageEntityRef::parse_lossy(&case.text, &case.entities).into_iter().map(|entity| {
            json!({
                "kind": serde_json::to_value(entity.kind()).expect("entity kind serializes"),
                "start": entity.start(),
                "end": entity.end(),
            })
        });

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
    json!({
        "offsets": rust_offsets,
        "lossy": lossy.collect::<Vec<_>>(),
        "checked": checked,
    })
}

fn read_oracle_output(mut stdout: impl Read) -> std::io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::with_capacity(64 * 1024);
    let mut buffer = [0; 16 * 1024];
    let mut oversized = false;
    loop {
        let read = stdout.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        if !oversized {
            let available = MAX_ORACLE_OUTPUT_BYTES + 1 - output.len();
            let retained = read.min(available);
            output.extend_from_slice(&buffer[..retained]);
            oversized = output.len() > MAX_ORACLE_OUTPUT_BYTES;
        }
    }
    Ok((output, oversized))
}

fn run_lean_oracle_batch(
    executable: &Path,
    input: Vec<u8>,
    expected_count: usize,
    timeout: Duration,
) -> Result<Vec<Value>, String> {
    let mut child = Command::new(executable)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| format!("start Lean UTF-16 oracle: {error}"))?;

    let mut stdin = child.stdin.take().expect("oracle stdin is piped");
    let writer = thread::spawn(move || stdin.write_all(&input));
    let stdout = child.stdout.take().expect("oracle stdout is piped");
    let reader = thread::spawn(move || read_oracle_output(stdout));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                let _ = reader.join();
                return Err(format!("Lean oracle exceeded {timeout:?} for a bounded batch"));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                let _ = reader.join();
                return Err(format!("wait for Lean oracle: {error}"));
            }
        }
    };

    let writer_result =
        writer.join().map_err(|_| "Lean oracle input writer panicked".to_owned())?;
    let (output, oversized) = reader
        .join()
        .map_err(|_| "Lean oracle output reader panicked".to_owned())?
        .map_err(|error| format!("read Lean oracle responses: {error}"))?;
    writer_result.map_err(|error| format!("write Lean oracle requests: {error}"))?;
    if oversized {
        return Err(format!("Lean oracle output exceeded {MAX_ORACLE_OUTPUT_BYTES} bytes"));
    }
    if !status.success() {
        return Err(format!("Lean UTF-16 oracle exited with {status}"));
    }

    let responses = serde_json::Deserializer::from_slice(&output)
        .into_iter::<Value>()
        .map(|response| response.map_err(|error| format!("invalid Lean JSON: {error}")))
        .collect::<Result<Vec<_>, _>>()?;
    if responses.len() != expected_count {
        return Err(format!(
            "Lean oracle returned {} responses for {expected_count} requests",
            responses.len()
        ));
    }
    Ok(responses)
}

fn run_lean_oracle_with_timeout(
    executable: &Path,
    cases: &[DifferentialCase],
    timeout: Duration,
) -> Vec<Value> {
    let mut responses = Vec::with_capacity(cases.len());
    let mut cursor = 0;
    while cursor < cases.len() {
        let mut input = Vec::new();
        let mut batch_count = 0;
        while cursor + batch_count < cases.len() && batch_count < MAX_ORACLE_BATCH_CASES {
            let case = &cases[cursor + batch_count];
            let encoded = serde_json::to_vec(&case.request).expect("serialize Lean request");
            assert!(
                encoded.len() <= MAX_ORACLE_REQUEST_BYTES,
                "one Lean request exceeded {MAX_ORACLE_REQUEST_BYTES} bytes"
            );
            if batch_count != 0 && input.len() + encoded.len() + 1 > MAX_ORACLE_BATCH_BYTES {
                break;
            }
            input.extend_from_slice(&encoded);
            input.push(b'\n');
            batch_count += 1;
        }
        assert!(batch_count > 0, "a non-empty oracle batch must make progress");
        let batch = run_lean_oracle_batch(executable, input, batch_count, timeout)
            .unwrap_or_else(|error| panic!("bounded Lean oracle batch failed: {error}"));
        responses.extend(batch);
        cursor += batch_count;
    }
    responses
}

fn make_case(
    text: String,
    entities: Vec<MessageEntity>,
    include_all_offsets: bool,
) -> DifferentialCase {
    let mut cases = Vec::new();
    push_case(&mut cases, &text, entities, include_all_offsets);
    cases.pop().expect("push_case appends one case")
}

fn differential_case_from_request(request: Value) -> DifferentialCase {
    let text = request["text"].as_str().expect("regression request text").to_owned();
    let offsets = request["offsets"]
        .as_array()
        .expect("regression request offsets")
        .iter()
        .map(|value| {
            usize::try_from(value.as_u64().expect("offset is a nonnegative integer"))
                .expect("offset fits target usize")
        })
        .collect();
    let entities = request["entities"]
        .as_array()
        .expect("regression request entities")
        .iter()
        .map(|entity| {
            let kind: MessageEntityKind = serde_json::from_value(entity["kind"].clone())
                .expect("regression entity kind deserializes");
            let offset = usize::try_from(
                entity["offset"].as_u64().expect("entity offset is a nonnegative integer"),
            )
            .expect("entity offset fits target usize");
            let length = usize::try_from(
                entity["length"].as_u64().expect("entity length is a nonnegative integer"),
            )
            .expect("entity length fits target usize");
            MessageEntity::new(kind, offset, length)
        })
        .collect();
    DifferentialCase { request, text, offsets, entities }
}

fn fails_against_oracle(executable: &Path, case: &DifferentialCase) -> Option<(Value, Value)> {
    let encoded = serde_json::to_vec(&case.request).ok()?;
    if encoded.len() > MAX_ORACLE_REQUEST_BYTES {
        return None;
    }
    let mut input = encoded;
    input.push(b'\n');
    let lean = run_lean_oracle_batch(executable, input, 1, Duration::from_secs(2))
        .ok()?
        .into_iter()
        .next()?;
    let rust = rust_result(case);
    (lean != rust).then_some((lean, rust))
}

fn delete_text_chunk(
    case: &DifferentialCase,
    scalar_start: usize,
    scalar_end: usize,
) -> Option<DifferentialCase> {
    let characters = case.text.chars().collect::<Vec<_>>();
    if scalar_start >= scalar_end || scalar_end > characters.len() {
        return None;
    }

    let removed_start =
        characters[..scalar_start].iter().map(|character| character.len_utf16()).sum::<usize>();
    let removed_end = removed_start
        + characters[scalar_start..scalar_end]
            .iter()
            .map(|character| character.len_utf16())
            .sum::<usize>();
    let removed_units = removed_end - removed_start;
    let mut reduced_characters = characters;
    reduced_characters.drain(scalar_start..scalar_end);
    let text = reduced_characters.into_iter().collect::<String>();

    let remap = |offset: usize| {
        if offset <= removed_start {
            Some(offset)
        } else if offset >= removed_end {
            offset.checked_sub(removed_units)
        } else {
            None
        }
    };
    let entities = case
        .entities
        .iter()
        .filter_map(|entity| {
            let end = entity.offset.checked_add(entity.length);
            if entity.length != 0
                && end.is_some_and(|end| entity.offset < removed_end && end > removed_start)
            {
                return None;
            }
            let offset = remap(entity.offset)?;
            let length = match end {
                Some(end) => remap(end)?.checked_sub(offset)?,
                None => entity.length,
            };
            Some(MessageEntity::new(entity.kind.clone(), offset, length))
        })
        .collect();
    Some(make_case(text, entities, !case.offsets.is_empty()))
}

fn shrink_candidates(case: &DifferentialCase) -> Vec<DifferentialCase> {
    let mut candidates = Vec::new();
    let include_offsets = !case.offsets.is_empty();

    if !case.entities.is_empty() {
        candidates.push(make_case(case.text.clone(), Vec::new(), include_offsets));
        let mut chunk_size = case.entities.len().div_ceil(2);
        while chunk_size != 0 {
            for start in (0..case.entities.len()).step_by(chunk_size) {
                let end = (start + chunk_size).min(case.entities.len());
                let entities =
                    case.entities[..start].iter().chain(&case.entities[end..]).cloned().collect();
                candidates.push(make_case(case.text.clone(), entities, include_offsets));
            }
            if chunk_size == 1 {
                break;
            }
            chunk_size = chunk_size.div_ceil(2);
        }
    }

    let scalar_count = case.text.chars().count();
    let mut chunk_size = scalar_count.div_ceil(2);
    while chunk_size != 0 {
        for start in (0..scalar_count).step_by(chunk_size) {
            let end = (start + chunk_size).min(scalar_count);
            if let Some(candidate) = delete_text_chunk(case, start, end) {
                candidates.push(candidate);
            }
        }
        if chunk_size == 1 {
            break;
        }
        chunk_size = chunk_size.div_ceil(2);
    }

    for (index, entity) in case.entities.iter().enumerate() {
        for offset in [0, entity.offset / 2] {
            for length in [0, 1, entity.length / 2] {
                if offset == entity.offset && length == entity.length {
                    continue;
                }
                let mut entities = case.entities.clone();
                entities[index] = MessageEntity::new(entity.kind.clone(), offset, length);
                candidates.push(make_case(case.text.clone(), entities, include_offsets));
            }
        }
    }
    candidates
}

struct ShrunkCase {
    case: DifferentialCase,
    lean: Value,
    rust: Value,
    oracle_runs: usize,
}

fn shrink_failing_case(
    executable: &Path,
    initial: &DifferentialCase,
    initial_lean: Value,
    initial_rust: Value,
) -> ShrunkCase {
    let started = Instant::now();
    let mut attempts = 0;
    let mut current = initial.clone();
    let mut lean = initial_lean;
    let mut rust = initial_rust;

    'shrink: loop {
        if attempts >= MAX_SHRINK_ORACLE_RUNS || started.elapsed() >= MAX_SHRINK_DURATION {
            break;
        }
        for candidate in shrink_candidates(&current) {
            if attempts >= MAX_SHRINK_ORACLE_RUNS || started.elapsed() >= MAX_SHRINK_DURATION {
                break 'shrink;
            }
            attempts += 1;
            if let Some((candidate_lean, candidate_rust)) =
                fails_against_oracle(executable, &candidate)
            {
                current = candidate;
                lean = candidate_lean;
                rust = candidate_rust;
                continue 'shrink;
            }
        }
        break;
    }
    ShrunkCase { case: current, lean, rust, oracle_runs: attempts }
}

fn record_path(seed: u64, case_index: usize) -> PathBuf {
    let directory =
        std::env::var_os("TELOXIDE_UTF16_REGRESSION_DIR").map(PathBuf::from).unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/test-tmp/utf16-differential-failures")
        });
    std::fs::create_dir_all(&directory)
        .unwrap_or_else(|error| panic!("create regression directory {directory:?}: {error}"));
    let stem = format!("seed-{seed:016x}-case-{case_index}");
    let mut path = directory.join(format!("{stem}.json"));
    let mut suffix = 1;
    while path.exists() {
        path = directory.join(format!("{stem}-{suffix}.json"));
        suffix += 1;
    }
    path
}

fn save_failure_record(
    path: &Path,
    seed: u64,
    case_index: usize,
    original: &DifferentialCase,
    minimized: &ShrunkCase,
) {
    let codepoints = |text: &str| {
        text.chars().map(|character| format!("U+{:04X}", u32::from(character))).collect::<Vec<_>>()
    };
    let record = json!({
        "format_version": 1,
        "seed": format!("0x{seed:016x}"),
        "case_index": case_index,
        "shrink_oracle_runs": minimized.oracle_runs,
        "original": {
            "request": original.request,
            "codepoints": codepoints(&original.text),
        },
        "minimized": {
            "request": minimized.case.request,
            "codepoints": codepoints(&minimized.case.text),
        },
        "lean_expected": minimized.lean,
        "rust_actual": minimized.rust,
    });
    let encoded = serde_json::to_vec_pretty(&record).expect("serialize regression record");
    std::fs::write(path, encoded)
        .unwrap_or_else(|error| panic!("write regression record {path:?}: {error}"));
}

fn report_mismatch(
    executable: &Path,
    seed: u64,
    case_index: usize,
    case: &DifferentialCase,
    lean: Value,
    rust: Value,
) -> ! {
    let minimized = shrink_failing_case(executable, case, lean, rust);
    let path = record_path(seed, case_index);
    save_failure_record(&path, seed, case_index, case, &minimized);
    panic!(
        "Lean/Rust UTF-16 mismatch in case {case_index}, seed 0x{seed:016x}; replay JSON: {} \
         (shrinker tried {} bounded candidates)",
        minimized.oracle_runs,
        path.display()
    )
}

#[test]
fn replay_saved_lean_differential_regression() {
    let Some(path) = std::env::var_os("TELOXIDE_UTF16_REPLAY_JSON") else {
        return;
    };
    let record: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read UTF-16 regression JSON"))
            .expect("regression file contains JSON");
    let request = record
        .get("minimized")
        .and_then(|value| value.get("request"))
        .or_else(|| record.get("request"))
        .expect("regression contains a replay request")
        .clone();
    let case = differential_case_from_request(request);
    let executable = PathBuf::from(
        std::env::var_os("TELOXIDE_UTF16_LEAN_ORACLE")
            .expect("set TELOXIDE_UTF16_LEAN_ORACLE to the Lake-built utf16Oracle executable"),
    );
    let lean =
        run_lean_oracle_with_timeout(&executable, std::slice::from_ref(&case), ORACLE_TIMEOUT)
            .into_iter()
            .next()
            .expect("one Lean response for the regression");
    assert_eq!(rust_result(&case), lean, "saved differential regression no longer reproduces");
}

fn differential_seeds(deep: bool) -> Vec<u64> {
    if let Some(configured) = std::env::var_os("TELOXIDE_UTF16_SEEDS") {
        return configured
            .to_string_lossy()
            .split(',')
            .map(|value| {
                let value = value.trim();
                let parsed = value
                    .strip_prefix("0x")
                    .map_or_else(|| value.parse::<u64>(), |hex| u64::from_str_radix(hex, 16));
                parsed
                    .unwrap_or_else(|error| panic!("invalid differential seed {value:?}: {error}"))
            })
            .collect();
    }
    if deep {
        DEEP_SEEDS.to_vec()
    } else {
        vec![PRIMARY_SEED]
    }
}

#[test]
#[ignore = "requires Lake-built Lean executable; run from the formal verification workflow"]
fn production_utf16_mapping_differentially_matches_executable_lean_spec() {
    let deep = std::env::var_os("TELOXIDE_DEEP_TESTING").is_some();
    let cases_count = if deep { 10_000 } else { 2_048 };
    let strategy = case_strategy();
    let seeds = differential_seeds(deep);
    assert!(!seeds.is_empty(), "at least one differential seed is required");
    let mut cases = pinned_unicode_cases();
    let mut case_seeds = vec![0; cases.len()];
    let edge_text = edge_scalar_text();
    push_seeded_case(
        &mut cases,
        &mut case_seeds,
        PRIMARY_SEED,
        &edge_text,
        valid_batch(&edge_text),
        true,
    );

    for seed in seeds {
        let mut runner = TestRunner::new(Config {
            cases: u32::try_from(cases_count).expect("case count fits u32"),
            rng_seed: RngSeed::Fixed(seed),
            failure_persistence: None,
            ..Config::default()
        });
        for _ in 0..cases_count {
            let (text, random_entities) =
                strategy.new_tree(&mut runner).expect("generate property case").current();
            push_seeded_case(&mut cases, &mut case_seeds, seed, &text, random_entities, true);
            push_seeded_case(&mut cases, &mut case_seeds, seed, &text, valid_batch(&text), false);
            let total_units = text.chars().map(char::len_utf16).sum::<usize>();
            for invalid_index in [0, 2, 4] {
                // Exercise every strict-range error class at first, middle and
                // final batch positions, with preceding valid entries where
                // applicable.
                push_seeded_case(
                    &mut cases,
                    &mut case_seeds,
                    seed,
                    &text,
                    malformed_batch(&text, invalid_index, usize::MAX, 0),
                    false,
                );
                push_seeded_case(
                    &mut cases,
                    &mut case_seeds,
                    seed,
                    &text,
                    malformed_batch(&text, invalid_index, usize::MAX, 1),
                    false,
                );
                push_seeded_case(
                    &mut cases,
                    &mut case_seeds,
                    seed,
                    &text,
                    malformed_batch(&text, invalid_index, total_units.saturating_add(1), 1),
                    false,
                );
            }
            push_seeded_case(
                &mut cases,
                &mut case_seeds,
                seed,
                &text,
                surrogate_split_entities(&text),
                false,
            );
        }
    }

    assert_eq!(cases.len(), case_seeds.len(), "every request has a seed");
    let executable = PathBuf::from(
        std::env::var_os("TELOXIDE_UTF16_LEAN_ORACLE")
            .expect("set TELOXIDE_UTF16_LEAN_ORACLE to the Lake-built utf16Oracle executable"),
    );
    let responses = run_lean_oracle_with_timeout(&executable, &cases, ORACLE_TIMEOUT);
    assert_eq!(responses.len(), cases.len(), "one Lean response per request");
    for (index, (case, response)) in cases.iter().zip(responses).enumerate() {
        let rust = rust_result(case);
        if response != rust {
            report_mismatch(&executable, case_seeds[index], index, case, response, rust);
        }
    }
}
