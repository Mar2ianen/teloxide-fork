//! Timeout-hint precedence contract (#404): the configured HTTP client
//! timeout governs both transports; a payload `timeout_hint` (30s here)
//! must not extend or override it.

use std::time::Duration;

use tokio::{
    io::AsyncWriteExt,
    net::TcpListener,
    sync::oneshot,
    task::JoinHandle,
    time::{sleep, timeout},
};

mod support;

use serde::Serialize;
use support::read_http_request;
use teloxide_core::{
    prelude::*,
    requests::{MultipartPayload, MultipartRequest, Payload},
    types::True,
    Bot, RequestError,
};

async fn delayed_server(
    result_json: &'static str,
    hold_response: bool,
) -> (reqwest::Url, oneshot::Receiver<()>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let (observed, received) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = timeout(Duration::from_secs(8), listener.accept())
            .await
            .expect("client reached mock transport")
            .unwrap();
        let stream = stream.into_std().unwrap();
        let stream = tokio::task::spawn_blocking(move || {
            let mut stream = stream;
            stream.set_nonblocking(false).unwrap();
            let request = read_http_request(&mut stream);
            assert!(request.starts_with(b"POST /bot123:test/"), "wrong request");
            stream.set_nonblocking(true).unwrap();
            stream
        })
        .await
        .unwrap();
        let _ = observed.send(());
        if hold_response {
            std::future::pending::<()>().await;
        }
        sleep(Duration::from_secs(2)).await;
        let body = format!(r#"{{"ok":true,"result":{result_json}}}"#);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ =
            tokio::net::TcpStream::from_std(stream).unwrap().write_all(response.as_bytes()).await;
    });
    (url, received, server)
}

fn assert_client_timeout<T: std::fmt::Debug>(result: Result<T, RequestError>) {
    assert!(
        matches!(&result, Err(RequestError::Network(error)) if error.is_timeout()),
        "expected the configured reqwest deadline, got {result:?}"
    );
}

fn bot_with_short_client(url: reqwest::Url) -> Bot {
    let client = reqwest::Client::builder().timeout(Duration::from_millis(100)).build().unwrap();
    Bot::with_client("123:test", client).set_api_url(url)
}

#[tokio::test]
async fn json_hint_does_not_override_client_timeout() {
    let (url, _observed, server) = delayed_server("[]", false).await;
    let bot = bot_with_short_client(url);

    // Nonzero hint (30s poll): still bounded by the 100ms client timeout.
    let result = bot.get_updates().timeout(30).send().await;
    assert_client_timeout(result);

    server.await.unwrap();
}

#[tokio::test]
async fn zero_hint_also_uses_client_timeout() {
    let (url, _observed, server) = delayed_server("[]", false).await;
    let bot = bot_with_short_client(url);

    let result = bot.get_updates().timeout(0).send().await;
    assert_client_timeout(result);

    server.await.unwrap();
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
    let (url, _observed, server) = delayed_server("true", false).await;
    let bot = bot_with_short_client(url);

    let request = MultipartRequest::new(bot, HintedMultipart { value: "x".to_owned() });
    let result = request.send().await;
    assert_client_timeout(result);

    server.await.unwrap();
}

#[tokio::test]
async fn default_client_not_shortened_by_zero_hint() {
    let (url, _observed, server) = delayed_server("[]", false).await;
    // Default client (17s total timeout): a zero poll hint must not
    // impose a zero deadline — the response arriving after 2s is
    // delivered.
    let bot = Bot::new("123:test").set_api_url(url);

    let result = bot.get_updates().timeout(0).send().await;
    assert!(result.is_ok(), "default client governs, got {result:?}");

    server.await.unwrap();
}

#[tokio::test]
async fn absent_hint_json_uses_client_timeout() {
    let (url, _observed, server) = delayed_server("[]", false).await;
    let bot = bot_with_short_client(url);

    // No `timeout` field configured: the hint is absent (`None`).
    let result = bot.get_updates().send().await;
    assert_client_timeout(result);

    server.await.unwrap();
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
    let (url, _observed, server) = delayed_server("true", false).await;
    let bot = bot_with_short_client(url);

    let request = MultipartRequest::new(bot, NoHintMultipart { value: "x".to_owned() });
    let result = request.send().await;
    assert_client_timeout(result);

    server.await.unwrap();
}

#[tokio::test]
async fn in_flight_request_cancels_without_waiting_for_hint() {
    let (url, observed, server) = delayed_server("[]", true).await;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().unwrap();
    let bot = Bot::with_client("123:test", client).set_api_url(url);

    let handle = tokio::spawn(async move { bot.get_updates().timeout(30).send().await });
    timeout(Duration::from_secs(8), observed)
        .await
        .expect("request reached the mock before cancellation")
        .expect("mock signalled after reading the request");
    handle.abort();
    assert!(handle.await.unwrap_err().is_cancelled());
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}
