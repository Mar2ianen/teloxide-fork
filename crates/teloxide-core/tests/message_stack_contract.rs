use teloxide_core::types::{Message, MessageKind};

fn nested_json(depth: usize) -> String {
    let mut inner = r#"{"message_id":1,"date":1700000000,"chat":{"id":1,"type":"private","first_name":"A"},"from":{"id":1,"is_bot":false,"first_name":"A"},"text":"level-0"}"#.to_owned();
    for level in 1..=depth {
        inner = format!(
            r#"{{"message_id":{},"date":1700000000,"chat":{{"id":1,"type":"private","first_name":"A"}},"from":{{"id":1,"is_bot":false,"first_name":"A"}},"reply_to_message":{inner},"text":"level-{level}"}}"#,
            level + 1
        );
    }
    inner
}

const PINNED_JSON: &str = r#"{"message_id":9,"date":1700000000,"chat":{"id":1,"type":"private","first_name":"A"},"from":{"id":1,"is_bot":false,"first_name":"A"},"pinned_message":{"message_id":3,"date":1700000000,"chat":{"id":1,"type":"private","first_name":"A"},"from":{"id":1,"is_bot":false,"first_name":"A"},"text":"pinned"}}"#;

const PHOTO_JSON: &str = r#"{"message_id":5,"date":1700000000,"chat":{"id":1,"type":"private","first_name":"A"},"from":{"id":1,"is_bot":false,"first_name":"A"},"photo":[{"file_id":"f","file_unique_id":"u","width":10,"height":20,"file_size":123}]}"#;

const PROBE_FIXTURES: [&str; 5] = ["ordinary", "photo", "pinned", "nested30", "nested100"];

fn probe_fixture_json(fixture: &str) -> String {
    match fixture {
        "ordinary" => nested_json(0),
        "photo" => PHOTO_JSON.to_owned(),
        "pinned" => PINNED_JSON.to_owned(),
        "nested30" => nested_json(30),
        "nested100" => nested_json(100),
        other => panic!("unknown stack probe fixture {other:?}"),
    }
}

#[test]
fn message_deserialize_grows_stack_for_deep_reply_chains() {
    // Regression guard for #326 measurements: pre-fix, an ordinary
    // message needed ~0.9 MiB of stack in debug builds and nested
    // reply chains overflowed the default 8 MiB thread stack at
    // depth ~10 (debug). Conversions now grow the stack via
    // `stacker`, so fixtures decode, walk, and drop on a 512 KiB
    // thread (pre-fix ordinary alone needed ~0.9 MiB).
    fn run_on_small_stack<T: Send + 'static>(
        json: String,
        check: impl FnOnce(&Message) -> T + Send + 'static,
    ) -> T {
        std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || {
                let message: Message = serde_json::from_str(&json).unwrap();
                let checked = check(&message);
                // Drop on the constrained stack, not the test thread:
                // recursive drop of deep reply chains is part of the
                // measured surface.
                drop(message);
                checked
            })
            .unwrap()
            .join()
            .unwrap()
    }

    // Ordinary + deep reply chain: complete depth and every
    // distinct per-level payload must survive (not just outer id).
    for depth in [0_usize, 30] {
        let walked = run_on_small_stack(nested_json(depth), |message| {
            let mut levels = Vec::new();
            let mut current = Some(message);
            while let Some(m) = current {
                levels.push((m.id.0, m.text().unwrap_or_default().to_owned()));
                current = m.reply_to_message();
            }
            levels
        });
        let expected: Vec<(i32, String)> =
            (0..=depth).rev().map(|level| (level as i32 + 1, format!("level-{level}"))).collect();
        assert_eq!(walked, expected, "depth {depth}");
    }

    // Service variant (pinned) on the small stack.
    let is_pinned = run_on_small_stack(PINNED_JSON.to_owned(), |message| {
        matches!(message.kind(), MessageKind::Pinned(_))
    });
    assert!(is_pinned);

    // Media variant (photo) on the small stack.
    let has_photo = run_on_small_stack(PHOTO_JSON.to_owned(), |message| message.photo().is_some());
    assert!(has_photo);
}

/// #326 real peak-stack probe (subprocess child; never run directly
/// except through `stack_threshold_sweep`).
///
/// Isolation is mandatory: a stack overflow aborts the whole process
/// (SIGSEGV/SIGABRT), so the sweep must not run the constrained decode
/// in-process. This child reads `STACK_PROBE_KIB` and
/// `STACK_PROBE_FIXTURE` from the environment, spawns one thread with
/// exactly that stack size, decodes + walks + drops the fixture on it,
/// and prints a `STACK_PROBE_OK ...` marker. Overflow kills the child
/// before the marker; the parent treats any non-zero/signal exit or
/// missing marker as "below threshold".
///
/// Stacker caveat (verified 2026-12-15): production `MessageKind`
/// deserialization wraps the decode in
/// `stacker::maybe_grow(1024 * 1024, 4 * 1024 * 1024, ..)` at
/// `message.rs:299` (`Update` uses 256 KiB / 1 MiB at `update.rs:82`).
/// With stacker active, the minimal surviving thread stack therefore
/// measures the red-zone logic plus the initial frame that reaches the
/// `maybe_grow` check -- NOT the raw decode frame, and NOT total peak
/// usage including the grown 4 MiB segments. Total peak including
/// grown segments is still not instrumented anywhere. To approximate
/// the raw frame, the sweep was also run against a throwaway mutant
/// worktree with the `maybe_grow` wrapper removed (never committed);
/// see the size-report doc below for both numbers.
#[test]
#[ignore = "subprocess probe child for stack_threshold_sweep; run via the sweep parent"]
fn stack_probe_child() {
    let kib = match std::env::var("STACK_PROBE_KIB").map(|v| v.parse::<usize>()) {
        Ok(Ok(kib)) => kib,
        _ => {
            eprintln!("STACK_PROBE_SKIP STACK_PROBE_KIB unset or invalid");
            return;
        }
    };
    let fixture = std::env::var("STACK_PROBE_FIXTURE").unwrap_or_else(|_| "ordinary".to_owned());
    let json = probe_fixture_json(&fixture);
    let handle = std::thread::Builder::new()
        .stack_size(kib * 1024)
        .spawn(move || match serde_json::from_str::<Message>(&json) {
            Ok(message) => {
                let mut levels = 0_usize;
                let mut innermost = String::new();
                let mut current = Some(&message);
                while let Some(m) = current {
                    levels += 1;
                    innermost = m.text().unwrap_or_default().to_owned();
                    current = m.reply_to_message();
                }
                let outcome = format!(
                    "decoded levels={levels} innermost={innermost:?} has_photo={} is_pinned={}",
                    message.photo().is_some(),
                    matches!(message.kind(), MessageKind::Pinned(_))
                );
                drop(message);
                outcome
            }
            Err(error) => {
                let mut text = error.to_string();
                text.truncate(120);
                format!("error {text}")
            }
        })
        .expect("spawn probe thread");
    match handle.join() {
        Ok(outcome) => {
            println!("STACK_PROBE_OK fixture={fixture} kib={kib} outcome={outcome}");
        }
        Err(_) => panic!("STACK_PROBE_JOIN_ERR fixture={fixture} kib={kib}"),
    }
}

/// #326 threshold sweep parent (ignored measurement, not a gate).
///
/// For each fixture, spawns the current test binary as
/// `stack_probe_child` subprocesses with growing `STACK_PROBE_KIB`
/// (doubling 64 KiB..8 MiB, then binary refinement to 16 KiB
/// granularity) and reports the minimal surviving thread stack. One
/// profile per invocation -- the sweep runs in whichever profile this
/// test binary was built, so run both separately:
///
/// ```text
/// TMPDIR=<abs tmp> cargo test -p teloxide-core --test message_stack_contract \
///   stack_threshold_sweep -- --ignored --nocapture
/// TMPDIR=<abs tmp> cargo test -p teloxide-core --release --test message_stack_contract \
///   stack_threshold_sweep -- --ignored --nocapture
/// ```
///
/// Bounded work: <= 8 doubling probes + <= 8 refinement probes per
/// fixture, 5 fixtures, 20 s timeout per child probe. Nothing cached.
#[test]
#[ignore = "measurement sweep for #326; run explicitly, per profile"]
fn stack_threshold_sweep() {
    use std::{
        io::Read as _,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    // Safety: never let a probe child recurse into a sweep.
    if std::env::var_os("STACK_PROBE_CHILD").is_some() {
        return;
    }

    fn probe(exe: &std::path::Path, fixture: &str, kib: usize) -> Option<String> {
        let mut child = Command::new(exe)
            .args(["--exact", "stack_probe_child", "--ignored", "--nocapture", "--test-threads=1"])
            .env("STACK_PROBE_CHILD", "1")
            .env("STACK_PROBE_KIB", kib.to_string())
            .env("STACK_PROBE_FIXTURE", fixture)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                Err(_) => return None,
            }
        };
        let mut out = String::new();
        let mut err = String::new();
        if let Some(mut pipe) = child.stdout.take() {
            let _ = pipe.read_to_string(&mut out);
        }
        if let Some(mut pipe) = child.stderr.take() {
            let _ = pipe.read_to_string(&mut err);
        }
        if !status.success() {
            return None;
        }
        out.lines()
            .chain(err.lines())
            .find(|line| line.contains("STACK_PROBE_OK"))
            .map(ToOwned::to_owned)
    }

    let exe = std::env::current_exe().expect("current test binary path");
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    for fixture in PROBE_FIXTURES {
        let mut probes = 0_usize;
        let mut failing: Option<usize> = None;
        let mut passing: Option<(usize, String)> = None;
        for kib in [64_usize, 128, 256, 512, 1024, 2048, 4096, 8192] {
            probes += 1;
            match probe(&exe, fixture, kib) {
                Some(line) => {
                    passing = Some((kib, line));
                    break;
                }
                None => failing = Some(kib),
            }
        }
        let (minimal, outcome) = match (failing, &passing) {
            (_, None) => ("NONE<=8192KiB".to_owned(), String::new()),
            (None, Some((kib, line))) => (format!("<={kib}KiB"), line.clone()),
            (Some(mut lo), Some((mut hi, line))) => {
                let mut hi_line = line.clone();
                while hi - lo > 16 {
                    let mut mid = ((lo + hi) / 2) & !15;
                    if mid <= lo {
                        mid = lo + 16;
                    }
                    if mid >= hi {
                        break;
                    }
                    probes += 1;
                    match probe(&exe, fixture, mid) {
                        Some(pass_line) => {
                            hi = mid;
                            hi_line = pass_line;
                        }
                        None => lo = mid,
                    }
                }
                (format!("{hi}KiB"), hi_line)
            }
        };
        println!(
            "stack_sweep fixture={fixture} profile={profile} minimal_surviving_stack={minimal} \
             probes={probes} marker={outcome}"
        );
    }
}

/// #326 measurement report (not a gate): prints `size_of` for the
/// decode-stack-relevant types so layout drift is visible in reviews.
/// Run explicitly:
/// `cargo test -p teloxide-core --test message_stack_contract -- --ignored
/// --nocapture`
///
/// Measured 2026-12-15 (release, Ryzen AI 9 H 365): Message 9,768 B,
/// MessageKind 8,928 B, MediaKind 3,968 B, Update 9,784 B. These are
/// Rust type sizes, NOT measured peak stack: the historical clippy
/// large-frame estimate (~600 KB at `message.rs:306`) is a
/// summed-temporaries estimate, and the 512 KiB-thread test above
/// proves stacker growth works for its fixtures without measuring
/// total peak usage (including grown segments). This report therefore
/// dispositions #326 as a layout report only; per BC-021-25, no
/// public boxing is justified by these sizes alone.
///
/// REAL peak-stack sweep (same date/host, subprocess-isolated
/// `stack_threshold_sweep`; minimal surviving thread stack, 16 KiB
/// granularity). With stacker this measures red-zone logic (1 MiB /
/// 4 MiB segments at `message.rs:299`) plus the initial frame, not
/// raw frame size or total peak including grown segments. The
/// no-stacker column is a throwaway mutant (wrapper removed, never
/// committed) approximating the raw frame:
///
/// | fixture | profile | with stacker | without (mutant) |
/// |---|---|---|---|
/// | ordinary | debug | 208 KiB | 992 KiB |
/// | ordinary | release | 96 KiB | 128 KiB |
/// | photo | debug | 208 KiB | 992 KiB |
/// | photo | release | 96 KiB | 144 KiB |
/// | pinned | debug | 208 KiB | 1,712 KiB |
/// | pinned | release | 96 KiB | 192 KiB |
/// | nested30 | debug | 256 KiB | >8,192 KiB |
/// | nested30 | release | 96 KiB | 2,784 KiB |
/// | nested100 | debug | 384 KiB | >8,192 KiB |
/// | nested100 | release | 144 KiB | >8,192 KiB |
///
/// size_of for reference: Message 9,768 B, MessageKind 8,928 B.
///
/// Disposition from the data: single-level raw decode frames are
/// modest (128-192 KiB release; ~1-1.7 MiB unoptimized debug), but
/// nesting multiplies them (~90 KiB/level release), exceeding an
/// 8 MiB stack by depth 100 without growth. The integrated
/// `stacker` growth already bounds that: with it, every fixture
/// (including depth 100, which fully decodes) survives on a
/// 96-384 KiB initial thread stack. Per BC-021-25, no public boxing
/// is justified: it would change the public API to fix a path the
/// stacker already handles. Residual limitation, stated plainly:
/// total peak stack *including grown 4 MiB stacker segments* is
/// still not instrumented -- the with-stacker column is the minimal
/// initial thread stack, not peak usage.
#[test]
#[ignore = "measurement report for #326; run explicitly"]
fn message_type_sizes_report() {
    use teloxide_core::types::{
        MediaKind, MessageCommon, UnknownMessageContent, Update, UpdateKind,
    };
    eprintln!(
        "message_stack_sizes,Message={},MessageKind={},MediaKind={},MessageCommon={},Update={},\
         UpdateKind={},UnknownMessageContent={}",
        size_of::<Message>(),
        size_of::<MessageKind>(),
        size_of::<MediaKind>(),
        size_of::<MessageCommon>(),
        size_of::<Update>(),
        size_of::<UpdateKind>(),
        size_of::<UnknownMessageContent>(),
    );
}
