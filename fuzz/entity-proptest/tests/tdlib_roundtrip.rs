#![cfg(feature = "tdlib-oracle")]

pub mod support;

use std::{cell::RefCell, io::Write, process::Stdio};

use support::{OracleError, REQUESTS_PER_WORKER, ROTATE_AFTER, oracle_command};

use proptest::{
    prelude::*,
    strategy::ValueTree,
    test_runner::{RngSeed, TestRunner},
};
use telegram_entity_proptest::FormattedText;
use teloxide::utils::render::Renderer;
use teloxide_core::types::{CustomEmojiId, MessageEntity, MessageEntityKind as Kind, User, UserId};

fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec![
            'a', 'Ж', 'é', '\u{301}', '中', '🦀', '🪐', '_', '&', '<', ']', '.',
        ]),
        1..7,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

fn link() -> impl Strategy<Value = Kind> {
    // Hunt R07: whitespace/control/backtick/paren variants exercise the
    // destination normalization both renderers and TDLib must agree on
    // (the expected URL is the `Url`-parsed form; raw-markup cases below
    // cover the unencoded emission shape differentially).
    (0u16..1000, 0u8..6).prop_map(|(id, variant)| {
        let raw = match variant {
            0 => format!("https://example.com/{id}?left=%29&right=2"),
            1 => format!("https://example.com/{id} a?x=1 2"),
            2 => format!("https://example.com/a\t{id}b?x=\u{1}"),
            3 => format!("https://example.com/a`b({id})"),
            4 => format!("tg://emoji?id=a b`c({id}d)"),
            _ => format!("https://example.com/{id}/p q?r=(s)"),
        };
        Kind::TextLink { url: raw.parse().unwrap() }
    })
}

#[derive(Clone, Copy, Debug)]
enum Format {
    MarkdownV2,
    Html,
}

impl Format {
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::MarkdownV2 => &[],
            Self::Html => &["html"],
        }
    }

    fn render(self, renderer: &Renderer<'_>) -> String {
        match self {
            Self::MarkdownV2 => renderer.as_markdown(),
            Self::Html => renderer.as_html(),
        }
    }
}

fn append_utf16(text: &mut String, offset: &mut usize, fragment: &str) {
    text.push_str(fragment);
    *offset += fragment.encode_utf16().count();
}

fn html_case() -> impl Strategy<Value = FormattedText> {
    let outer = prop_oneof![Just(Kind::Bold), Just(Kind::Italic), Just(Kind::Underline), link()];
    let inner = prop_oneof![Just(Kind::Italic), Just(Kind::Underline), link()];
    let run = (outer, text(), prop::option::of((inner, text())), text());
    (text(), prop::collection::vec(run, 1..4)).prop_map(|(prefix, runs)| {
        let mut text = format!("🦀{prefix}");
        let mut offset = text.encode_utf16().count();
        let mut entities = Vec::new();
        for (outer, leading, inner, trailing) in runs {
            text.push(' ');
            offset += 1;
            let start = offset;
            append_utf16(&mut text, &mut offset, &leading);
            let mut nested = None;
            if let Some((kind, body)) = inner {
                let inner_start = offset;
                append_utf16(&mut text, &mut offset, &body);
                nested = Some(MessageEntity::new(kind, inner_start, offset - inner_start));
            }
            append_utf16(&mut text, &mut offset, &trailing);

            // Nested runs use a bold parent so links never contain links and styles
            // are never nested inside another instance of the same style.
            let outer = if nested.is_some() { Kind::Bold } else { outer };
            entities.push(MessageEntity::new(outer, start, offset - start));
            entities.extend(nested);
        }
        FormattedText { text, entities }
    })
}

fn markdown_text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec![
            'a', 'Ж', 'é', '\u{301}', '中', '🦀', '🪐', '_', '&', '<', ']', '.', '`', '\\', ')',
            '*', '~', '|',
        ]),
        1..7,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

#[derive(Clone, Copy, Debug)]
enum MarkdownRun {
    Bold,
    Strikethrough,
    Spoiler,
    Code,
    Link,
}

fn markdown_case() -> impl Strategy<Value = FormattedText> {
    use MarkdownRun as Run;

    let url = (0u16..1000, 0u8..3).prop_map(|(id, variant)| {
        // Raw ) exercises escaping inside the link destination, not just label escaping.
        // Variants 1-2 add space/paren URL shapes (normalized by Url parse).
        let raw = match variant {
            0 => format!("https://example.com/{id}?left=)&right=%29"),
            1 => format!("https://example.com/{id} a?left=)&right=2"),
            _ => format!("https://example.com/a`b({id})?left=)&right=2"),
        };
        Kind::TextLink { url: raw.parse().unwrap() }
    });
    let inner = prop_oneof![Just(Kind::Strikethrough), Just(Kind::Spoiler), url.clone()];
    (
        markdown_text(),
        Just([Run::Bold, Run::Strikethrough, Run::Spoiler, Run::Code, Run::Link]).prop_shuffle(),
        prop::array::uniform5((any::<bool>(), markdown_text())),
        (inner, markdown_text(), markdown_text()),
        url,
    )
        .prop_map(|(prefix, order, runs, (inner, inner_text, bold_suffix), link)| {
            let mut text = format!("🦀{prefix} ");
            let mut offset = text.encode_utf16().count();
            let mut entities = Vec::new();
            for (run, (gap, body)) in order.into_iter().zip(&runs) {
                if *gap {
                    text.push(' ');
                    offset += 1;
                }
                let start = offset;
                append_utf16(&mut text, &mut offset, body);
                let mut nested = None;
                let kind = match run {
                    Run::Bold => {
                        let inner_start = offset;
                        append_utf16(&mut text, &mut offset, &inner_text);
                        nested = Some(MessageEntity::new(
                            inner.clone(),
                            inner_start,
                            offset - inner_start,
                        ));
                        append_utf16(&mut text, &mut offset, &bold_suffix);
                        Kind::Bold
                    }
                    Run::Strikethrough => Kind::Strikethrough,
                    Run::Spoiler => Kind::Spoiler,
                    Run::Code => Kind::Code,
                    Run::Link => link.clone(),
                };
                entities.push(MessageEntity::new(kind, start, offset - start));
                entities.extend(nested);
            }
            FormattedText { text, entities }
        })
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Entity {
    kind: String,
    offset: usize,
    length: usize,
    payload: Option<String>,
}

impl Entity {
    fn expected(entity: &MessageEntity) -> Self {
        let (kind, payload) = match &entity.kind {
            Kind::Bold => ("bold", None),
            Kind::Italic => ("italic", None),
            Kind::Underline => ("underline", None),
            Kind::Strikethrough => ("strikethrough", None),
            Kind::Spoiler => ("spoiler", None),
            Kind::Code => ("code", None),
            Kind::Pre { language } => ("pre", language.clone()),
            Kind::TextLink { url } => ("text_link", Some(url.as_str().to_owned())),
            other => panic!("missing oracle mapping for {other:?}"),
        };
        Self { kind: kind.to_owned(), offset: entity.offset, length: entity.length, payload }
    }

    fn from_row(row: &str) -> Result<Self, String> {
        let mut pieces = row.splitn(4, ' ');
        let kind = pieces.next().ok_or_else(|| format!("invalid entity row {row:?}"))?;
        let mut number = || {
            pieces
                .next()
                .and_then(|piece| piece.parse::<usize>().ok())
                .ok_or_else(|| format!("invalid entity row {row:?}"))
        };
        let offset = number()?;
        let length = number()?;
        let payload = pieces.next().map(str::to_owned);
        Ok(Self { kind: kind.to_owned(), offset, length, payload })
    }
}

type Parsed = (String, Vec<Entity>);

struct Batch {
    format: Format,
    raw: support::Batch,
}

impl Batch {
    fn new(format: Format) -> Self {
        Self { format, raw: support::Batch::new(format.args()) }
    }

    fn request(&mut self, rendered: &str) -> Result<Parsed, OracleError> {
        parse_framed_response(&self.raw.request(rendered)?).map_err(OracleError::Infrastructure)
    }

    fn finish(&mut self) -> Result<(), OracleError> {
        self.raw.finish()
    }
}

fn one_shot(format: Format, rendered: &str) -> Result<Parsed, OracleError> {
    let mut child = oracle_command()?
        .arg("--framed")
        .args(format.args())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let write = child.stdin.take().expect("piped oracle input").write_all(rendered.as_bytes());
    let output = child.wait_with_output()?;
    if output.status.code() == Some(1) {
        let error = String::from_utf8(output.stderr)
            .map_err(|error| OracleError::Infrastructure(error.to_string()))?;
        return Err(OracleError::Rejected(error.strip_suffix('\n').unwrap_or(&error).to_owned()));
    }
    if !output.status.success() {
        return Err(OracleError::Infrastructure(format!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    write?;
    let stdout = String::from_utf8(output.stdout)
        .map_err(|error| OracleError::Infrastructure(error.to_string()))?;
    parse_framed_response(&stdout).map_err(OracleError::Infrastructure)
}

fn parse_framed_response(stdout: &str) -> Result<Parsed, String> {
    let mut lines = stdout.split_terminator('\n');
    let text_line = lines.next().ok_or_else(|| "empty TDLib oracle output".to_owned())?;
    if text_line.len() % 2 != 0 || !text_line.is_ascii() {
        return Err("invalid hex text from TDLib oracle".to_owned());
    }
    let bytes = (0..text_line.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text_line[index..index + 2], 16))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    let mut entities = lines.map(Entity::from_row).collect::<Result<Vec<_>, _>>()?;
    entities.sort_unstable();
    Ok((text, entities))
}

// The checked public constructor must accept these valid entity sets without
// changing either writer. Feed its exact output to the independent parser.
fn checked_markup(
    format: Format,
    text: &str,
    entities: &[MessageEntity],
) -> Result<String, TestCaseError> {
    let checked = Renderer::try_new(text, entities).map_err(|error| {
        TestCaseError::fail(format!("{format:?}: valid entity set rejected: {error}"))
    })?;
    let markup = format.render(&checked);
    prop_assert_eq!(
        &markup,
        &format.render(&Renderer::new(text, entities)),
        "{:?}: checked and legacy constructors differ",
        format
    );
    Ok(markup)
}

fn assert_roundtrip(batch: &mut Batch, case: &FormattedText) -> Result<(), TestCaseError> {
    let format = batch.format;
    let mut expected = case.entities.iter().map(Entity::expected).collect::<Vec<_>>();
    expected.sort_unstable();
    let rendered = checked_markup(format, &case.text, &case.entities)?;
    let actual = match batch.request(&rendered) {
        Ok(actual) => actual,
        Err(OracleError::Rejected(error)) => {
            return Err(TestCaseError::fail(format!(
                "{format:?}: TDLib rejected {rendered:?}: {error}"
            )));
        }
        Err(OracleError::Infrastructure(error)) => {
            panic!("{format:?}: oracle infrastructure: {error}")
        }
    };
    prop_assert_eq!(&actual.0, &case.text, "{:?}: rendered {:?}", format, rendered);
    prop_assert_eq!(&actual.1, &expected, "{:?}: rendered {:?}", format, rendered);
    Ok(())
}

fn run_cases(
    format: Format,
    cases: u32,
    seed: u64,
    strategy: impl Strategy<Value = FormattedText>,
) {
    let cases = std::env::var("TDLIB_ORACLE_CASES").map_or(cases, |raw| {
        raw.parse::<std::num::NonZeroU32>()
            .expect("TDLIB_ORACLE_CASES must be a positive u32")
            .get()
    });
    let seed = std::env::var("TDLIB_ORACLE_SEED")
        .map_or(seed, |raw| raw.parse::<u64>().expect("TDLIB_ORACLE_SEED must be a decimal u64"));
    eprintln!("{format:?}: {cases} cases with seed {seed}");
    let batch = RefCell::new(Batch::new(format));
    let mut runner = TestRunner::new(ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let result = runner.run(&strategy, |case| assert_roundtrip(&mut batch.borrow_mut(), &case));
    batch.into_inner().finish().expect("close oracle worker");
    result.expect("semantic round-trip");
}

fn boundary_case() -> impl Strategy<Value = FormattedText> {
    let snippet = prop::collection::vec(
        prop::sample::select(vec![
            "🙂", "я", "e\u{301}", "x", "_", "*", "`", "|", "\\", ")", ".", "#",
        ]),
        1..8,
    )
    .prop_map(|v| v.concat());
    (snippet.clone(), snippet.clone(), snippet, 0usize..5, 1usize..5, 0u8..5, any::<bool>())
        .prop_map(|(a, b, c, x, step, layout, spaced)| {
            let kinds =
                [Kind::Bold, Kind::Italic, Kind::Underline, Kind::Strikethrough, Kind::Spoiler];
            let y = (x + step) % kinds.len();
            let separator = if spaced { " " } else { "" };
            let text = format!("🦀{a}{separator}{b}{separator}{c}");
            let a0 = 2;
            let a1 = a0 + a.encode_utf16().count();
            let b0 = a1 + separator.len();
            let b1 = b0 + b.encode_utf16().count();
            let c1 = b1 + separator.len() + c.encode_utf16().count();
            let (left, right) = match layout {
                0 => ((a0, a1), (b0, b1)),
                1 => ((a0, c1), (a0, b1)),
                2 => ((a0, c1), (b0, c1)),
                3 => ((a0, c1), (a0, c1)),
                _ => ((a0, c1), (b0, b1)),
            };
            let entities = vec![
                MessageEntity::new(kinds[x].clone(), left.0, left.1 - left.0),
                MessageEntity::new(kinds[y].clone(), right.0, right.1 - right.0),
            ];
            FormattedText { text, entities }
        })
}

#[test]
fn tdlib_markdown_generated_inline_boundaries() {
    run_cases(Format::MarkdownV2, 1024, 0x756_0697, boundary_case());
}

#[test]
fn tdlib_markdown_underscore_delimiters_keep_text_and_entity_ranges() {
    let mut batch = Batch::new(Format::MarkdownV2);
    let text = "🦀_é中";
    let len = text.encode_utf16().count();
    let outer = [
        Kind::Bold,
        Kind::Strikethrough,
        Kind::Spoiler,
        Kind::TextLink { url: "https://example.com/".parse().unwrap() },
    ];
    for (first, second) in [
        (Kind::Italic, Kind::Underline),
        (Kind::Underline, Kind::Italic),
        (Kind::Italic, Kind::Italic),
    ] {
        for ((start_a, len_a), (start_b, len_b)) in [
            ((0, 3), (3, 2)),         // adjacent, same boundary
            ((2, 1), (3, 2)),         // adjacent after a surrogate pair
            ((0, len), (2, len - 2)), // nested with shared right edge
            ((0, len), (0, 3)),       // nested with shared left edge
            ((0, len), (0, len)),     // exact shared edges
        ] {
            let adjacent = start_a + len_a == start_b;
            if first == second && !adjacent {
                continue;
            }
            let a = MessageEntity::new(first.clone(), start_a, len_a);
            let b = MessageEntity::new(second.clone(), start_b, len_b);
            for enclosing in std::iter::once(None).chain(outer.iter().cloned().map(Some)) {
                for (a, b) in [(a.clone(), b.clone()), (b.clone(), a.clone())] {
                    let mut entities = Vec::new();
                    if let Some(kind) = enclosing.clone() {
                        entities.push(MessageEntity::new(kind, 0, len));
                    }
                    entities.extend([a, b]);
                    assert_roundtrip(
                        &mut batch,
                        &FormattedText { text: text.to_owned(), entities },
                    )
                    .unwrap();
                }
            }
        }
    }
}

#[test]
fn tdlib_renderer_roundtrip_html() {
    run_cases(Format::Html, 128, 0x5444_4c49_4245_4e54, html_case());
}

// Italic/Underline currently add visible CRs (#157). The random Markdown
// grammar does not yet include them or fenced Pre.
#[test]
fn tdlib_renderer_roundtrip_markdown() {
    run_cases(Format::MarkdownV2, 1024, 0x5444_4c49_4245_4d44, markdown_case());
}

// Unicode Private Use Areas; the last two scalars of each supplementary
// plane are noncharacters, not private-use characters.
const PUA_RANGES: [(u32, u32); 3] =
    [(0xe000, 0xf8ff), (0xf0000, 0xffffd), (0x100000, 0x10fffd)];

// Numeric glyph mappings, not font files or artwork, from Nerd Fonts v3.5.1:
// https://github.com/ryanoasis/nerd-fonts/blob/b894ea7803af6aade63d60a4381e006098ec9c4d/glyphnames.json
const NERD_GLYPHS: [char; 7] = [
    '\u{e7a8}', // dev-rust
    '\u{e709}', // dev-github
    '\u{f17c}', // fa-linux
    '\u{f1617}', // md-language_rust
    '\u{f06a9}', // md-robot
    '\u{f408}', // oct-mark_github
    '\u{ea85}', // cod-terminal
];

fn private_use_scalar() -> impl Strategy<Value = char> {
    prop_oneof![
        (0xe000u32..=0xf8ff).prop_map(|value| char::from_u32(value).unwrap()),
        (0xf0000u32..=0xffffd).prop_map(|value| char::from_u32(value).unwrap()),
        (0x100000u32..=0x10fffd).prop_map(|value| char::from_u32(value).unwrap()),
        prop::sample::select(NERD_GLYPHS.to_vec()),
    ]
}

fn private_use_nested_case(before: char, inside: char, after: char) -> FormattedText {
    let prefix = format!("🦀{before}Ж");
    let body = format!("e\u{301}&{inside}_");
    let start = prefix.encode_utf16().count();
    let entities = vec![
        MessageEntity::bold(start, body.encode_utf16().count()),
        MessageEntity::new(Kind::Strikethrough, start + 3, inside.len_utf16()),
    ];
    FormattedText { text: format!("{prefix}{body}🪐{after}"), entities }
}

#[test]
fn tdlib_renderer_roundtrip_private_use_exhaustive() {
    // At most 64 separated bold entities per request. Each PUA scalar is
    // tested as plain text and as its own UTF-16 entity, not just as part of
    // a large formatted range. The ASCII separator prevents entity merging.
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        let mut covered = 0;
        for (first, last) in PUA_RANGES {
            for start in (first..=last).step_by(64) {
                let mut text = String::from("🦀Ж");
                let mut offset = 3;
                let mut entities = Vec::new();
                for value in start..=(start + 63).min(last) {
                    let glyph = char::from_u32(value).unwrap();
                    entities.push(MessageEntity::bold(offset, glyph.len_utf16()));
                    text.push(glyph);
                    text.push('a');
                    offset += glyph.len_utf16() + 1;
                    covered += 1;
                }
                text.push_str("e\u{301}🪐");
                let plain = FormattedText { text: text.clone(), entities: Vec::new() };
                let tagged = FormattedText { text, entities };
                for case in [&plain, &tagged] {
                    assert_roundtrip(&mut batch, case).unwrap_or_else(|error| {
                        panic!("{format:?}: PUA chunk starting U+{start:X}: {error}")
                    });
                }
            }
        }
        assert_eq!(covered, 137_468);
        batch.finish().unwrap();
    }
}

#[test]
fn tdlib_renderer_roundtrip_nerd_font_glyphs() {
    // Fixed glyph fixtures and all six endpoints; exercise the same scalar
    // before, inside and after nested entities, including astral offsets.
    let boundaries = PUA_RANGES
        .into_iter()
        .flat_map(|(first, last)| [first, last])
        .map(|value| char::from_u32(value).unwrap());
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        for glyph in NERD_GLYPHS.into_iter().chain(boundaries.clone()) {
            let case = private_use_nested_case(glyph, glyph, glyph);
            assert_roundtrip(&mut batch, &case)
                .unwrap_or_else(|error| panic!("{format:?}: U+{:X}: {error}", u32::from(glyph)));
        }
        batch.finish().unwrap();
    }
}

#[test]
fn tdlib_renderer_roundtrip_generated_private_use() {
    // Give each PUA region explicit weight instead of relying on the
    // distribution of arbitrary Unicode characters. Keep old seeds intact.
    for format in [Format::MarkdownV2, Format::Html] {
        let strategy = (private_use_scalar(), private_use_scalar(), private_use_scalar())
            .prop_map(|(before, inside, after)| private_use_nested_case(before, inside, after));
        run_cases(format, 1024, 0x5444_4c49_4250_5541, strategy);
    }
}

#[test]
fn tdlib_renderer_roundtrip_html_pre() {
    // Pre ranges each include a newline; only the second carries a language
    // payload.
    let text = "🦀first\n`\\&\nmid\nend🪐\nlast";
    let entities = [MessageEntity::pre(None, 8, 7), MessageEntity::pre(Some("rust".into()), 15, 6)];
    let rendered = checked_markup(Format::Html, text, &entities).unwrap();
    let mut expected = entities.iter().map(Entity::expected).collect::<Vec<_>>();
    expected.sort_unstable();
    let actual = Batch::new(Format::Html)
        .request(&rendered)
        .unwrap_or_else(|error| panic!("HTML: {error:?}; rendered = {rendered:?}"));
    assert_eq!(actual.0, text, "HTML: rendered = {rendered:?}");
    assert_eq!(actual.1, expected, "HTML: rendered = {rendered:?}");
}

#[test]
fn tdlib_html_attribute_whitespace_and_controls() {
    // Hunt R07 executed-differential cases: raw markup in exactly the
    // shape the standalone HTML helpers emit (quoted attribute values
    // with space/control/backtick/`(` verbatim; write_attribute escapes
    // only & < > "). Expected payloads are derived from the pinned
    // TDLib rev f10611ee rules: parse_html copies quoted attribute
    // values verbatim (decoding HTML entities), then
    // LinkManager::get_checked_link -> parse_url percent-encodes query
    // bytes <= 0x20 (uppercase %XX), trims trailing whitespace of the
    // query, keeps other bytes verbatim, and drops the entity when the
    // host part is invalid (space in host).
    let mut batch = Batch::new(Format::Html);
    let cases: &[(&str, &str, &[&str])] = &[
        (
            r#"<a href="https://example.com/a b">x</a>"#,
            "x",
            &["text_link 0 1 https://example.com/a%20b"],
        ),
        (
            "<a href=\"https://example.com/?x=1\t2\">x</a>",
            "x",
            &["text_link 0 1 https://example.com/?x=1%092"],
        ),
        (
            "<a href=\"https://example.com/a\u{1}b\">x</a>",
            "x",
            &["text_link 0 1 https://example.com/a%01b"],
        ),
        (
            r#"<a href="https://example.com/a`b">x</a>"#,
            "x",
            &["text_link 0 1 https://example.com/a`b"],
        ),
        (
            r#"<a href="https://example.com/a(b)">x</a>"#,
            "x",
            &["text_link 0 1 https://example.com/a(b)"],
        ),
        (
            r#"<a href="https://example.com/a ">x</a>"#,
            "x",
            &["text_link 0 1 https://example.com/a"],
        ),
        (
            "<a href=\"https://example.com/a\nb\">x</a>",
            "x",
            &["text_link 0 1 https://example.com/a%0Ab"],
        ),
        // Space in the host segment: checked link is empty, entity dropped,
        // label text preserved (both emission paths converge here).
        (r#"<a href="https://e x.com/">x</a>"#, "x", &[]),
    ];
    for (markup, text, rows) in cases {
        let (actual_text, actual_entities) = batch
            .request(markup)
            .unwrap_or_else(|error| panic!("HTML attr case {markup:?}: {error:?}"));
        let mut expected =
            rows.iter().map(|row| Entity::from_row(row).unwrap()).collect::<Vec<_>>();
        expected.sort_unstable();
        assert_eq!(actual_text, *text, "markup = {markup:?}");
        assert_eq!(actual_entities, expected, "markup = {markup:?}");
    }
    // Pre language containing a space round-trips through the class
    // attribute remainder (parse_html takes everything after
    // "language-" verbatim, no token split).
    assert_payload_rows(
        &mut batch,
        "code",
        &[MessageEntity::pre(Some("a b".into()), 0, 4)],
        &["pre 0 4 a b"],
    );
    batch.finish().unwrap();
}

fn assert_payload_rows(batch: &mut Batch, text: &str, entities: &[MessageEntity], rows: &[&str]) {
    let output = checked_markup(batch.format, text, entities).unwrap();
    let (actual_text, actual_entities) = batch
        .request(&output)
        .unwrap_or_else(|error| panic!("{:?}: {error:?}; output = {output:?}", batch.format));
    let mut expected = rows.iter().map(|row| Entity::from_row(row).unwrap()).collect::<Vec<_>>();
    expected.sort_unstable();
    assert_eq!(actual_text, text, "output = {output:?}");
    assert_eq!(actual_entities, expected, "output = {output:?}");
}

#[test]
fn tdlib_renderer_roundtrip_plain_text() {
    // Includes every reserved MarkdownV2 character, HTML delimiters and
    // literal entity syntax. Starting with an astral scalar also distinguishes
    // UTF-16 and byte offsets for the metadata-only case.
    let samples = [
        r"🦀@name _*[]()~`>#+-=|{}.!\ &<> &lt; &#62; &amp; 🪐",
        "🦀@name <b>not a tag</b>\n>not a quote",
        r"🦀@name \* \\ \[literal\](url)",
        "🦀@name e\u{301} \u{00a0} текст 🪐",
    ];
    let mention = MessageEntity::new(Kind::Mention, 2, 5);
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        for text in samples {
            for entities in [&[][..], std::slice::from_ref(&mention)] {
                assert_payload_rows(&mut batch, text, entities, &[]);
            }
        }
        batch.finish().unwrap();
    }
}

// All Unicode scalars except the C0 and C1 control ranges. Sample the
// valid domain directly so increasing the budget does not exhaust a global
// proptest rejection allowance. The literal alphabet still exercises TAB/LF.
const NON_CONTROL_SCALAR_RANGES: [std::ops::RangeInclusive<char>; 3] =
    [' '..='~', '\u{a0}'..='\u{d7ff}', '\u{e000}'..=char::MAX];

#[test]
fn plain_text_arbitrary_domain_is_exactly_non_control_scalars() {
    for scalar in (0..=u32::from(char::MAX)).filter_map(char::from_u32) {
        assert_eq!(
            NON_CONTROL_SCALAR_RANGES.iter().filter(|range| range.contains(&scalar)).count(),
            usize::from(!scalar.is_control()),
            "U+{:04X}",
            u32::from(scalar)
        );
    }
}

#[test]
fn tdlib_renderer_roundtrip_generated_plain_text() {
    // Weight literal syntax heavily so adjacent delimiters, escaping runs,
    // escapes that already look valid, and HTML entities occur frequently.
    let alphabet = "_*[]()~`>#+-=|{}.!\\&<;0129az\n\t🦀中é\u{301}\u{00a0}";
    let literal = prop::sample::select(alphabet.chars().collect::<Vec<_>>());
    let arbitrary = prop::char::ranges(NON_CONTROL_SCALAR_RANGES.to_vec().into());
    let strategy = prop::collection::vec(prop_oneof![5 => literal, 1 => arbitrary], 0..96)
        .prop_map(|chars| FormattedText {
            text: std::iter::once('🦀').chain(chars).chain(std::iter::once('🪐')).collect(),
            entities: Vec::new(),
        });

    for format in [Format::MarkdownV2, Format::Html] {
        run_cases(format, 1024, 0x5444_4c49_4250_4c4e, strategy.clone());
    }
}

#[test]
fn tdlib_renderer_roundtrip_date_time_formats() {
    // Official Bot API grammar: r|w?[dD]?[tT]?. Rows describe the pinned
    // TDLib FormattedDate public flags, not the renderer's markup.
    let mut cases = vec![(None, 0), (Some("r".to_owned()), 1)];
    for (week, week_flag) in [("", 0), ("w", 32)] {
        for (day, day_flag) in [("", 0), ("d", 8), ("D", 16)] {
            for (time, time_flag) in [("", 0), ("t", 2), ("T", 4)] {
                cases.push((Some(format!("{week}{day}{time}")), week_flag | day_flag | time_flag));
            }
        }
    }

    let text = "🦀then & 🪐now";
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        for unix_time in [1, 1_700_000_000, i64::from(i32::MAX)] {
            for (date_time_format, flags) in &cases {
                let entity = MessageEntity::new(
                    Kind::DateTime {
                        unix_time: Some(unix_time),
                        date_time_format: date_time_format.clone(),
                    },
                    2,
                    12,
                );
                let row = format!("date_time 2 12 {unix_time} {flags}");
                assert_payload_rows(&mut batch, text, &[entity], &[row.as_str()]);
            }
        }
        batch.finish().unwrap();
    }
}

#[test]
fn tdlib_renderer_roundtrip_ids() {
    // A real TextMention entity, not a text link constructed by text_mention_id().
    let user = User {
        id: UserId(123_456_789),
        is_bot: false,
        first_name: "Different from visible text".into(),
        last_name: None,
        username: None,
        language_code: None,
        is_premium: false,
        added_to_attachment_menu: false,
    };
    let text = "🦀Ada🪐";
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        // Digit-boundary IDs exercise numeric capacity sizing in both writers.
        for id in [1, 9, 10, 99, 100, user.id.0] {
            let mention =
                MessageEntity::text_mention(User { id: UserId(id), ..user.clone() }, 2, 5);
            let row = format!("text_mention 2 5 {id}");
            assert_payload_rows(&mut batch, text, &[mention], &[&row]);
        }
        batch.finish().unwrap();
    }

    let mut batch = Batch::new(Format::Html);
    let emoji = MessageEntity::custom_emoji(CustomEmojiId("5319016738882238329".into()), 2, 2);
    assert_payload_rows(&mut batch, "🦀🪐!", &[emoji], &["custom_emoji 2 2 5319016738882238329"]);
    batch.finish().unwrap();
}

#[test]
fn tdlib_renderer_roundtrip_custom_emoji_in_context() {
    // All placeholders are standard emoji. Include a BMP scalar, an astral
    // scalar and a joined emoji; plain prefixes/suffixes also exercise the
    // two markup escapings without changing the expected UTF-16 ranges.
    let mut cases = 0;
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        for prefix in ["Tea: ", "🦀[", "e\u{301} & "] {
            for (emoji, emoji_len) in [("⚡", 1), ("🪐", 2), ("👩‍💻", 5)] {
                for suffix in [" (today)", "] & tea", " 中"] {
                    let text = format!("{prefix}{emoji}{suffix}");
                    let offset = prefix.encode_utf16().count();
                    let id = "5319016738882238329";
                    let entity =
                        MessageEntity::custom_emoji(CustomEmojiId(id.into()), offset, emoji_len);
                    let row = format!("custom_emoji {offset} {emoji_len} {id}");
                    assert_payload_rows(&mut batch, &text, &[entity], &[row.as_str()]);
                    cases += 1;
                }
            }
        }
        batch.finish().unwrap();
    }
    assert_eq!(cases, 54);
}

#[test]
fn tdlib_renderer_roundtrip_multiline() {
    // Astral scalar before and inside the entity, with an internal newline.
    let text = "🦀before\nbold🪐\ncontinuation\nend";
    let entities = [MessageEntity::bold(9, 19)];
    let expected = entities.iter().map(Entity::expected).collect::<Vec<_>>();
    for format in [Format::MarkdownV2, Format::Html] {
        let rendered = checked_markup(format, text, &entities).unwrap();
        let actual = Batch::new(format)
            .request(&rendered)
            .unwrap_or_else(|error| panic!("{format:?}: {error:?}; rendered = {rendered:?}"));
        assert_eq!(actual.0, text, "{format:?}: rendered = {rendered:?}");
        assert_eq!(actual.1, expected, "{format:?}: rendered = {rendered:?}");
    }
}

#[test]
fn tdlib_renderer_roundtrip_blockquotes() {
    // TDLib includes the LF that ends a MarkdownV2 quote in its parsed span
    // (upstream fixture `">*abcd*\n"`), but not the LF after an HTML closing tag.
    // Specify the raw ranges for each format; compare the visible text exactly.
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        let before_blank_line = match format {
            Format::MarkdownV2 => "blockquote 9 15",
            Format::Html => "blockquote 9 14",
        };
        let adjacent = match format {
            Format::MarkdownV2 => ["blockquote 0 9", "expandable_blockquote 9 9"],
            Format::Html => ["blockquote 0 8", "expandable_blockquote 9 8"],
        };
        assert_payload_rows(
            &mut batch,
            "🦀before\nquote🪐\nsecond\n\nafter",
            &[MessageEntity::new(Kind::Blockquote, 9, 14), MessageEntity::bold(14, 2)],
            &[before_blank_line, "bold 14 2"],
        );
        assert_payload_rows(
            &mut batch,
            "🦀\nopen 🪐\nmore",
            &[MessageEntity::new(Kind::ExpandableBlockquote, 3, 12)],
            &["expandable_blockquote 3 12"],
        );
        assert_payload_rows(
            &mut batch,
            "normal🦀\nexpand🪐\nend",
            &[
                MessageEntity::new(Kind::Blockquote, 0, 8),
                MessageEntity::new(Kind::ExpandableBlockquote, 9, 8),
            ],
            &adjacent,
        );
        assert_payload_rows(
            &mut batch,
            "one🦀\n\nthree🪐",
            &[MessageEntity::new(Kind::Blockquote, 0, 14)],
            &["blockquote 0 14"],
        );
    }
}

#[test]
fn tdlib_markup_nested_quote_boundary_matrix() {
    // All entity ranges are computed on the original UTF-16 text, not on
    // renderer output. TDLib MarkdownV2 owns the quote's terminating LF;
    // the same LF in HTML is outside the closing tag.
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        for prefix in ["", "🦀before\n", "e\u{301} & before\n\n"] {
            for body in ["🪐", "e\u{301}", "👩‍💻"] {
                for (kind, tag) in [
                    (Kind::Blockquote, "blockquote"),
                    (Kind::ExpandableBlockquote, "expandable_blockquote"),
                ] {
                    for suffix in ["", "\nafter", "\n\nafter"] {
                        let text = format!("{prefix}left & <\n{body} [right]{suffix}");
                        let start = prefix.encode_utf16().count();
                        let inner_start = start + "left & <\n".encode_utf16().count();
                        let inner_len = body.encode_utf16().count();
                        let outer_len = inner_start - start + inner_len + " [right]".len();
                        let parsed_len = outer_len
                            + usize::from(
                                matches!(format, Format::MarkdownV2) && !suffix.is_empty(),
                            );
                        let rows = [
                            format!("{tag} {start} {parsed_len}"),
                            format!("bold {inner_start} {inner_len}"),
                        ];
                        assert_payload_rows(
                            &mut batch,
                            &text,
                            &[
                                MessageEntity::new(kind.clone(), start, outer_len),
                                MessageEntity::bold(inner_start, inner_len),
                            ],
                            &[&rows[0], &rows[1]],
                        );
                    }
                }
            }
        }
        batch.finish().unwrap();
    }
}

#[test]
fn tdlib_link_helpers_distinguish_plain_and_formatted_labels() {
    // Upstream teloxide #1342: the MarkdownV2 helper accepts anchor markup;
    // the HTML helper escapes a plain anchor itself. Both must preserve the
    // literal text, the destination, and the UTF-16 length in their plain mode.
    use teloxide::utils::{html, markdown};

    const URL: &str = "https://example.com/report?x=y&n=2";
    const PLAIN: &str = "🪐 Report?x=y & [notes]";
    const STYLED: &str = "🪐 Report";
    for (format, rendered) in [
        (Format::MarkdownV2, markdown::link(URL, &markdown::escape(PLAIN))),
        (Format::Html, html::link(URL, PLAIN)),
    ] {
        let expected = Entity::from_row(&format!("text_link 0 23 {URL}")).unwrap();
        assert_eq!(one_shot(format, &rendered).unwrap(), (PLAIN.to_owned(), vec![expected]));
    }

    let rendered = markdown::link(URL, &markdown::bold(STYLED));
    let expected = vec![
        Entity::from_row("bold 0 9").unwrap(),
        Entity::from_row(&format!("text_link 0 9 {URL}")).unwrap(),
    ];
    assert_eq!(one_shot(Format::MarkdownV2, &rendered).unwrap(), (STYLED.to_owned(), expected));
}

#[test]
fn tdlib_quotes_can_own_their_terminating_line_feed() {
    // TDLib can return an entity including the final LF. It is not a
    // continuation: a following plain or adjacent quoted line is independent.
    for format in [Format::MarkdownV2, Format::Html] {
        let mut batch = Batch::new(format);
        for (kind, tag) in [
            (Kind::Blockquote, "blockquote"),
            (Kind::ExpandableBlockquote, "expandable_blockquote"),
        ] {
            let blank_row = format!("{tag} 0 5");
            assert_payload_rows(
                &mut batch,
                "one\n\nplain",
                &[MessageEntity::new(kind.clone(), 0, 5)],
                &[&blank_row],
            );
            let mut entities = vec![MessageEntity::new(kind, 0, 6), MessageEntity::bold(3, 2)];
            let quote = format!("{tag} 0 6");
            let mut rows = vec![quote.as_str(), "bold 3 2"];
            assert_payload_rows(&mut batch, "one🪐\nplain", &entities, &rows);
            assert_payload_rows(&mut batch, "one🪐\n", &entities, &rows);
            entities.push(MessageEntity::new(Kind::Blockquote, 6, 4));
            rows.push("blockquote 6 4");
            assert_payload_rows(&mut batch, "one🪐\nnext", &entities, &rows);
        }
        batch.finish().unwrap();
    }
}

#[test]
fn tdlib_standalone_quote_helpers_preserve_owned_line_feed() {
    use teloxide::utils::{html, markdown};

    type Wrap = fn(&str) -> String;
    for (format, cases) in [
        (
            Format::MarkdownV2,
            [
                ("blockquote", markdown::blockquote as Wrap),
                ("expandable_blockquote", markdown::expandable_blockquote as Wrap),
            ],
        ),
        (
            Format::Html,
            [
                ("blockquote", html::blockquote as Wrap),
                ("expandable_blockquote", html::expandable_blockquote as Wrap),
            ],
        ),
    ] {
        let bold = match format {
            Format::MarkdownV2 => markdown::bold("🪐"),
            Format::Html => html::bold("🪐"),
        };
        let mut batch = Batch::new(format);
        for (kind, wrap) in cases {
            assert_eq!(batch.request(&wrap("")).unwrap(), (String::new(), vec![]));
            for (body, visible, nested) in [
                ("\n".to_owned(), "\n", false),
                (format!("one{bold}\n"), "one🪐\n", true),
                (format!("one{bold}\n\n"), "one🪐\n\n", true),
            ] {
                let wire = format!("{}plain", wrap(&body));
                let (text, entities) = batch.request(&wire).unwrap();
                let mut expected =
                    vec![Entity::from_row(&format!("{kind} 0 {}", visible.encode_utf16().count()))
                        .unwrap()];
                if nested {
                    expected.push(Entity::from_row("bold 3 2").unwrap());
                }
                expected.sort_unstable();
                assert_eq!(text, format!("{visible}plain"), "{wire:?}");
                assert_eq!(entities, expected, "{wire:?}");
            }
        }
        batch.finish().unwrap();
    }
}

#[test]
fn tdlib_batch_keeps_case_boundaries_after_rejection() {
    let mut batch = Batch::new(Format::MarkdownV2);
    for case in ["", "🦀*bold*\r\nsecond\n", "open *markup", "a\n\nb*ok*"] {
        let actual = batch.request(case);
        assert_eq!(actual, one_shot(Format::MarkdownV2, case), "{case:?}");
        if case == "open *markup" {
            assert!(matches!(actual, Err(OracleError::Rejected(_))));
        } else {
            assert!(actual.is_ok(), "{actual:?}");
        }
    }
    batch.finish().unwrap();
}

#[test]
fn tdlib_batch_rotates_worker_by_age_and_request_count() {
    let mut batch = Batch::new(Format::MarkdownV2);
    let parsed = batch.request("*abc*").unwrap();
    assert_eq!(batch.raw.remaining, REQUESTS_PER_WORKER - 1);

    batch.raw.remaining = 1;
    batch.raw.worker.as_mut().unwrap().started -= ROTATE_AFTER;
    assert_eq!(batch.request("*abc*").unwrap(), parsed);
    assert_eq!(batch.raw.remaining, REQUESTS_PER_WORKER - 1);

    batch.raw.remaining = 0;
    assert_eq!(batch.request("*abc*").unwrap(), parsed);
    assert_eq!(batch.raw.remaining, REQUESTS_PER_WORKER - 1);
    batch.finish().unwrap();
}

#[test]
fn tdlib_batch_rejects_malformed_transport() {
    for frame in [&[0][..], &[0, 0, 0, 2, b'x'], &[0, 1, 0, 1]] {
        let mut child = oracle_command()
            .unwrap()
            .arg("--batch")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(frame).unwrap();
        let result = child.wait_with_output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{frame:?}: {result:?}");
        assert!(result.stdout.is_empty(), "{frame:?}: {result:?}");
    }
}

#[test]
#[ignore = "same-input throughput benchmark; run alone"]
fn tdlib_batch_throughput() {
    use std::time::Instant;

    let format = Format::MarkdownV2;
    let mut runner = TestRunner::new(ProptestConfig {
        rng_seed: RngSeed::Fixed(0x5444_4c49_4245_4d44),
        ..ProptestConfig::default()
    });
    let strategy = markdown_case();
    let cases: Vec<_> = (0..1024)
        .map(|_| {
            let case = strategy.new_tree(&mut runner).unwrap().current();
            format.render(&Renderer::new(&case.text, &case.entities))
        })
        .collect();
    let start = Instant::now();
    let expected: Vec<_> = cases.iter().map(|case| one_shot(format, case).unwrap()).collect();
    let one_shot_elapsed = start.elapsed();
    let start = Instant::now();
    let mut batch = Batch::new(format);
    for (case, expected) in cases.iter().zip(expected) {
        assert_eq!(batch.request(case).unwrap(), expected);
    }
    batch.finish().unwrap();
    let batch_elapsed = start.elapsed();
    println!(
        "{} identical cases: one-shot {:.3}s, batch {:.3}s, {:.1}x speedup",
        cases.len(),
        one_shot_elapsed.as_secs_f64(),
        batch_elapsed.as_secs_f64(),
        one_shot_elapsed.as_secs_f64() / batch_elapsed.as_secs_f64()
    );
}
