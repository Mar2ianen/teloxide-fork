#![cfg(feature = "tdlib-oracle")]

use std::{
    cell::RefCell,
    io::{BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};

use proptest::{
    prelude::*,
    strategy::ValueTree,
    test_runner::{RngSeed, TestRunner},
};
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

    let url = (0u16..1000).prop_map(|id| Kind::TextLink {
        // Raw ) exercises escaping inside the link destination, not just label escaping.
        url: format!("https://example.com/{id}?left=)&right=%29").parse().unwrap(),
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

#[derive(Debug, PartialEq, Eq)]
enum OracleError {
    Rejected(String),
    Infrastructure(String),
}

impl From<std::io::Error> for OracleError {
    fn from(error: std::io::Error) -> Self {
        Self::Infrastructure(error.to_string())
    }
}

fn oracle_command() -> Result<Command, OracleError> {
    let binary = std::env::var_os("TDLIB_MARKDOWN_ORACLE").ok_or_else(|| {
        OracleError::Infrastructure(
            "TDLIB_MARKDOWN_ORACLE must point to the TDLib oracle executable".into(),
        )
    })?;
    // The test oracle is Linux-only. Limit blocked I/O and pathological parser
    // hangs.
    let mut command = Command::new("timeout");
    command.args(["-k", "1s", "15s"]).arg(binary);
    Ok(command)
}

const MAX_REQUEST: usize = 64 * 1024;
const MAX_RESPONSE: usize = 1024 * 1024;
const REQUESTS_PER_WORKER: usize = 4096;
// Rotate ahead of the hard timeout even when generating cases is the slow part.
const ROTATE_AFTER: Duration = Duration::from_secs(5);

struct Worker {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    started: Instant,
}

impl Worker {
    fn start(format: Format) -> Result<Self, OracleError> {
        let mut child = oracle_command()?
            .arg("--batch")
            .args(format.args())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().expect("piped oracle stdout"));
        Ok(Self { child, input, output, started: Instant::now() })
    }

    fn request(&mut self, rendered: &str) -> Result<Parsed, OracleError> {
        // Check before allocating or writing to the pipe.
        if rendered.len() > MAX_REQUEST {
            return Err(OracleError::Infrastructure("oversized oracle request".into()));
        }
        let input = self.input.as_mut().expect("live oracle input");
        input.write_all(&(rendered.len() as u32).to_be_bytes())?;
        input.write_all(rendered.as_bytes())?;
        input.flush()?;

        let mut header = [0; 5];
        self.output.read_exact(&mut header)?;
        let size = u32::from_be_bytes(header[1..].try_into().expect("four-byte size")) as usize;
        if size > MAX_RESPONSE {
            return Err(OracleError::Infrastructure("oversized oracle response".into()));
        }
        let mut payload = vec![0; size];
        self.output.read_exact(&mut payload)?;
        let payload = String::from_utf8(payload)
            .map_err(|error| OracleError::Infrastructure(error.to_string()))?;
        match header[0] {
            0 => parse_framed_response(&payload).map_err(OracleError::Infrastructure),
            1 => Err(OracleError::Rejected(payload)),
            status => Err(OracleError::Infrastructure(format!("unknown oracle status {status}"))),
        }
    }

    fn finish(mut self) -> Result<(), OracleError> {
        self.input.take();
        let status = self.child.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(OracleError::Infrastructure(format!("oracle worker exited with {status}")))
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.input.take();
        // Normally exits on EOF; the external deadline also bounds panic/unwind
        // cleanup.
        let _ = self.child.wait();
    }
}

struct Batch {
    format: Format,
    worker: Option<Worker>,
    remaining: usize,
}

impl Batch {
    fn new(format: Format) -> Self {
        Self { format, worker: None, remaining: 0 }
    }

    fn request(&mut self, rendered: &str) -> Result<Parsed, OracleError> {
        if self.remaining == 0
            || self.worker.as_ref().is_some_and(|worker| worker.started.elapsed() >= ROTATE_AFTER)
        {
            self.finish()?;
            self.worker = Some(Worker::start(self.format)?);
            self.remaining = REQUESTS_PER_WORKER;
        }
        self.remaining -= 1;
        self.worker.as_mut().expect("live oracle worker").request(rendered)
    }

    fn finish(&mut self) -> Result<(), OracleError> {
        self.remaining = 0;
        if let Some(worker) = self.worker.take() {
            worker.finish()?;
        }
        Ok(())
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

fn assert_roundtrip(batch: &mut Batch, case: &FormattedText) -> Result<(), TestCaseError> {
    let format = batch.format;
    let renderer = Renderer::new(&case.text, &case.entities);
    let mut expected = case.entities.iter().map(Entity::expected).collect::<Vec<_>>();
    expected.sort_unstable();
    let rendered = format.render(&renderer);
    let actual = match batch.request(&rendered) {
        Ok(actual) => actual,
        Err(OracleError::Rejected(error)) => {
            return Err(TestCaseError::fail(format!(
                "{format:?}: TDLib rejected {rendered:?}: {error}"
            )))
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

#[test]
fn tdlib_renderer_roundtrip_html() {
    run_cases(Format::Html, 128, 0x5444_4c49_4245_4e54, html_case());
}

// Italic/Underline currently add visible CRs (#157); Pre adds a visible newline
// after its closing fence. Neither is included in this Markdown grammar.
#[test]
fn tdlib_renderer_roundtrip_markdown() {
    run_cases(Format::MarkdownV2, 1024, 0x5444_4c49_4245_4d44, markdown_case());
}

#[test]
fn tdlib_renderer_roundtrip_html_pre() {
    // Pre ranges each include a newline; only the second carries a language
    // payload.
    let text = "🦀first\n`\\&\nmid\nend🪐\nlast";
    let entities = [MessageEntity::pre(None, 8, 7), MessageEntity::pre(Some("rust".into()), 15, 6)];
    let renderer = Renderer::new(text, &entities);
    let rendered = renderer.as_html();
    let mut expected = entities.iter().map(Entity::expected).collect::<Vec<_>>();
    expected.sort_unstable();
    let actual = Batch::new(Format::Html)
        .request(&rendered)
        .unwrap_or_else(|error| panic!("HTML: {error:?}; rendered = {rendered:?}"));
    assert_eq!(actual.0, text, "HTML: rendered = {rendered:?}");
    assert_eq!(actual.1, expected, "HTML: rendered = {rendered:?}");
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
        let actual = Batch::new(format)
            .request(&rendered)
            .unwrap_or_else(|error| panic!("{format:?}: {error:?}; rendered = {rendered:?}"));
        assert_eq!(actual.0, text, "{format:?}: rendered = {rendered:?}");
        assert_eq!(actual.1, expected, "{format:?}: rendered = {rendered:?}");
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
    assert_eq!(batch.remaining, REQUESTS_PER_WORKER - 1);

    batch.remaining = 1;
    batch.worker.as_mut().unwrap().started -= ROTATE_AFTER;
    assert_eq!(batch.request("*abc*").unwrap(), parsed);
    assert_eq!(batch.remaining, REQUESTS_PER_WORKER - 1);

    batch.remaining = 0;
    assert_eq!(batch.request("*abc*").unwrap(), parsed);
    assert_eq!(batch.remaining, REQUESTS_PER_WORKER - 1);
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
