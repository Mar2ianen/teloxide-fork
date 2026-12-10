//! Regression tests for the `CacheMe` invalidation policy on mutation
//! outcomes that Telegram has not definitively answered.
//!
//! The policy under test:
//!
//! - a mutation confirmed applied invalidates the cache;
//! - a mutation whose outcome is unknown — dropped in flight after it was
//!   started, a transport failure, an unparseable response — invalidates the
//!   cache, because it may have been applied;
//! - every error outcome invalidates the cache, including a definitive Telegram
//!   refusal: the adaptor must stay usable with arbitrary user error types it
//!   cannot classify without a trait bound on every `Requester` user, so
//!   refusals are treated as potentially-applied. The cost is one extra
//!   `getMe`; correctness is unaffected;
//! - a mutation future dropped before its first poll never reached the wire and
//!   must not invalidate the cache.
//!
//! Every scenario drives a real HTTP conversation against a local mock Bot
//! API server. The server answers the first `getMe` with one bot name and any
//! later `getMe` with a different one, so serving a request from the cache is
//! always distinguishable from reaching the network.

#![cfg(feature = "cache_me")]

use std::{
    future::Future,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    pin::Pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

use serde_json::json;
use teloxide_core::{adaptors::CacheMe, prelude::*, Bot};

const WAIT: Duration = Duration::from_secs(5);

const CACHED_NAME: &str = "cached-state";
const FRESH_NAME: &str = "fresh-state";

fn self_info(first_name: &str) -> serde_json::Value {
    json!({
        "id": 123,
        "is_bot": true,
        "first_name": first_name,
        "can_join_groups": false,
        "can_read_all_group_messages": false,
        "supports_inline_queries": false,
        "needs_inline_query_location": false,
        "can_connect_to_business": false,
        "supports_guest_queries": false,
        "supports_join_request_queries": false,
        "has_topics_enabled": false,
        "allows_users_to_create_topics": false,
        "has_topic_sidebar": false,
        "can_manage_bots": false,
        "has_main_web_app": false
    })
}

/// Reads a complete request from the test client, or skips an abandoned
/// connection. This fixture uses Content-Length framing, not chunked bodies.
fn read_request_tolerant(stream: &mut TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_secs(3))).expect("set mock read timeout");
    read_fixed_request(stream)
}

fn read_fixed_request(mut reader: impl Read) -> Option<String> {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
            break pos + 4;
        }
        let size = reader.read(&mut chunk).ok()?;
        if size == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..size]);
        if buf.len() > 64 * 1024 {
            return None;
        }
    };
    let headers = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut content_length = None;
    for line in headers.lines().skip(1).filter(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return None;
        }
        if name.eq_ignore_ascii_case("content-length")
            && content_length.replace(value.trim().parse::<usize>().ok()?).is_some()
        {
            return None;
        }
    }
    let mut remaining = content_length.unwrap_or(0).saturating_sub(buf.len() - header_end);
    while remaining > 0 {
        let at_most = remaining.min(chunk.len());
        let size = reader.read(&mut chunk[..at_most]).ok()?;
        if size == 0 {
            return None;
        }
        remaining -= size;
    }
    Some(headers.to_ascii_lowercase())
}

#[test]
fn mock_reader_requires_the_entire_request() {
    let complete = b"POST /setMyName HTTP/1.1\r\nContent-Length: 4\r\n\r\nbody";
    assert!(read_fixed_request(complete.as_slice()).is_some());

    for cutoff in 0..complete.len() {
        assert!(read_fixed_request(&complete[..cutoff]).is_none(), "cutoff: {cutoff}");
    }
}

fn request_path(request: &str) -> Option<&str> {
    let request_line = request.lines().next()?;
    let path = request_line.split_whitespace().nth(1)?;
    path.split('?').next()
}

fn write_body(stream: &mut TcpStream, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: \
         close\r\n\r\n{}",
        body.len(),
        body
    );
}

fn write_result(stream: &mut TcpStream, result: serde_json::Value) {
    let body = json!({"ok": true, "result": result}).to_string();
    write_body(stream, &body);
}

fn write_api_error(stream: &mut TcpStream) {
    let body = json!({
        "ok": false,
        "error_code": 400,
        "description": "Bad Request: name is too long"
    })
    .to_string();
    write_body(stream, &body);
}

fn is_get_me(path: &str) -> bool {
    path.ends_with("/getme")
}

fn is_set_my_name(path: &str) -> bool {
    path.ends_with("/setmyname")
}

/// A handle for stopping the loop-based mock server.
struct ServerHandle {
    stop: mpsc::Sender<()>,
    addr: std::net::SocketAddr,
    join: thread::JoinHandle<()>,
}

impl ServerHandle {
    /// Stops the server thread. A dummy connection unblocks the accepting
    /// loop; the connection carries no request and is skipped by the server.
    fn stop(self) {
        let _ = self.stop.send(());
        let _ = TcpStream::connect(self.addr);
        if let Err(panic) = self.join.join() {
            std::panic::resume_unwind(panic);
        }
    }
}

/// Starts a loop-based mock Bot API server.
///
/// `handle` runs for every fully-read request and decides the response;
/// connections that vanish before a complete request arrives are skipped,
/// which is required for dropped in-flight requests. The handler runs on a
/// single dedicated thread, so ordinary interior mutability is enough to keep
/// per-test state.
fn spawn_server(
    handle: impl Fn(&str, &mut TcpStream) + Send + 'static,
) -> (reqwest::Url, ServerHandle) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let url: reqwest::Url = format!("http://{addr}").parse().unwrap();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let join = thread::spawn(move || loop {
        if stop_rx.try_recv().is_ok() {
            return;
        }
        let (mut conn, _) = match listener.accept() {
            Ok(accepted) => accepted,
            Err(_) => return,
        };
        if stop_rx.try_recv().is_ok() {
            return;
        }
        match read_request_tolerant(&mut conn) {
            Some(request) => match request_path(&request) {
                Some(path) => handle(path, &mut conn),
                None => continue,
            },
            None => continue,
        }
    });
    (url, ServerHandle { stop: stop_tx, addr, join })
}

#[test]
#[should_panic(expected = "mock handler panic")]
fn mock_stop_propagates_handler_panics() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (url, server) = spawn_server(move |_, _| {
        entered_tx.send(()).unwrap();
        panic!("mock handler panic");
    });
    let mut conn = TcpStream::connect(("127.0.0.1", url.port().unwrap())).unwrap();
    conn.write_all(b"POST /setMyName HTTP/1.1\r\nContent-Length: 0\r\n\r\n").unwrap();
    entered_rx.recv_timeout(WAIT).unwrap();
    server.stop();
}

/// A `getMe` responder that names the first response `CACHED_NAME` and every
/// later one `FRESH_NAME`, making cache hits network-observable.
#[derive(Default)]
struct CountingGetMe {
    count: AtomicUsize,
}

impl CountingGetMe {
    fn respond(&self, conn: &mut TcpStream) {
        let served = self.count.fetch_add(1, Ordering::SeqCst);
        let name = if served == 0 { CACHED_NAME } else { FRESH_NAME };
        write_result(conn, self_info(name));
    }
}

/// Drives the request until the mock server confirms receipt. The server
/// withholds the response until the caller has dropped the mutation.
async fn wait_for_mutation_request<F: Future>(
    mutation: Pin<&mut F>,
    received: &mut tokio::sync::mpsc::Receiver<()>,
) {
    tokio::select! {
        result = tokio::time::timeout(WAIT, received.recv()) => {
            assert_eq!(result.expect("server never received the mutation"), Some(()));
        }
        _ = mutation => panic!("mutation completed before the server released its response"),
    }
}

/// A dropped in-flight mutation leaves the outcome unknown: the cache must be
/// invalidated so the next `get_me` observes the real bot state.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropped_in_flight_mutation_invalidates_cache() {
    let get_me = Arc::new(CountingGetMe::default());
    let responder = Arc::clone(&get_me);
    let (seen_tx, mut seen_rx) = tokio::sync::mpsc::channel(1);
    let (release_tx, release_rx) = mpsc::channel::<()>();

    let (url, server) = spawn_server(move |path, conn| {
        if is_get_me(path) {
            responder.respond(conn);
        } else if is_set_my_name(path) {
            seen_tx.try_send(()).unwrap();
            release_rx.recv_timeout(WAIT).unwrap();
            // The future has been dropped. Close without responding.
        }
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let me = cached.get_me().await.unwrap();
    assert_eq!(me.user.first_name, CACHED_NAME);

    let mut mutation = Box::pin(cached.set_my_name().send());
    wait_for_mutation_request(mutation.as_mut(), &mut seen_rx).await;
    drop(mutation);
    release_tx.send(()).unwrap();

    let me = cached.get_me().await.unwrap();
    assert_eq!(
        me.user.first_name, FRESH_NAME,
        "get_me after a dropped in-flight mutation must not be served from the stale cache"
    );
    assert_eq!(get_me.count.load(Ordering::SeqCst), 2);
    server.stop();
}

/// A mutation future dropped before its first poll never reached the wire:
/// the cache must stay valid and the next `get_me` must be served locally.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn never_polled_drop_keeps_cache() {
    let get_me = Arc::new(CountingGetMe::default());
    let responder = Arc::clone(&get_me);

    let (url, server) = spawn_server(move |path, conn| {
        if is_get_me(path) {
            responder.respond(conn);
        }
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let me = cached.get_me().await.unwrap();
    assert_eq!(me.user.first_name, CACHED_NAME);

    // Both lazy levels of the request must be safe to drop without polling.
    drop(cached.set_my_name());
    drop(cached.set_my_name().send());

    let me = cached.get_me().await.unwrap();
    assert_eq!(
        me.user.first_name, CACHED_NAME,
        "get_me after a never-polled drop must be served from the still-valid cache"
    );
    assert_eq!(get_me.count.load(Ordering::SeqCst), 1);
    server.stop();
}

/// A definitive Telegram rejection still invalidates the cache: the adaptor
/// cannot classify arbitrary user error types without a trait bound on every
/// `Requester` user, so refusals are treated as potentially-applied. The
/// cached value is dropped and the next `getMe` observes the real (unchanged)
/// state from the network.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn confirmed_api_rejection_invalidates_cache() {
    let get_me = Arc::new(CountingGetMe::default());
    let responder = Arc::clone(&get_me);

    let (url, server) = spawn_server(move |path, conn| {
        if is_get_me(path) {
            responder.respond(conn);
        } else if is_set_my_name(path) {
            write_api_error(conn);
        }
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let me = cached.get_me().await.unwrap();
    assert_eq!(me.user.first_name, CACHED_NAME);

    let error = cached.set_my_name().await.unwrap_err();
    assert!(
        matches!(error, teloxide_core::RequestError::Api(_)),
        "expected a definitive API rejection, got: {error:?}"
    );

    let me = cached.get_me().await.unwrap();
    assert_eq!(
        me.user.first_name, FRESH_NAME,
        "get_me after an API rejection must reach the network: the refusal is treated as \
         potentially-applied"
    );
    assert_eq!(get_me.count.load(Ordering::SeqCst), 2);
    server.stop();
}

/// A transport-level failure after the request was sent leaves the outcome
/// unknown: the mutation may have been applied, so the cache must be
/// invalidated and the next `get_me` must observe the real state.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transport_failure_invalidates_cache() {
    let get_me = Arc::new(CountingGetMe::default());
    let responder = Arc::clone(&get_me);

    let (url, server) = spawn_server(move |path, conn| {
        if is_get_me(path) {
            responder.respond(conn);
        } else if is_set_my_name(path) {
            // Read the request, then vanish without responding.
            let _ = conn.shutdown(std::net::Shutdown::Both);
        }
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let me = cached.get_me().await.unwrap();
    assert_eq!(me.user.first_name, CACHED_NAME);

    let error = cached.set_my_name().await.unwrap_err();
    assert!(
        matches!(error, teloxide_core::RequestError::Network(_)),
        "expected a transport failure, got: {error:?}"
    );

    let me = cached.get_me().await.unwrap();
    assert_eq!(
        me.user.first_name, FRESH_NAME,
        "get_me after a transport failure must not be served from the stale cache"
    );
    assert_eq!(get_me.count.load(Ordering::SeqCst), 2);
    server.stop();
}

/// An unparseable response leaves the outcome unknown: the mutation may have
/// succeeded even though the answer could not be decoded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unparseable_response_invalidates_cache() {
    let get_me = Arc::new(CountingGetMe::default());
    let responder = Arc::clone(&get_me);

    let (url, server) = spawn_server(move |path, conn| {
        if is_get_me(path) {
            responder.respond(conn);
        } else if is_set_my_name(path) {
            // ok:true with an unusable result: the server may have applied
            // the mutation, but the client cannot know it from this answer.
            write_body(conn, r#"{"ok": true, "result": null}"#);
        }
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let me = cached.get_me().await.unwrap();
    assert_eq!(me.user.first_name, CACHED_NAME);

    let error = cached.set_my_name().await.unwrap_err();
    assert!(
        matches!(error, teloxide_core::RequestError::InvalidJson { .. }),
        "expected an unparseable response, got: {error:?}"
    );

    let me = cached.get_me().await.unwrap();
    assert_eq!(
        me.user.first_name, FRESH_NAME,
        "get_me after an unparseable response must not be served from the stale cache"
    );
    assert_eq!(get_me.count.load(Ordering::SeqCst), 2);
    server.stop();
}

/// Concurrent mutations: one is dropped in flight, the other is definitively
/// rejected afterwards. The rejection completing after the drop must not
/// resurrect the cache: the next `get_me` must still reach the network.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejection_after_dropped_in_flight_mutation_keeps_cache_invalidated() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let (both_accepted_tx, mut both_accepted_rx) = tokio::sync::mpsc::channel(1);
    let (release_tx, release_rx) = mpsc::channel::<()>();

    let server = thread::spawn(move || {
        // 1. The initial getMe fills the cache.
        let (mut conn, _) = listener.accept().unwrap();
        let request = read_request_tolerant(&mut conn).expect("initial getMe request");
        assert!(request_path(&request).is_some_and(is_get_me));
        write_result(&mut conn, self_info(CACHED_NAME));

        // 2. Two concurrent setmyname connections; read both fully.
        let (mut first, _) = listener.accept().unwrap();
        let first_request = read_request_tolerant(&mut first).expect("first mutation request");
        assert!(request_path(&first_request).is_some_and(is_set_my_name));
        let (mut second, _) = listener.accept().unwrap();
        let second_request = read_request_tolerant(&mut second).expect("second mutation request");
        assert!(request_path(&second_request).is_some_and(is_set_my_name));
        both_accepted_tx.try_send(()).unwrap();

        // 3. Respond with the definitive rejection only after the caller has dropped
        //    one of the in-flight futures.
        release_rx.recv_timeout(WAIT).unwrap();
        write_api_error(&mut first);
        write_api_error(&mut second);

        // 4. Serve the post-drop getMe with the fresh state.
        let (mut conn, _) = listener.accept().unwrap();
        let request = read_request_tolerant(&mut conn).expect("final getMe request");
        assert!(request_path(&request).is_some_and(is_get_me));
        write_result(&mut conn, self_info(FRESH_NAME));
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let me = cached.get_me().await.unwrap();
    assert_eq!(me.user.first_name, CACHED_NAME);

    // Mutation A is awaited to completion (a definitive rejection).
    let rejected = {
        let cached = cached.clone();
        tokio::spawn(async move { cached.set_my_name().await })
    };

    // Mutation B is started, left in flight, then dropped. The request bytes
    // are written across several polls, so B keeps being polled until the
    // server confirms that both mutation requests were read.
    let mut dropped = Box::pin(cached.set_my_name().send());
    wait_for_mutation_request(dropped.as_mut(), &mut both_accepted_rx).await;
    drop(dropped);
    release_tx.send(()).unwrap();

    let error = rejected.await.unwrap().unwrap_err();
    assert!(
        matches!(error, teloxide_core::RequestError::Api(_)),
        "expected a definitive API rejection, got: {error:?}"
    );

    let me = cached.get_me().await.unwrap();
    assert_eq!(
        me.user.first_name, FRESH_NAME,
        "the late rejection must not resurrect the cache invalidated by the dropped mutation"
    );
    server.join().unwrap();
}
