#![cfg(feature = "tdlib-oracle")]

use std::{
    io::Write,
    process::{Command, Stdio},
};

use proptest::{prelude::*, test_runner::RngSeed};
use telegram_entity_proptest::FormattedText;
use teloxide::utils::render::Renderer;
use teloxide_core::types::{MessageEntity, MessageEntityKind as Kind};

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
    (0u16..1000).prop_map(|id| Kind::TextLink {
        url: format!("https://example.com/{id}?left=%29&right=2").parse().unwrap(),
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

    fn style(self) -> BoxedStrategy<Kind> {
        match self {
            Self::MarkdownV2 => prop_oneof![Just(Kind::Bold), link()].boxed(),
            Self::Html => {
                prop_oneof![Just(Kind::Bold), Just(Kind::Italic), Just(Kind::Underline), link()]
                    .boxed()
            }
        }
    }

    fn nested(self) -> BoxedStrategy<Kind> {
        match self {
            Self::MarkdownV2 => link().boxed(),
            Self::Html => prop_oneof![Just(Kind::Italic), Just(Kind::Underline), link()].boxed(),
        }
    }
}

// One-line, non-adjacent runs, including strictly contained (not coextensive)
// nested spans. On this base, MarkdownV2 italics/underline insert literal CRs
// that the pinned TDLib preserves, so only the HTML lane covers those kinds.
// The wider formatted_text() grammar is deliberately not filtered into either
// lane.
fn roundtrip_case(format: Format) -> impl Strategy<Value = FormattedText> {
    let run = (format.style(), text(), prop::option::of((format.nested(), text())), text());
    (text(), prop::collection::vec(run, 1..4)).prop_map(|(prefix, runs)| {
        let mut text = format!("🦀{prefix}");
        let mut entities = Vec::new();
        for (outer, leading, inner, trailing) in runs {
            text.push(' ');
            let start = text.encode_utf16().count();
            text.push_str(&leading);
            let mut nested = None;
            if let Some((kind, body)) = inner {
                let offset = text.encode_utf16().count();
                nested = Some(MessageEntity::new(kind, offset, body.encode_utf16().count()));
                text.push_str(&body);
            }
            text.push_str(&trailing);

            // Nested runs use a bold parent so links never contain links and styles
            // are never nested inside another instance of the same style.
            let outer = if nested.is_some() { Kind::Bold } else { outer };
            entities.push(MessageEntity::new(outer, start, text.encode_utf16().count() - start));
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

fn parse_with_tdlib(
    args: &[&str],
    rendered: &str,
    framed: bool,
) -> Result<(String, Vec<Entity>), String> {
    let binary = std::env::var_os("TDLIB_MARKDOWN_ORACLE").ok_or_else(|| {
        "TDLIB_MARKDOWN_ORACLE must point to the TDLib oracle executable".to_owned()
    })?;
    if !framed && rendered.contains('\n') {
        return Err("line-based TDLib oracle cannot receive embedded newlines".to_owned());
    }
    let mut child = Command::new(binary)
        .args(framed.then_some("--framed"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let write = {
        let mut stdin = child.stdin.take().expect("piped stdin");
        if framed {
            stdin.write_all(rendered.as_bytes())
        } else {
            writeln!(stdin, "{rendered}")
        }
    };
    let output = child.wait_with_output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!("{}: {}", output.status, String::from_utf8_lossy(&output.stderr)));
    }
    write.map_err(|error| error.to_string())?;
    let stdout = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
    let mut lines = stdout.split_terminator('\n');
    let text_line = lines.next().ok_or_else(|| "empty TDLib oracle output".to_owned())?;
    let text = if framed {
        if text_line.len() % 2 != 0 || !text_line.is_ascii() {
            return Err("invalid hex text from TDLib oracle".to_owned());
        }
        let bytes = (0..text_line.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&text_line[index..index + 2], 16))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        String::from_utf8(bytes).map_err(|error| error.to_string())?
    } else {
        text_line.to_owned()
    };
    let mut entities = lines.map(Entity::from_row).collect::<Result<Vec<_>, _>>()?;
    entities.sort_unstable();
    Ok((text, entities))
}

fn assert_roundtrip(format: Format, case: &FormattedText) -> Result<(), TestCaseError> {
    let renderer = Renderer::new(&case.text, &case.entities);
    let mut expected = case.entities.iter().map(Entity::expected).collect::<Vec<_>>();
    expected.sort_unstable();
    let rendered = format.render(&renderer);
    let actual = parse_with_tdlib(format.args(), &rendered, false).map_err(|error| {
        TestCaseError::fail(format!("{format:?}: {error}; rendered = {rendered:?}"))
    })?;
    prop_assert_eq!(&actual.0, &case.text, "{:?}: rendered {:?}", format, rendered);
    prop_assert_eq!(&actual.1, &expected, "{:?}: rendered {:?}", format, rendered);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        rng_seed: RngSeed::Fixed(0x5444_4c49_4245_4e54),
        // The seed is fixed; an actionable new failure belongs in a dedicated regression test.
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn tdlib_renderer_roundtrip_markdown(case in roundtrip_case(Format::MarkdownV2)) {
        assert_roundtrip(Format::MarkdownV2, &case)?;
    }

    #[test]
    fn tdlib_renderer_roundtrip_html(case in roundtrip_case(Format::Html)) {
        assert_roundtrip(Format::Html, &case)?;
    }
}

#[test]
fn tdlib_renderer_roundtrip_multiline() {
    // Astral scalar before and inside the entity, with an internal newline.
    let text = "🦀before\nbold🪐\ncontinuation\nend";
    let entities = [MessageEntity::bold(9, 19)];
    let renderer = Renderer::new(text, &entities);
    let expected = entities.iter().map(Entity::expected).collect::<Vec<_>>();
    for format in [Format::MarkdownV2, Format::Html] {
        let rendered = format.render(&renderer);
        let actual = parse_with_tdlib(format.args(), &rendered, true)
            .unwrap_or_else(|error| panic!("{format:?}: {error}; rendered = {rendered:?}"));
        assert_eq!(actual.0, text, "{format:?}: rendered = {rendered:?}");
        assert_eq!(actual.1, expected, "{format:?}: rendered = {rendered:?}");
    }
}
