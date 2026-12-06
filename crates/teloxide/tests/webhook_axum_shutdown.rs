//! Verifies that the axum webhook listener shuts down gracefully even when
//! no incoming requests are in flight: after the stop token fires, the
//! webhook is deleted and the server stops accepting connections.
//!
//! Requires the `webhooks-axum` feature; talks only to a local mock Bot API.

#![cfg(feature = "webhooks-axum")]

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

use teloxide::{
    prelude::*,
    update_listeners::{
        webhooks::{self, Options},
        UpdateListener,
    },
};

fn try_read_http_request(stream: &mut TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;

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

    let headers = String::from_utf8_lossy(&buf[..header_end]).into_owned();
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn axum_stops_gracefully_without_incoming_requests() {
    // Mock Bot API server counting set_webhook/delete_webhook calls.
    let api = TcpListener::bind("127.0.0.1:0").unwrap();
    let api_url = format!("http://{}", api.local_addr().unwrap()).parse().unwrap();
    let set_webhook_calls = Arc::new(AtomicUsize::new(0));
    let delete_webhook_calls = Arc::new(AtomicUsize::new(0));

    let set_calls_server = Arc::clone(&set_webhook_calls);
    let delete_calls_server = Arc::clone(&delete_webhook_calls);
    let server = thread::spawn(move || {
        for _ in 0..4 {
            let Ok((mut conn, _)) = api.accept() else { break };
            let Some(raw) = try_read_http_request(&mut conn) else { continue };
            let lower = raw.to_ascii_lowercase();
            let is_set = lower.contains("/setwebhook");
            let is_delete = lower.contains("/deletewebhook");
            if !is_set && !is_delete {
                continue;
            }
            if is_set {
                set_calls_server.fetch_add(1, Ordering::SeqCst);
            } else {
                delete_calls_server.fetch_add(1, Ordering::SeqCst);
            }
            let body = r#"{"ok":true,"result":true}"#;
            let _ = write!(
                conn,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });

    // A free port for the webhook server itself.
    let webhook_address = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };

    let bot = Bot::new("123:offline").set_api_url(api_url);
    let mut listener = webhooks::axum(
        bot,
        Options::new(webhook_address, "https://example.org/tg".parse().unwrap()),
    )
    .await
    .expect("set_webhook must succeed");

    // Wait for the server to come up (the bind happens in a spawned task),
    // otherwise an immediate "refused" would race with the startup.
    let mut up = false;
    for _ in 0..100 {
        if TcpStream::connect_timeout(&webhook_address, Duration::from_millis(100)).is_ok() {
            up = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(up, "webhook server did not come up");

    // Stop without ever delivering a request.
    let stop_token = listener.stop_token();
    stop_token.stop();

    // The server must eventually stop accepting connections.
    let mut refused = false;
    for _ in 0..100 {
        match TcpStream::connect_timeout(&webhook_address, Duration::from_millis(100)) {
            Err(_) => {
                refused = true;
                break;
            }
            Ok(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
    assert!(refused, "webhook server did not shut down after the stop token fired");

    assert_eq!(set_webhook_calls.load(Ordering::SeqCst), 1, "set_webhook must be called once");
    assert_eq!(
        delete_webhook_calls.load(Ordering::SeqCst),
        1,
        "graceful shutdown must delete the webhook"
    );

    drop(server);
}
