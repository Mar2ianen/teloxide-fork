//! Timeout-hint precedence contract (#404): the configured HTTP client
//! timeout governs both transports; a payload `timeout_hint` (30s here)
//! must not extend or override it.

#![cfg(feature = "cache_me")]

use std::{
    io::Write,
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

mod support;

use serde::Serialize;
use support::read_http_request;
use teloxide_core::{
    prelude::*,
    requests::{MultipartPayload, MultipartRequest, Payload},
    types::True,
    Bot,
};

fn delayed_server(result_json: &'static str) -> (reqwest::Url, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_http_request(&mut stream);
        thread::sleep(Duration::from_secs(2));
        let body = format!(r#"{{"ok":true,"result":{result_json}}}"#);
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
    });
    (url, server)
}

fn bot_with_short_client(url: reqwest::Url) -> Bot {
    let client = reqwest::Client::builder().timeout(Duration::from_millis(100)).build().unwrap();
    Bot::with_client("123:test", client).set_api_url(url)
}

#[tokio::test]
async fn json_hint_does_not_override_client_timeout() {
    let (url, server) = delayed_server("[]");
    let bot = bot_with_short_client(url);

    // Nonzero hint (30s poll): still bounded by the 100ms client timeout.
    let start = Instant::now();
    let result = bot.get_updates().timeout(30).send().await;
    assert!(result.is_err(), "expected client timeout, got {result:?}");
    assert!(start.elapsed() < Duration::from_secs(1), "elapsed {:?}", start.elapsed());

    server.join().unwrap();
}

#[tokio::test]
async fn zero_hint_also_uses_client_timeout() {
    let (url, server) = delayed_server("[]");
    let bot = bot_with_short_client(url);

    let start = Instant::now();
    let result = bot.get_updates().timeout(0).send().await;
    assert!(result.is_err(), "expected client timeout, got {result:?}");
    assert!(start.elapsed() < Duration::from_secs(1), "elapsed {:?}", start.elapsed());

    server.join().unwrap();
}

#[derive(Serialize)]
struct HintedMultipart {
    value: String,
}

impl Payload for HintedMultipart {
    const NAME: &'static str = "hintedMultipart";
    type Output = True;

    fn timeout_hint(&self) -> Option<Duration> {
        Some(Duration::from_secs(30))
    }
}

impl MultipartPayload for HintedMultipart {
    fn copy_files(&self, _into: &mut dyn FnMut(teloxide_core::types::InputFile)) {}
    fn move_files(&mut self, _into: &mut dyn FnMut(teloxide_core::types::InputFile)) {}
}

#[tokio::test]
async fn multipart_hint_does_not_override_client_timeout() {
    let (url, server) = delayed_server("true");
    let bot = bot_with_short_client(url);

    let request = MultipartRequest::new(bot, HintedMultipart { value: "x".to_owned() });
    let start = Instant::now();
    let result = request.send().await;
    assert!(result.is_err(), "expected client timeout, got {result:?}");
    assert!(start.elapsed() < Duration::from_secs(1), "elapsed {:?}", start.elapsed());

    server.join().unwrap();
}

#[tokio::test]
async fn default_client_not_shortened_by_zero_hint() {
    let (url, server) = delayed_server("[]");
    // Default client (17s total timeout): a zero poll hint must not
    // impose a zero deadline — the response arriving after 2s is
    // delivered.
    let bot = Bot::new("123:test").set_api_url(url);

    let start = Instant::now();
    let result = bot.get_updates().timeout(0).send().await;
    assert!(result.is_ok(), "default client governs, got {result:?}");
    assert!(
        start.elapsed() >= Duration::from_millis(1900),
        "waited for the delayed response: {:?}",
        start.elapsed()
    );

    server.join().unwrap();
}

#[tokio::test]
async fn absent_hint_json_uses_client_timeout() {
    let (url, server) = delayed_server("[]");
    let bot = bot_with_short_client(url);

    // No `timeout` field configured: the hint is absent (`None`).
    let start = Instant::now();
    let result = bot.get_updates().send().await;
    assert!(result.is_err(), "expected client timeout, got {result:?}");
    assert!(start.elapsed() < Duration::from_secs(1), "elapsed {:?}", start.elapsed());

    server.join().unwrap();
}

#[derive(Serialize)]
struct NoHintMultipart {
    value: String,
}

impl Payload for NoHintMultipart {
    const NAME: &'static str = "noHintMultipart";
    type Output = True;
    // No `timeout_hint` override: the hint defaults to `None`.
}

impl MultipartPayload for NoHintMultipart {
    fn copy_files(&self, _into: &mut dyn FnMut(teloxide_core::types::InputFile)) {}
    fn move_files(&mut self, _into: &mut dyn FnMut(teloxide_core::types::InputFile)) {}
}

#[tokio::test]
async fn absent_hint_multipart_uses_client_timeout() {
    let (url, server) = delayed_server("true");
    let bot = bot_with_short_client(url);

    let request = MultipartRequest::new(bot, NoHintMultipart { value: "x".to_owned() });
    let start = Instant::now();
    let result = request.send().await;
    assert!(result.is_err(), "expected client timeout, got {result:?}");
    assert!(start.elapsed() < Duration::from_secs(1), "elapsed {:?}", start.elapsed());

    server.join().unwrap();
}

#[tokio::test]
async fn in_flight_request_cancels_without_waiting_for_hint() {
    let (url, server) = delayed_server("[]");
    let client = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().unwrap();
    let bot = Bot::with_client("123:test", client).set_api_url(url);

    let handle = tokio::spawn(async move { bot.get_updates().timeout(30).send().await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let start = Instant::now();
    handle.abort();
    assert!(handle.await.is_err(), "aborted task must not complete");
    assert!(start.elapsed() < Duration::from_secs(1), "elapsed {:?}", start.elapsed());

    server.join().unwrap();
}
