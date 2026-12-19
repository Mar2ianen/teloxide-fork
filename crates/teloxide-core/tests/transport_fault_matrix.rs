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
//!   is read (`response_text`). Polling backoff then stacks on any error:
//!   `polling.rs` sleeps `retry_after` for `RetryAfter` outcomes and otherwise
//!   `backoff_strategy(error_count)` (default exponential, first step 1s)
//!   before the next `getUpdates` dispatch, so a polling 500+server failure
//!   cycle serializes core 10s + polling 1s before the next request. The
//!   Throttle compat adaptor stacks only on `RetryAfter` outcomes (other errors
//!   complete as failed without a sleep) — that cell is NOT RUN. The polling
//!   composition cell IS measured (server-side inter-arrival after 400 vs 500,
//!   default backoff) by the ignored real-clock test
//!   `polling_5xx_stacks_core_delay_and_polling_backoff` in
//!   `crates/teloxide/tests/polling_generations.rs` (~12s, run explicitly).
//! - D2: a valid `ok:true` envelope remains an affirmative receipt even on HTTP
//!   `500`. Error envelopes with 5xx evidence instead carry unknown delivery,
//!   and must not trigger recovery from contradictory parameters.
//!
//! Cell dispositions beyond the rows below:
//! - Malformed `parameters` over HTTP: string/huge/missing `retry_after` rows
//!   below (both JSON paths, degrading to Api); the broader unknown/malformed
//!   matrix stays in the `net/request.rs` unit tests.
//! - Timeout/cancellation: held-response client timeout, `select`-drop
//!   cancellation during a held response, and poll-once-drop during the
//!   paused-clock 5xx sleep are RUN below (exactly one request observed).
//!   Timeout *after observable dispatch* semantics beyond the 5xx sleep cell
//!   remain covered by `timeout_hint_contract.rs`; the Workers `cfg` seam is
//!   NOT RUN (its 17s request timeout wraps the 5xx sleep).
//! - Throttle integration over HTTP (429 resend counts): NOT RUN here. Polling
//!   offset behavior on transport failure is covered by the scripted polling
//!   tests; only its delay composition is measured by the teloxide-side test
//!   named under D1 above.
//! - Empty and non-JSON proxy responses over HTTP 4xx/5xx are covered across
//!   all three request routes; non-UTF8 bodies are not covered.
//! - Multipart 2xx-success: NOT RUN. Multipart 5xx is RUN (500+error envelope
//!   under the paused clock); error-class parity is below.
//! - Cells arriving with PR #792 (32 MiB streaming cap, non-UTF8 ->
//!   `Io(InvalidData)`): NOT RUN on this base; the cap cell needs an `Io` class
//!   in `classify` when it lands.
//! - Workers `cfg` seam: NOT RUN (no native-runnable target).
//!
//! The server records the method + path of every request line, and each
//! test asserts the exact expected path sequence (`assert_request_paths`);
//! sequential spec consumption additionally desyncs every later
//! classification if an illicit retry consumed a spec.

mod support;

use std::{
    future::Future,
    io::Write,
    net::TcpListener,
    sync::{Arc, Mutex},
    task::{Context, Poll},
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
const RETRY_AFTER_STRING: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":"7"}}"#;
const RETRY_AFTER_HUGE: &str = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":1e1000}}"#;
const RETRY_NO_PARAMETERS: &str =
    r#"{"ok":false,"error_code":429,"description":"Too Many Requests"}"#;
const MISSING_DESCRIPTION: &str = r#"{"ok":false,"error_code":400}"#;
const UPDATES_OK_GARBAGE_ERROR_FIELDS: &str =
    r#"{"ok":true,"result":[],"error_code":"garbage","description":123,"parameters":false}"#;

/// Expected request paths (token `123:test`), in dispatch order.
const GET_ME_PATH: &str = "/bot123:test/GetMe";
const GET_UPDATES_PATH: &str = "/bot123:test/GetUpdates";
const SEND_PHOTO_PATH: &str = "/bot123:test/SendPhoto";

fn status_line(status: u16) -> &'static str {
    match status {
        200 => "200 OK",
        400 => "400 Bad Request",
        401 => "401 Unauthorized",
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

fn bot_with_timeout(api_url: &str, timeout: Duration) -> Bot {
    let client = reqwest::Client::builder().no_proxy().timeout(timeout).build().unwrap();
    Bot::with_client("123:test", client).set_api_url(api_url.parse().unwrap())
}

/// One-request server that signals once the request is read
/// (`observed`), then holds the response until `release` is sent (or
/// the sender is dropped), writes `status`/`body`, and signals
/// `written`. Synchronization is channel-based only — no sleeps.
struct HeldServer {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
    observed: tokio::sync::oneshot::Receiver<()>,
    written: tokio::sync::oneshot::Receiver<()>,
    release: Option<tokio::sync::oneshot::Sender<()>>,
    handle: tokio::task::JoinHandle<()>,
}

impl HeldServer {
    /// Drops the release sender (unblocking a still-held server) and
    /// joins the server task; returns the recorded request lines.
    async fn finish(mut self) -> Arc<Mutex<Vec<String>>> {
        let seen = Arc::clone(&self.seen);
        drop(self.release.take());
        let _ = self.handle.await;
        seen
    }
}

async fn start_held(status: u16, body: &str) -> HeldServer {
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_worker = Arc::clone(&seen);
    let (observed_tx, observed_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let (written_tx, written_rx) = tokio::sync::oneshot::channel();
    let body = body.to_owned();
    let handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let stream = stream.into_std().unwrap();
        let stream = tokio::task::spawn_blocking(move || {
            let mut stream = stream;
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let request = support::read_http_request(&mut stream);
            let text = String::from_utf8_lossy(&request);
            seen_worker.lock().unwrap().push(text.lines().next().unwrap_or("").to_owned());
            stream.set_nonblocking(true).unwrap();
            stream
        })
        .await
        .unwrap();
        let _ = observed_tx.send(());
        let mut release_rx = release_rx;
        let _ = (&mut release_rx).await;
        let response = format!(
            "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: \
             close\r\n\r\n{}",
            status_line(status),
            body.len(),
            body
        );
        let mut stream = tokio::net::TcpStream::from_std(stream).unwrap();
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.flush().await;
        let _ = written_tx.send(());
    });
    HeldServer {
        url,
        seen,
        observed: observed_rx,
        written: written_rx,
        release: Some(release_tx),
        handle,
    }
}

/// Asserts the exact sequence of request paths (one dispatch per call,
/// in order). A retry or a wrong-method dispatch changes the sequence;
/// sequential spec consumption additionally desyncs every later
/// classification if an illicit retry consumed a spec.
fn assert_request_paths(seen: &Arc<Mutex<Vec<String>>>, expected: &[&str]) {
    let seen = seen.lock().unwrap();
    let paths: Vec<&str> = seen
        .iter()
        .map(|line| {
            line.split_whitespace()
                .nth(1)
                .unwrap_or_else(|| panic!("request line without a path: {line:?}"))
        })
        .collect();
    assert_eq!(paths.as_slice(), expected, "request path sequence (lines: {seen:?})");
}

#[derive(Debug, PartialEq)]
enum Class {
    Ok,
    Api,
    ServerFailure(u16),
    RetryAfter(Seconds),
    InvalidJson,
    Network,
}

fn classify<T: std::fmt::Debug>(result: &Result<T, RequestError>) -> Class {
    match result {
        Ok(_) => Class::Ok,
        Err(RequestError::Api(teloxide_core::ApiError::ServerFailure(code))) => {
            Class::ServerFailure(*code)
        }
        Err(RequestError::Api(_)) => Class::Api,
        Err(RequestError::RetryAfter(seconds)) => Class::RetryAfter(*seconds),
        Err(RequestError::MigrateToChatId(_)) => Class::Api,
        Err(RequestError::InvalidJson { .. }) => Class::InvalidJson,
        Err(RequestError::Network(_)) => Class::Network,
        Err(other) => panic!("unexpected error class: {other:?} ({other})"),
    }
}

#[tokio::test]
async fn send_message_decodes_both_cant_initiate_conversation_spellings() {
    let (url, seen) = start(vec![
        Spec::new(
            401,
            r#"{"ok":false,"error_code":401,"description":"Unauthorized: bot can't initiate conversation with a user"}"#,
        ),
        Spec::new(
            403,
            r#"{"ok":false,"error_code":403,"description":"Forbidden: bot can't initiate conversation with a user"}"#,
        ),
        Spec::new(
            403,
            r#"{"ok":false,"error_code":403,"description":"Forbidden: insufficient chat permissions"}"#,
        ),
    ]);
    let bot = bot(&url);
    for _ in 0..2 {
        let Err(RequestError::Api(error)) = bot.send_message("Fixture").chat_id(ChatId(7)).await
        else {
            panic!("expected a typed Bot API error");
        };
        assert!(matches!(error, ApiError::CantInitiateConversation), "{error:?}");
        assert_eq!(error.to_string(), "Unauthorized: bot can't initiate conversation with a user");
    }
    let Err(RequestError::Api(ApiError::Unknown(description))) =
        bot.send_message("Fixture").chat_id(ChatId(7)).await
    else {
        panic!("unrelated Forbidden error must remain unknown");
    };
    assert_eq!(description, "Forbidden: insufficient chat permissions");
    assert_request_paths(&seen, &["/bot123:test/SendMessage"; 3]);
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
        // Contradictory envelope: error without a description is not a
        // usable ApiError on either path.
        (
            Spec::new(400, MISSING_DESCRIPTION),
            Spec::new(400, MISSING_DESCRIPTION),
            Class::InvalidJson,
            Class::InvalidJson,
        ),
        // Contradictory envelope: `ok:true` ignores garbage error-only
        // fields over HTTP on both paths (unit-covered for getUpdates).
        (
            Spec::new(
                200,
                &format!(
                    "{},\"error_code\":\"garbage\",\"description\":123,\"parameters\":false}}",
                    USER_OK.strip_suffix('}').expect("USER_OK envelope closes")
                ),
            ),
            Spec::new(200, UPDATES_OK_GARBAGE_ERROR_FIELDS),
            Class::Ok,
            Class::Ok,
        ),
        // Malformed/missing `retry_after` degrades to Api (never
        // RetryAfter) over HTTP on both paths.
        (
            Spec::new(429, RETRY_AFTER_STRING),
            Spec::new(429, RETRY_AFTER_STRING),
            Class::Api,
            Class::Api,
        ),
        (
            Spec::new(429, RETRY_AFTER_HUGE),
            Spec::new(429, RETRY_AFTER_HUGE),
            Class::Api,
            Class::Api,
        ),
        (
            Spec::new(429, RETRY_NO_PARAMETERS),
            Spec::new(429, RETRY_NO_PARAMETERS),
            Class::Api,
            Class::Api,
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
    let mut expected_paths = Vec::new();
    for _ in &rows {
        expected_paths.push(GET_ME_PATH);
        expected_paths.push(GET_UPDATES_PATH);
    }
    expected_paths.push(GET_ME_PATH);
    expected_paths.push(GET_UPDATES_PATH);
    assert_request_paths(&seen, &expected_paths);
}

#[tokio::test]
async fn retry_after_parameter_classes_match_across_http_routes() {
    let rows = [
        (RETRY, Class::RetryAfter(Seconds::from_seconds(7))),
        (RETRY_NO_PARAMETERS, Class::Api),
        (RETRY_AFTER_STRING, Class::Api),
    ];
    let specs =
        rows.iter().flat_map(|(body, _)| (0..3).map(move |_| Spec::new(429, body))).collect();
    let (url, seen) = start(specs);
    let bot = bot(&url);
    for (_, expected) in &rows {
        assert_eq!(&classify(&bot.get_me().await), expected, "JSON");
        let photo =
            bot.send_photo(InputFile::file_id(FileId("fixture".to_owned()))).chat_id(ChatId(1));
        assert_eq!(&classify(&photo.await), expected, "multipart");
        assert_eq!(&classify(&bot.get_updates().await), expected, "getUpdates");
    }
    assert_request_paths(
        &seen,
        &[GET_ME_PATH, SEND_PHOTO_PATH, GET_UPDATES_PATH].repeat(rows.len()),
    );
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
    assert_request_paths(&seen, &[SEND_PHOTO_PATH; 4]);
}

#[tokio::test]
async fn custom_api_prefix_preserves_all_http_transport_entrypoints() {
    use futures::TryStreamExt as _;
    use teloxide_core::net::Download as _;

    const FILE: &str = "ordinary file bytes";
    for suffix in ["", "/"] {
        let (url, seen) = start(vec![
            Spec::new(200, USER_OK),
            Spec::new(400, BAD_REQUEST),
            Spec::new(200, FILE),
            Spec::new(200, FILE),
        ]);
        let bot = bot(&format!("{url}/gateway//telegram{suffix}"));
        assert!(bot.get_me().await.is_ok());
        let photo = bot.send_photo(InputFile::memory(&b"fixture"[..])).chat_id(ChatId(1)).await;
        assert_eq!(classify(&photo), Class::Api);

        let path = "photos/my photo.jpg";
        let mut writer = Vec::new();
        bot.download_file(path, &mut writer).await.unwrap();
        assert_eq!(writer, FILE.as_bytes());

        let chunks: Vec<_> = bot.download_file_stream(path).try_collect().await.unwrap();
        assert_eq!(chunks.into_iter().flatten().collect::<Vec<_>>(), FILE.as_bytes());

        let seen = seen.lock().unwrap();
        let routes: Vec<_> = seen.iter().map(|line| line.split_once(" HTTP/").unwrap().0).collect();
        assert_eq!(
            routes,
            [
                "POST /gateway//telegram/bot123:test/GetMe",
                "POST /gateway//telegram/bot123:test/SendPhoto",
                "GET /gateway//telegram/file/bot123:test/photos/my%20photo.jpg",
                "GET /gateway//telegram/file/bot123:test/photos/my%20photo.jpg",
            ],
            "base suffix {suffix:?}"
        );
    }
}

/// Runs one 5xx call under the paused clock and asserts the single
/// 10s core delay in virtual time: neither 0s (delay removed) nor 20s
/// (double delay).
async fn assert_5xx_single_delay<T: std::fmt::Debug>(
    fut: impl Future<Output = Result<T, RequestError>>,
    expected: Class,
) {
    let started = tokio::time::Instant::now();
    let got = classify(&fut.await);
    let elapsed = started.elapsed();
    assert_eq!(got, expected);
    assert!(
        elapsed >= Duration::from_secs(10) && elapsed < Duration::from_secs(11),
        "5xx virtual elapsed must be the single 10s delay, got {elapsed:?} for {expected:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn fault_matrix_5xx_under_paused_clock() {
    tokio::time::pause();
    let specs = vec![
        Spec::new(500, BAD_REQUEST),
        Spec::new(500, USER_OK),
        Spec::new(500, ""),
        Spec::truncated(502, r#"{"ok":false"#),
        Spec::new(500, BAD_REQUEST),
        Spec::new(500, ""),
        Spec::new(500, BAD_REQUEST),
    ];
    let (url, seen) = start(specs);
    let bot = bot_no_timeout(&url);
    // getMe order: 500+error envelope -> ServerFailure;
    // 500+ok:true -> Ok; 500+empty -> InvalidJson;
    // 502 truncated -> Network (ambiguous delivery, no core retry).
    for expected in [Class::ServerFailure(500), Class::Ok, Class::InvalidJson, Class::Network] {
        assert_5xx_single_delay(bot.get_me().send(), expected).await;
    }
    // getUpdates 5xx cells: same single delay, same classification.
    assert_5xx_single_delay(bot.get_updates().send(), Class::ServerFailure(500)).await;
    assert_5xx_single_delay(bot.get_updates().send(), Class::InvalidJson).await;
    // Multipart 5xx cell: 500+error envelope -> ServerFailure after the same delay.
    assert_5xx_single_delay(
        bot.send_photo(InputFile::file_id(FileId("fixture".to_owned()))).chat_id(ChatId(1)).send(),
        Class::ServerFailure(500),
    )
    .await;
    assert_request_paths(
        &seen,
        &[
            GET_ME_PATH,
            GET_ME_PATH,
            GET_ME_PATH,
            GET_ME_PATH,
            GET_UPDATES_PATH,
            GET_UPDATES_PATH,
            SEND_PHOTO_PATH,
        ],
    );
}

/// A proxy response is not a Telegram API error or a RetryAfter hint.
/// Exercise all public request shapes, preserving one request per call.
#[tokio::test(flavor = "current_thread")]
async fn server_failure_never_projects_recovery_parameters() {
    tokio::time::pause();
    let rows = [
        (500, RETRY, 500),
        (
            502,
            r#"{"ok":false,"error_code":503,"description":"Unavailable","parameters":{"migrate_to_chat_id":-123}}"#,
            502,
        ),
        (
            200,
            r#"{"ok":false,"error_code":503,"description":"Unavailable","parameters":{"retry_after":7}}"#,
            503,
        ),
        (
            200,
            r#"{"ok":false,"error_code":599,"description":"Unavailable","parameters":{"migrate_to_chat_id":-123}}"#,
            599,
        ),
    ];
    let (url, seen) = start(
        rows.iter()
            .flat_map(|(status, body, _)| (0..3).map(move |_| Spec::new(*status, body)))
            .collect(),
    );
    let bot = bot_no_timeout(&url);
    use teloxide_core::errors::AsResponseParameters;
    for (_, _, code) in rows {
        let photo =
            || bot.send_photo(InputFile::file_id(FileId("fixture".to_owned()))).chat_id(ChatId(1));
        for error in [
            bot.get_me().await.unwrap_err(),
            bot.get_updates().await.unwrap_err(),
            photo().await.unwrap_err(),
        ] {
            assert!(
                matches!(error, RequestError::Api(teloxide_core::ApiError::ServerFailure(got)) if got == code)
            );
            assert!(!error.is_api_error());
            assert!(error.response_parameters().is_none());
        }
    }
    assert_request_paths(
        &seen,
        &[GET_ME_PATH, GET_UPDATES_PATH, SEND_PHOTO_PATH].repeat(rows.len()),
    );
}

#[tokio::test(flavor = "current_thread")]
async fn proxy_error_bodies_remain_invalid_json_across_http_routes() {
    tokio::time::pause();
    let statuses = [400, 403, 429, 500, 502];
    let bodies = ["", "<html><title>Proxy error</title></html>"];
    let rows: Vec<_> =
        statuses.into_iter().flat_map(|status| bodies.map(|body| (status, body))).collect();
    let specs = rows
        .iter()
        .flat_map(|&(status, body)| (0..3).map(move |_| Spec::new(status, body)))
        .collect();
    let (url, seen) = start(specs);
    let bot = bot_no_timeout(&url);
    for &(status, body) in &rows {
        let photo =
            bot.send_photo(InputFile::file_id(FileId("fixture".to_owned()))).chat_id(ChatId(1));
        if status >= 500 {
            assert_5xx_single_delay(bot.get_me().send(), Class::InvalidJson).await;
            assert_5xx_single_delay(photo.send(), Class::InvalidJson).await;
            assert_5xx_single_delay(bot.get_updates().send(), Class::InvalidJson).await;
        } else {
            assert_eq!(classify(&bot.get_me().await), Class::InvalidJson, "JSON {status} {body:?}");
            assert_eq!(classify(&photo.await), Class::InvalidJson, "multipart {status} {body:?}");
            assert_eq!(
                classify(&bot.get_updates().await),
                Class::InvalidJson,
                "getUpdates {status} {body:?}"
            );
        }
    }
    assert_request_paths(
        &seen,
        &[GET_ME_PATH, SEND_PHOTO_PATH, GET_UPDATES_PATH].repeat(rows.len()),
    );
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
    assert_eq!(classify(&bot.get_me().await), Class::ServerFailure(500));
    let slow = started.elapsed();
    eprintln!("400 elapsed={fast:?} 500 elapsed={slow:?}");
    assert!(fast < Duration::from_secs(5), "400 must be fast: {fast:?}");
    assert!(
        slow >= Duration::from_secs(9) && slow < Duration::from_secs(15),
        "500 must include exactly the 10s delay: {slow:?}"
    );
    assert_request_paths(&seen, &[GET_ME_PATH; 2]);
}

#[tokio::test]
async fn fault_matrix_held_response_client_timeout_is_network() {
    let server = start_held(200, USER_OK).await;
    let bot = bot_with_timeout(&server.url, Duration::from_millis(200));
    let started = Instant::now();
    let result = bot.get_me().await;
    assert!(
        matches!(&result, Err(RequestError::Network(error)) if error.is_timeout()),
        "held response + short client timeout must be Network/timeout, got {result:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "client timeout must fire promptly, took {:?}",
        started.elapsed()
    );
    let seen = server.finish().await;
    assert_request_paths(&seen, &[GET_ME_PATH]);
}

#[tokio::test]
async fn fault_matrix_cancel_during_held_response_sends_no_second_request() {
    let mut server = start_held(200, USER_OK).await;
    let bot = bot(&server.url);
    // The server-held response cannot complete the request; the
    // `observed` branch wins and `select` drops the in-flight future.
    tokio::select! {
        result = bot.get_me().send() => panic!("held response must not complete: {result:?}"),
        observed = &mut server.observed => {
            observed.expect("server signalled after reading the request");
        }
    }
    let seen = server.finish().await;
    assert_request_paths(&seen, &[GET_ME_PATH]);
}

#[tokio::test(flavor = "current_thread")]
async fn fault_matrix_cancel_during_5xx_sleep_sends_no_second_request() {
    tokio::time::pause();
    let mut server = start_held(500, BAD_REQUEST).await;
    let bot = bot_no_timeout(&server.url);
    let started = tokio::time::Instant::now();
    let mut fut = Box::pin(bot.get_me().send());
    tokio::select! {
        result = &mut fut => panic!("5xx response must not complete here: {result:?}"),
        observed = &mut server.observed => {
            observed.expect("server signalled after reading the request");
        }
    }
    // Let the server deliver the 500; the client future is now in
    // flight into the paused-clock 10s sleep inside `response_text`.
    server.release.take().expect("release sender").send(()).unwrap();
    let _ = (&mut server.written).await;
    let waker = futures::task::noop_waker();
    let mut cx = Context::from_waker(&waker);
    assert!(
        matches!(fut.as_mut().poll(&mut cx), Poll::Pending),
        "future must still be pending (in the 5xx sleep) under the paused clock"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "future dropped before the 10s 5xx sleep completes, elapsed {:?}",
        started.elapsed()
    );
    drop(fut);
    let seen = server.finish().await;
    assert_request_paths(&seen, &[GET_ME_PATH]);
}

#[tokio::test]
async fn successful_multipart_decodes_a_message_on_both_send_paths() {
    const OK: &str = r#"{"ok":true,"result":{"message_id":51,"date":1700000000,"chat":{"type":"private","id":7},"text":"sent"}}"#;
    let (url, seen) = start(vec![Spec::new(200, OK), Spec::new(200, OK)]);
    let req = bot(&url).send_photo(InputFile::memory(b"fixture".as_slice())).chat_id(ChatId(7));
    assert_eq!(req.send_ref().await.unwrap().id.0, 51);
    assert_eq!(req.send().await.unwrap().chat.id, ChatId(7));
    assert_request_paths(&seen, &[SEND_PHOTO_PATH, SEND_PHOTO_PATH]);
}

#[tokio::test]
async fn multipart_timeout_after_server_read_is_a_network_timeout() {
    let mut server = start_held(200, USER_OK).await;
    let api = bot_with_timeout(&server.url, Duration::from_secs(2));
    let task = tokio::spawn(async move {
        api.send_photo(InputFile::memory(b"fixture".as_slice())).chat_id(ChatId(7)).await
    });
    tokio::time::timeout(Duration::from_secs(5), &mut server.observed).await.unwrap().unwrap();
    let result = tokio::time::timeout(Duration::from_secs(5), task).await.unwrap().unwrap();
    assert!(matches!(result, Err(RequestError::Network(ref err)) if err.is_timeout()));
    assert_request_paths(&server.finish().await, &[SEND_PHOTO_PATH]);
}

#[cfg(feature = "throttle")]
#[tokio::test]
async fn throttle_retries_rejection_but_not_a_server_failure() {
    let mixed = r#"{"ok":false,"error_code":503,"description":"Unavailable","parameters":{"retry_after":1}}"#;
    let rejected = r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":1}}"#;
    let (url, seen) = start(vec![Spec::new(429, rejected), Spec::new(200, mixed)]);
    let api = bot(&url).throttle(Default::default());
    let result = tokio::time::timeout(
        Duration::from_secs(6),
        api.send_message("once").chat_id(ChatId(7)).send(),
    )
    .await
    .unwrap();
    assert_eq!(classify(&result), Class::ServerFailure(503));
    assert_request_paths(&seen, &["/bot123:test/SendMessage"; 2]);
}

#[tokio::test]
async fn contradictory_error_codes_must_not_authorize_recovery() {
    use teloxide_core::errors::AsResponseParameters;
    let mut observed = Vec::new();
    for codes in [r#""error_code":503,"error_code":429"#, r#""error_code":429,"error_code":503"#] {
        let body = format!(
            r#"{{"ok":false,{codes},"description":"Unavailable","parameters":{{"retry_after":1}}}}"#
        );
        let (url, seen) = start(vec![Spec::new(200, &body); 3]);
        let api = bot(&url);
        let errors = [
            api.get_me().await.unwrap_err(),
            api.get_updates().await.unwrap_err(),
            api.send_photo(InputFile::memory(b"fixture".as_slice()))
                .chat_id(ChatId(7))
                .await
                .unwrap_err(),
        ];
        assert_request_paths(&seen, &[GET_ME_PATH, GET_UPDATES_PATH, SEND_PHOTO_PATH]);
        observed.extend(errors);
    }
    assert!(
        observed.iter().all(|err| !err.is_api_error() && err.retry_after().is_none()),
        "{observed:?}"
    );
}

#[cfg(feature = "throttle")]
#[tokio::test]
async fn conflicting_server_failure_must_not_replay_a_send() {
    let mixed = r#"{"ok":false,"error_code":429,"error_code":503,"description":"Unavailable","parameters":{"retry_after":1}}"#;
    let (url, seen) = start(vec![Spec::new(200, mixed), Spec::new(400, BAD_REQUEST)]);
    let api = bot(&url).throttle(Default::default());
    let result = tokio::time::timeout(
        Duration::from_secs(6),
        api.send_message("once").chat_id(ChatId(7)).send(),
    )
    .await
    .unwrap();
    assert!(result.is_err());
    // Consume the sentinel response after a single send. An automatic replay
    // consumes it instead and appears as a second SendMessage in the trace.
    if seen.lock().unwrap().len() == 1 {
        let _ = bot(&url).get_me().await;
    }
    assert_request_paths(&seen, &["/bot123:test/SendMessage", GET_ME_PATH]);
}
