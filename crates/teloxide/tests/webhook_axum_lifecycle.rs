//! Regression tests for the axum webhook listener lifecycle.
//!
//! These tests require the `webhooks-axum` feature and use only local
//! resources: a mock Bot API server and a pre-occupied TCP port.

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
    update_listeners::webhooks::{self, Options},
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
async fn axum_binds_before_registering_webhook() {
    // Occupy the port that `axum()` will try to bind, so binding fails.
    let blocking_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = blocking_listener.local_addr().unwrap();

    // Mock Bot API server: `set_webhook` must never reach it.
    let api = TcpListener::bind("127.0.0.1:0").unwrap();
    let api_url = format!("http://{}", api.local_addr().unwrap()).parse().unwrap();
    let api_calls = Arc::new(AtomicUsize::new(0));
    let api_calls_server = Arc::clone(&api_calls);

    let server = thread::spawn(move || {
        for _ in 0..8 {
            let Ok((mut conn, _)) = api.accept() else { break };
            let Some(_raw) = try_read_http_request(&mut conn) else { continue };
            api_calls_server.fetch_add(1, Ordering::SeqCst);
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

    let bot = Bot::new("123:offline").set_api_url(api_url);
    let options = Options::new(address, "https://example.org/tg".parse().unwrap());

    // Before the fix, binding happened in a detached spawned task *after*
    // `set_webhook` had already been sent, so this call returned `Ok` and the
    // webhook stayed registered with no server behind it; the bind failure
    // only panicked inside the detached task.
    let join = tokio::spawn(webhooks::axum(bot, options)).await;
    let panic = match join {
        Err(join_error) => join_error.into_panic(),
        Ok(Ok(_listener)) => panic!("axum() succeeded even though binding had to fail"),
        Ok(Err(err)) => panic!("axum() failed with a bot error instead of bind panic: {err}"),
    };
    let panic_message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or_default();
    assert!(
        panic_message.contains("Couldn't bind to the address"),
        "expected a bind panic, got: {panic_message}"
    );

    // The registration must not have happened at all. Give the mock server a
    // moment to observe (the absence of) connections.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        api_calls.load(Ordering::SeqCst),
        0,
        "set_webhook was called even though binding failed"
    );

    drop(server);
}
