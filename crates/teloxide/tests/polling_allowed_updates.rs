//! Regression test: explicitly configured `allowed_updates` must survive a
//! failed first `getUpdates` request.
//!
//! The polling stream carries `allowed_updates` only in its first request
//! (the field is `take()`-n), relying on the Bot API server to remember the
//! setting afterwards. When that first request fails, the setting was
//! dropped with it and the retry went out without `allowed_updates`, so the
//! server silently reset the bot to the default update set.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

use futures::StreamExt;
use serde_json::{json, Value};
use teloxide::{
    prelude::*,
    types::AllowedUpdate,
    update_listeners::{AsUpdateStream, Polling},
};

/// Like [`read_http_request`], but tolerates a peer that closed the
/// connection before sending a full request (the stream under test drops its
/// in-flight request when it is stopped).
fn try_read_http_request(stream: &mut TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok()?;

    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];

    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
            break pos + 4;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };

    let headers = std::str::from_utf8(&buf[..header_end]).ok()?;
    let content_length: usize = headers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse().ok())?;

    while buf.len() < header_end + content_length {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }

    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn request_body(raw: &str) -> Value {
    let (_, body) =
        raw.split_once("\r\n\r\n").expect("HTTP test request has a header/body separator");
    serde_json::from_str(body).expect("HTTP test request body is JSON")
}

fn write_json_response(client: &mut TcpStream, status_line: &str, body: Value) {
    let body = body.to_string();
    // The peer may already be gone (dropped in-flight request); a failed
    // write must not kill the server thread.
    let _ = write!(
        client,
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: \
         {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn allowed_updates_survive_failed_first_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let retry_done = Arc::new(AtomicBool::new(false));
    let server_retry_done = Arc::clone(&retry_done);

    let server = thread::spawn(move || {
        // The first request must carry the configured allowed_updates.
        let (mut first, _) = listener.accept().unwrap();
        let raw = try_read_http_request(&mut first).expect("first getUpdates request");
        assert!(raw.to_ascii_lowercase().contains("/getupdates"));
        assert_eq!(request_body(&raw)["allowed_updates"], json!(["message"]));
        // ... and fails with an API error, sending the stream into its
        // reconnection backoff path.
        write_json_response(
            &mut first,
            "500 Internal Server Error",
            json!({"ok": false, "error_code": 500, "description": "mock failure"}),
        );

        // The retry must still carry allowed_updates: an omitted field means
        // "keep the server-side setting", which is only valid because the
        // setting was successfully communicated before. After a failed first
        // request no server-side setting exists, so the retry has to repeat
        // the configured list.
        let (mut second, _) = listener.accept().unwrap();
        let raw = try_read_http_request(&mut second).expect("retried getUpdates request");
        assert!(raw.to_ascii_lowercase().contains("/getupdates"));
        assert_eq!(
            request_body(&raw)["allowed_updates"],
            json!(["message"]),
            "allowed_updates were lost after a failed first request"
        );
        write_json_response(&mut second, "200 OK", json!([]));
        // The test only needs to observe the retried request; once it is
        // confirmed, the server can go away. Dropping the listener makes any
        // further connection attempt fail immediately.
        server_retry_done.store(true, Ordering::SeqCst);
    });

    let mut poll = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .allowed_updates(vec![AllowedUpdate::Message])
        .backoff_strategy(|_| Duration::from_millis(10))
        .build();
    let mut stream = Box::pin(poll.as_stream());

    // Drive the stream (it is lazy and only sends requests while polled)
    // until the server thread confirmed that the retried request passed its
    // assertions. Error items (the failed first request and its backoff
    // retries) are expected and swallowed here.
    let deadline = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            tokio::select! {
                biased;
                item = stream.next() => match item {
                    None => panic!("stream ended before the retry was verified"),
                    Some(Ok(_)) => {},
                    Some(Err(_)) => {},
                },
                _ = tokio::time::sleep(Duration::from_millis(10)) => {
                    if retry_done.load(Ordering::SeqCst) {
                        break;
                    }
                }
            }
        }
    })
    .await;

    if deadline.is_err() {
        // Re-panic with the server thread's assertion failure, which is the
        // actual regression signal.
        panic!("server thread failed: {:?}", server.join().err());
    }
    deadline.unwrap();

    // Drop the stream first so the server thread is not the only owner of
    // the listener and can finish.
    drop(stream);
    drop(poll);
    server.join().unwrap();
}
