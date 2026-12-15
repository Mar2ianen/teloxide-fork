//! GOAL #273 — transport fault matrix over a real loopback HTTP server.
//!
//! Each scripted response is delivered through the public `Bot` request
//! paths (JSON `getMe`, `getUpdates`, and multipart `sendPhoto`), and the
//! server records every request line: exactly one request must arrive per
//! call (core transport never retries on its own).
//!
//! Dispositions pinned here are *characterizations of current behavior*,
//! not endorsements. Two cells need an explicit maintainer decision
//! before any production change (see the #273 report):
//! - D1: any 5xx response sleeps `DELAY_ON_SERVER_ERROR` (10s) before the body
//!   is read. Polling backoff then stacks on any error; the Throttle compat
//!   adaptor stacks only on `RetryAfter` outcomes (other errors complete as
//!   failed without a sleep) — a cell not exercised here.
//! - D2: HTTP status is otherwise discarded, so `500` with a valid `ok:true`
//!   envelope currently returns `Ok`.
//!
//! Cell dispositions beyond the rows below:
//! - Malformed/unknown `parameters` decoding: covered by the existing unit
//!   matrix in `net/request.rs` (relied upon, not duplicated).
//! - Timeout before/after observable dispatch and in-flight cancellation:
//!   covered by `timeout_hint_contract.rs` for 200 responses; the
//!   timeout-vs-5xx-sleep and cancel-during-sleep cells are NOT RUN here
//!   (Workers diverges: its 17s request timeout wraps the sleep).
//! - Throttle/polling integration over HTTP (429 resend counts, polling offset
//!   on transport failure): NOT RUN here; scripted polling tests cover offsets
//!   for drop/ApiError exchanges.
//! - Non-UTF8 bodies and 4xx empty/non-JSON proxy pages: NOT RUN (200
//!   empty/non-JSON rows below only).
//! - Multipart 2xx-success and 5xx cells (any kind): NOT RUN; multipart parity
//!   below covers error classes only.
//! - Cells arriving with PR #792 (32 MiB streaming cap, non-UTF8 ->
//!   `Io(InvalidData)`): NOT RUN on this base; the cap cell needs an `Io` class
//!   in `classify` when it lands.
//! - Workers `cfg` seam: NOT RUN (no native-runnable target).
//!
//! The server records request lines only (method + count), not bodies or
//! polling offsets; sequential spec consumption makes an illicit retry
//! desync every later classification, which is how no-retry is asserted.

mod support;

use std::{
    io::Write,
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use teloxide_core::{
    prelude::*,
    types::{ChatId, FileId, InputFile, Seconds},
    ApiError, RequestError,
};

#[derive(Clone, Debug)]
struct Spec {
    status: u16,
    body: String,
    /// Write fewer bytes than the announced Content-Length, then close.
    truncate: bool,
}

impl Spec {
    fn new(status: u16, body: &str) -> Self {
        Self { status, body: body.to_owned(), truncate: false }
    }

    fn truncated(status: u16, partial: &str) -> Self {
        Self { status, body: partial.to_owned(), truncate: true }
    }
}

const USER_OK: &str = r#"{"ok":true,"result":{"id":1,"is_bot":true,"first_name":"T","username":"tbot","can_join_groups":true,"can_read_all_group_messages":false,"supports_inline_queries":false,"needs_inline_query_location":false,"can_connect_to_business":false,"supports_guest_queries":false,"supports_join_request_queries":false,"has_topics_enabled":false,"allows_users_to_create_topics":false,"has_topic_sidebar":false,"can_manage_bots":false,"has_main_web_app":false}}"#;
const UPDATES_OK: &str = r#"{"ok":true,"result":[]}"#;
const BLOCKED: &str =
    r#"{"ok":false,"error_code":403,"description":"Forbidden: bot was blocked by the user"}"#;
const BAD_REQUEST: &str =
    r#"{"ok":false,"error_code":400,"description":"Bad Request: test matrix"}"#;
const RETRY: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":7}}"#;

fn status_line(status: u16) -> &'static str {
    match status {
        200 => "200 OK",
        400 => "400 Bad Request",
        403 => "403 Forbidden",
        429 => "429 Too Many Requests",
        500 => "500 Internal Server Error",
        502 => "502 Bad Gateway",
        other => panic!("unmapped status {other} in test matrix"),
    }
}

/// Starts a scripted loopback server; returns (api_url, request_lines).
fn start(specs: Vec<Spec>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let api_url = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_worker = Arc::clone(&seen);
    thread::spawn(move || {
        for spec in specs {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err)
                        if err.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(err) => panic!("accept: {err}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            stream.set_write_timeout(Some(Duration::from_secs(10))).unwrap();
            let request = support::read_http_request(&mut stream);
            let text = String::from_utf8_lossy(&request);
            let first_line = text.lines().next().unwrap_or("").to_owned();
            seen_worker.lock().unwrap().push(first_line);
            let announced = if spec.truncate { spec.body.len() + 64 } else { spec.body.len() };
            let _ = write!(
                stream,
                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{}",
                status_line(spec.status),
                announced,
                spec.body
            );
            let _ = stream.flush();
            // Dropping `stream` here closes the connection; for the
            // truncated case the client sees fewer bytes than announced.
        }
    });
    (api_url, seen)
}

fn bot(api_url: &str) -> Bot {
    let client =
        reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(35)).build().unwrap();
    Bot::with_client("123:test", client).set_api_url(api_url.parse().unwrap())
}

/// Client without a request timeout, for the paused-clock test: a reqwest
/// timeout timer competes with the paused-clock auto-advance and fires
/// first (observed: `Network(TimedOut)` on the first 5xx).
fn bot_no_timeout(api_url: &str) -> Bot {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    Bot::with_client("123:test", client).set_api_url(api_url.parse().unwrap())
}

/// Asserts the *total* request count. Per-call counts are enforced
/// indirectly: specs are consumed sequentially, so a retry would desync
/// every later classification.
fn assert_one_request_each(seen: &Arc<Mutex<Vec<String>>>, expected_total: usize) {
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), expected_total, "one HTTP request per call, got: {seen:?}");
}

#[derive(Debug, PartialEq)]
enum Class {
    Ok,
    Api,
    RetryAfter(Seconds),
    InvalidJson,
    Network,
}

fn classify<T: std::fmt::Debug>(result: &Result<T, RequestError>) -> Class {
    match result {
        Ok(_) => Class::Ok,
        Err(RequestError::Api(_)) => Class::Api,
        Err(RequestError::RetryAfter(seconds)) => Class::RetryAfter(*seconds),
        Err(RequestError::MigrateToChatId(_)) => Class::Api,
        Err(RequestError::InvalidJson { .. }) => Class::InvalidJson,
        Err(RequestError::Network(_)) => Class::Network,
        Err(other) => panic!("unexpected error class: {other:?} ({other})"),
    }
}

#[tokio::test]
async fn fault_matrix_non_5xx_json_and_getupdates() {
    // (spec for getMe, spec for getUpdates, expected class for each)
    let rows: Vec<(Spec, Spec, Class, Class)> = vec![
        (Spec::new(200, USER_OK), Spec::new(200, UPDATES_OK), Class::Ok, Class::Ok),
        (Spec::new(200, BAD_REQUEST), Spec::new(200, BAD_REQUEST), Class::Api, Class::Api),
        (Spec::new(403, BLOCKED), Spec::new(403, BLOCKED), Class::Api, Class::Api),
        (Spec::new(400, BAD_REQUEST), Spec::new(400, BAD_REQUEST), Class::Api, Class::Api),
        (
            Spec::new(429, RETRY),
            Spec::new(429, RETRY),
            Class::RetryAfter(Seconds::from_seconds(7)),
            Class::RetryAfter(Seconds::from_seconds(7)),
        ),
        (Spec::new(200, ""), Spec::new(200, ""), Class::InvalidJson, Class::InvalidJson),
        (
            Spec::new(200, "proxy error page"),
            Spec::new(200, "proxy error page"),
            Class::InvalidJson,
            Class::InvalidJson,
        ),
        (
            Spec::new(200, r#"{"ok":true}"#),
            Spec::new(200, r#"{"ok":true}"#),
            Class::InvalidJson,
            Class::InvalidJson,
        ),
        (
            Spec::truncated(200, r#"{"ok":true,"result":{"id":1"#),
            Spec::truncated(200, r#"{"ok":true,"result":[["#),
            Class::Network,
            Class::Network,
        ),
    ];
    let mut specs = Vec::new();
    for (me, updates, _, _) in &rows {
        specs.push(me.clone());
        specs.push(updates.clone());
    }
    // Positional-array envelopes (D3): characterized, see report.
    specs.push(Spec::new(200, "[true,[]]"));
    specs.push(Spec::new(200, "[true,[]]"));

    let (url, seen) = start(specs);
    let bot = bot(&url);
    for (spec, _, want_me, want_updates) in &rows {
        let me_result = bot.get_me().await;
        if spec.status == 403 {
            // Exact variant, not just the Api class.
            assert!(
                matches!(me_result, Err(RequestError::Api(ApiError::BotBlocked))),
                "403 blocked envelope must map to BotBlocked, got {me_result:?}"
            );
        }
        assert_eq!(
            classify(&me_result),
            *want_me,
            "getMe status={} body={:?}",
            spec.status,
            spec.body
        );
        let got_updates = classify(&bot.get_updates().await);
        assert_eq!(
            got_updates, *want_updates,
            "getUpdates status={} body={:?}",
            spec.status, spec.body
        );
    }
    // D3 settled: positional-array envelopes are rejected on both paths
    // (the ordinary path has an explicit guard; the getUpdates raw
    // envelope likewise does not accept a sequence form).
    assert_eq!(classify(&bot.get_me().await), Class::InvalidJson);
    assert_eq!(classify(&bot.get_updates().await), Class::InvalidJson);
    assert_one_request_each(&seen, rows.len() * 2 + 2);
}

#[tokio::test]
async fn fault_matrix_non_5xx_multipart_matches_json_classes() {
    let specs = vec![
        Spec::new(403, BLOCKED),
        Spec::new(429, RETRY),
        Spec::new(200, "not json"),
        Spec::truncated(200, r#"{"ok":false"#),
    ];
    let (url, seen) = start(specs);
    let bot = bot(&url);
    let photo =
        || bot.send_photo(InputFile::file_id(FileId("fixture".to_owned()))).chat_id(ChatId(1));
    assert_eq!(classify(&photo().await), Class::Api);
    assert_eq!(classify(&photo().await), Class::RetryAfter(Seconds::from_seconds(7)));
    assert_eq!(classify(&photo().await), Class::InvalidJson);
    assert_eq!(classify(&photo().await), Class::Network);
    assert_one_request_each(&seen, 4);
}

#[tokio::test(flavor = "current_thread")]
async fn fault_matrix_5xx_under_paused_clock() {
    tokio::time::pause();
    let specs = vec![
        Spec::new(500, BAD_REQUEST),
        Spec::new(500, USER_OK),
        Spec::new(500, ""),
        Spec::truncated(502, r#"{"ok":false"#),
    ];
    let (url, seen) = start(specs);
    let bot = bot_no_timeout(&url);
    // Order: 500+error envelope -> Api; 500+ok:true -> Ok (D2,
    // characterized, needs disposition); 500+empty -> InvalidJson;
    // 502 truncated -> Network (ambiguous delivery, no core retry).
    // Every 5xx call must spend the full 10s delay in virtual time —
    // neither 0s (delay removed) nor 20s (double delay). Paused time
    // makes this deterministic in the default suite.
    for expected in [Class::Api, Class::Ok, Class::InvalidJson, Class::Network] {
        let started = tokio::time::Instant::now();
        let got = classify(&bot.get_me().await);
        let elapsed = started.elapsed();
        assert_eq!(got, expected);
        assert!(
            elapsed >= Duration::from_secs(10) && elapsed < Duration::from_secs(11),
            "5xx virtual elapsed must be the single 10s delay, got {elapsed:?} for {expected:?}"
        );
    }
    assert_one_request_each(&seen, 4);
}

/// Real-clock measurement of the 5xx delay (D1). Takes ~10s; run
/// explicitly with `--ignored`. Asserts the delay exists today so a
/// future disposition change must update this test deliberately.
#[tokio::test]
#[ignore = "10s 5xx-delay characterization (D1); run explicitly"]
async fn fault_matrix_5xx_delay_is_measured() {
    let specs = vec![Spec::new(400, BAD_REQUEST), Spec::new(500, BAD_REQUEST)];
    let (url, seen) = start(specs);
    let bot = bot(&url);
    let started = Instant::now();
    assert_eq!(classify(&bot.get_me().await), Class::Api);
    let fast = started.elapsed();
    let started = Instant::now();
    assert_eq!(classify(&bot.get_me().await), Class::Api);
    let slow = started.elapsed();
    eprintln!("400 elapsed={fast:?} 500 elapsed={slow:?}");
    assert!(fast < Duration::from_secs(5), "400 must be fast: {fast:?}");
    assert!(
        slow >= Duration::from_secs(9) && slow < Duration::from_secs(15),
        "500 must include exactly the 10s delay: {slow:?}"
    );
    assert_one_request_each(&seen, 2);
}
