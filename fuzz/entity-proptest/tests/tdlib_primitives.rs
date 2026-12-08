#![cfg(feature = "tdlib-oracle")]

pub mod support;

use std::{cell::RefCell, hint::black_box, time::Instant};

use proptest::{
    prelude::*,
    test_runner::{RngSeed, TestRunner},
};
use teloxide::utils::render::Renderer;
use teloxide_core::types::{ChatId, CustomEmojiId, MessageEntity, MessageEntityKind, MessageEntityRef, UserId, Utf16OffsetMap};

use support::Batch;

fn hex(text: &str) -> String {
    use std::fmt::Write;
    text.as_bytes().iter().fold(String::new(), |mut output, byte| {
        write!(output, "{byte:02x}").unwrap();
        output
    })
}

fn boundaries(text: &str) -> Vec<(usize, usize)> {
    let mut result = vec![(0, 0)];
    let mut units = 0;
    for (offset, ch) in text.char_indices() {
        units += ch.len_utf16();
        result.push((units, offset + ch.len_utf8()));
    }
    result
}

fn run<S, F>(strategy: S, check: F)
where
    S: Strategy,
    F: Fn(S::Value, &mut Batch) -> Result<(), TestCaseError>,
{
    let cases = std::env::var("TDLIB_ORACLE_CASES").map_or(512, |value| {
        value.parse::<std::num::NonZeroU32>().unwrap().get()
    });
    let seed = std::env::var("TDLIB_ORACLE_SEED")
        .map_or(175176177, |value| value.parse::<u64>().unwrap());
    eprintln!("primitive cases={cases} seed={seed}");
    let batch = RefCell::new(Batch::new(&["primitives"]));
    let mut runner = TestRunner::new(ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let result = runner.run(&strategy, |case| check(case, &mut batch.borrow_mut()));
    batch.into_inner().finish().expect("close oracle worker");
    result.expect("primitive conformance");
}

#[test]
fn utf16_shared_domain() {
    let strategy = (prop::collection::vec(any::<char>(), 0..64), any::<usize>(), any::<usize>());
    run(strategy, |(chars, a, b), batch| {
        let text: String = chars.into_iter().collect();
        let bounds = boundaries(&text);
        let a = a % bounds.len();
        let b = b % bounds.len();
        let (start, end) = (bounds[a.min(b)], bounds[a.max(b)]);
        let len = end.0 - start.0;
        let actual = batch.request(&format!("utf16\n{} {len}\n{text}", start.0)).unwrap();
        let expected = format!("{} {} {} {}", bounds.last().unwrap().0, start.1, end.1,
            hex(&text[start.1..end.1]));
        prop_assert_eq!(actual, expected);
        let map = Utf16OffsetMap::new(&text);
        prop_assert_eq!(map.byte_offset(start.0), Some(start.1));
        prop_assert_eq!(map.byte_offset(end.0), Some(end.1));
        if len != 0 {
            prop_assert_eq!(map.range(start.0, len), Some(start.1..end.1));
            let entities = [MessageEntity::bold(start.0, len)];
            let parsed = MessageEntityRef::parse_checked(&text, &entities).unwrap();
            prop_assert_eq!(parsed[0].text(), &text[start.1..end.1]);
        } else {
            prop_assert!(map.range(start.0, len).is_none());
        }
        Ok(())
    });
}

#[test]
fn utf16_strict_contract_not_a_tdlib_equivalence() {
    let text = "a🦀b";
    let map = Utf16OffsetMap::new(text);
    assert_eq!(map.byte_offset(2), None);
    assert_eq!(map.range(1, 1), None);
    assert_eq!(map.range(0, 0), None);
    assert_eq!(map.range(4, 1), None);
    assert_eq!(map.range(usize::MAX, 1), None);
    assert!(MessageEntityRef::parse_checked(text, &[MessageEntity::bold(2, 1)]).is_err());
    let zero = [MessageEntity::bold(3, 0)];
    assert!(MessageEntityRef::parse_checked(text, &zero).is_err());
    assert_eq!(MessageEntityRef::parse_lossy(text, &zero)[0].text(), "");
}

#[test]
fn ids_and_user_links() {
    // Shared, valid domains only; no secret chats, zero, or sentinel holes.
    let strategy = prop_oneof![
        (1i64..(1i64 << 40)).prop_map(|id| (id, "user")),
        (1i64..=999_999_999_999).prop_map(|id| (-id, "group")),
        (1i64..997_852_516_352).prop_map(|id| (-1_000_000_000_000 - id, "channel")),
        (1_002_147_483_649i64..3_000_000_000_000).prop_map(|id| (-1_000_000_000_000 - id, "channel")),
    ];
    run(strategy, |(id, kind), batch| {
        let actual = batch.request(&format!("dialog\n{id}")).unwrap();
        prop_assert_eq!(actual, kind);
        let chat = ChatId(id);
        prop_assert_eq!(chat.is_user(), kind == "user");
        prop_assert_eq!(chat.is_group(), kind == "group");
        prop_assert_eq!(chat.is_channel_or_supergroup(), kind == "channel");
        if kind == "user" {
            let user = UserId(id as u64);
            prop_assert_eq!(chat.as_user(), Some(user));
            prop_assert_eq!(batch.request(&format!("user\n{}", user.url())).unwrap(), id.to_string());
        }
        Ok(())
    });
}

#[test]
fn date_and_custom_emoji_entity_payloads() {
    let cases = [(None, 0), (Some("t"), 2), (Some("T"), 4), (Some("d"), 8),
        (Some("D"), 16), (Some("w"), 32), (Some("Dt"), 18), (Some("wDT"), 52),
        (Some("r"), 1)];
    run((1i32..=i32::MAX, prop::sample::select(cases.to_vec())), |(unix, (format, flags)), batch| {
        let destination = format.map_or_else(|| format!("tg://time?unix={unix}"),
            |value| format!("tg://time?unix={unix}&format={value}"));
        let actual = batch.request(&format!("date\n{destination}")).unwrap();
        prop_assert_eq!(actual, format!("{unix} {flags}"));
        Ok(())
    });

    let mut html = Batch::new(&["html"]);
    let mut markdown = Batch::new(&[]);
    let text = "🦀 now";
    for (format, flags) in cases {
        let entities = [MessageEntity::new(MessageEntityKind::DateTime {
            unix_time: Some(1_647_531_900), date_time_format: format.map(str::to_owned),
        }, 3, 3)];
        let renderer = Renderer::new(text, &entities);
        let expected = format!("{}\ndate_time 3 3 1647531900 {flags}\n", hex(text));
        assert_eq!(html.request(&renderer.as_html()).unwrap(), expected);
        assert_eq!(markdown.request(&renderer.as_markdown()).unwrap(), expected);
    }
    let id = "5368324170671202286";
    let entities = [MessageEntity::custom_emoji(CustomEmojiId(id.into()), 0, 2)];
    let renderer = Renderer::new("👍", &entities);
    assert_eq!(html.request(&renderer.as_html()).unwrap(),
        format!("{}\ncustom_emoji 0 2 {id}\n", hex("👍")));
    // Markdown custom emoji is tracked in #141/#154. This draft's base
    // predates the fix; add the matching assertion when the fix is integrated.
    html.finish().unwrap();
    markdown.finish().unwrap();
    let mut primitives = Batch::new(&["primitives"]);
    assert_eq!(primitives.request(&format!("emoji\ntg://emoji?id={id}")).unwrap(), id);
    primitives.finish().unwrap();
}

#[test]
#[ignore = "explicit same-work microbenchmark; run in release mode, alone"]
fn utf16_benchmark() {
    let mut batch = Batch::new(&["primitives"]);
    let repeats = 32u32;
    println!("alphabet,scalars,queries,repeats,tdlib_ns,rust_build_and_query_ns,rust_prebuilt_ns,checksum");
    for (name, alphabet) in [("ascii", "abc"), ("cyrillic", "абв"), ("astral", "🦀🪐😀"), ("mixed", "aЯ🦀")] {
        for size in [64, 256, 1024, 4096] {
            let text: String = alphabet.chars().cycle().take(size).collect();
            let bounds = boundaries(&text);
            for count in [1, 8, 64, 256] {
                let ranges: Vec<_> = (0..count).map(|i| {
                    let start = bounds[(i * 97 + size / 2) % size].0;
                    let end = bounds[size].0;
                    (start, end - start)
                }).collect();
                let mut header = format!("utf16-bench\n{repeats} {count}");
                for (start, length) in &ranges {
                    use std::fmt::Write;
                    write!(header, " {start} {length}").unwrap();
                }
                let actual = batch.request(&format!("{header}\n{text}")).unwrap();
                let (ns, checksum) = actual.split_once(' ').unwrap();
                let checksum: u64 = checksum.parse().unwrap();
                let query = |map: &Utf16OffsetMap| {
                    ranges.iter().map(|&(start, length)| {
                        let range = black_box(map.range(black_box(start), black_box(length))).unwrap();
                        (range.start + range.end) as u64
                    }).sum::<u64>()
                };
                let prebuilt = Utf16OffsetMap::new(&text);
                assert_eq!(query(&prebuilt) * u64::from(repeats), checksum);
                let mut sum = 0;
                let start = Instant::now();
                for _ in 0..repeats {
                    let map = Utf16OffsetMap::new(black_box(text.as_str()));
                    sum += black_box(query(&map));
                }
                let built = start.elapsed().as_nanos();
                assert_eq!(sum, checksum);
                let mut sum = 0;
                let start = Instant::now();
                for _ in 0..repeats {
                    sum += black_box(query(black_box(&prebuilt)));
                }
                let reused = start.elapsed().as_nanos();
                assert_eq!(sum, checksum);
                println!("{name},{size},{count},{repeats},{ns},{built},{reused},{checksum}");
            }
        }
    }
    batch.finish().unwrap();
}
