//! Regression test for audit candidate B6R-01 (maintainer-triaged P0,
//! docs/audit/candidates.md): the polling stream must not issue the next
//! `getUpdates` request with an offset frozen before the buffered batch
//! has been delivered to the consumer. Every drained batch must be
//! delivered exactly once, and the request offset must be
//! `last_delivered_update_id + 1` (Telegram getUpdates contract:
//! "recalculate offset after each server response").

mod support;

use std::{io::Write, time::Duration};

use futures::{Stream, StreamExt};
use serde_json::{json, Value};
use support::read_http_request;
use teloxide::{
    prelude::*,
    update_listeners::{AsUpdateStream, Polling, UpdateListener},
};
use tokio::net::TcpListener;

struct Exchange {
    offset: i64,
    graceful: bool,
    ids: Vec<u32>,
}

async fn serve(listener: TcpListener, exchanges: Vec<Exchange>) {
    for (index, exchange) in exchanges.into_iter().enumerate() {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = socket.into_std().unwrap();
        socket.set_nonblocking(false).unwrap();
        tokio::task::spawn_blocking(move || {
            socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            let raw = read_http_request(&mut socket);
            let (head, body) = std::str::from_utf8(&raw).unwrap().split_once("\r\n\r\n").unwrap();
            assert!(head.starts_with("POST /bot123:offline/GetUpdates "), "{head}");
            let body: Value = serde_json::from_str(body).unwrap();
            assert_eq!(body["offset"], json!(exchange.offset), "request {}", index + 1);
            if exchange.graceful {
                assert_eq!(body.get("limit"), Some(&json!(1)), "request {}", index + 1);
            }
            let updates: Vec<Value> = exchange
                .ids
                .iter()
                .map(|id| json!({"update_id": id, "future_update": {}}))
                .collect();
            let response = json!({"ok": true, "result": updates}).to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn drained_batch_is_delivered_once_and_next_request_uses_delivered_watermark() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let url = format!("http://{addr}").parse().unwrap();
    let mut polling = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .backoff_strategy(|_| Duration::ZERO)
        .build();

    let exchanges = vec![
        Exchange { offset: 0, graceful: false, ids: vec![10, 11] },
        // After the consumer has drained [10, 11], the next request must
        // confirm up to 11: offset 12. A prefetch issued with the stale
        // offset 0 redelivers the batch (audit B6R-01).
        Exchange { offset: 12, graceful: false, ids: vec![12] },
        Exchange { offset: 13, graceful: true, ids: vec![] },
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token = polling.stop_token();
            let mut stream = Box::pin(polling.as_stream());
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 10);
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 11);
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 12);
            token.stop();
            assert!(stream.next().await.is_none(), "graceful stop ends the stream");
        });
    })
    .await
    .expect("scripted request sequence completes");
}

/// Randomized state-machine test (audit B6R-01 protocol): a fake Telegram
/// server with real `getUpdates` offset semantics (returns updates with
/// id >= offset) and a scripted fault schedule (empty batches, a 429, a
/// dropped connection), driven against a consumer that randomly drains,
/// recreates the stream mid-buffer, or stops. Invariants: delivery is
/// strictly increasing and duplicate-free, request offsets never regress,
/// and no offset ever acknowledges an undelivered update.
#[tokio::test]
async fn randomized_polling_never_redelivers_or_acknowledges_ahead() {
    use std::sync::{Arc, Mutex};

    // Update ids with gaps, generated deterministically.
    let mut ids = Vec::new();
    let mut next_id = 100u32;
    let mut seed = 0x1234_5678u64;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    while ids.len() < 30 {
        ids.push(next_id);
        next_id += 1 + (rand() % 3) as u32;
    }
    let total = ids.len();

    // (offset, updates_returned, failed_or_dropped, graceful_shutdown_ack)
    type Seen = (i64, usize, bool, bool);
    let offsets_seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
    let server_offsets = offsets_seen.clone();
    let server_ids = ids.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();

    // Fake server: request script by index (0-based, graceful ack last):
    // batch sizes [3, empty, 2, 429, 4, drop, rest, ...].
    let server = async move {
        let mut step = 0usize;
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = socket.into_std().unwrap();
            socket.set_nonblocking(false).unwrap();
            let step_now = step;
            step += 1;
            let seen = server_offsets.clone();
            let all = server_ids.clone();
            let graceful = tokio::task::spawn_blocking(move || {
                socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
                let raw = read_http_request(&mut socket);
                let (head, body) =
                    std::str::from_utf8(&raw).unwrap().split_once("\r\n\r\n").unwrap();
                assert!(head.starts_with("POST /bot123:offline/GetUpdates "), "{head}");
                let body: Value = serde_json::from_str(body).unwrap();
                let offset = body["offset"].as_i64().unwrap();
                let limit = body.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
                let graceful = limit == 1 && body.get("timeout").and_then(Value::as_u64) == Some(0);
                let batch = |n: usize| -> Vec<Value> {
                    all.iter()
                        .filter(|id| i64::from(**id) >= offset)
                        .take(n.min(limit))
                        .map(|id| json!({"update_id": id, "future_update": {}}))
                        .collect()
                };
                let mut respond = |status: &str, payload: Value| {
                    let response = payload.to_string();
                    write!(
                        socket,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: \
                         {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .unwrap();
                };
                let record = |returned: usize, failed: bool| {
                    seen.lock().unwrap().push((offset, returned, failed, graceful));
                };
                match step_now {
                    0 => {
                        let b = batch(3);
                        record(b.len(), false);
                        respond("200 OK", json!({"ok": true, "result": b}));
                    }
                    1 => {
                        record(0, false);
                        respond("200 OK", json!({"ok": true, "result": []}));
                    }
                    2 => {
                        let b = batch(2);
                        record(b.len(), false);
                        respond("200 OK", json!({"ok": true, "result": b}));
                    }
                    3 => {
                        record(0, true);
                        respond(
                            "429 Too Many Requests",
                            json!({"ok": false, "error_code": 429, "description": "Too Many Requests: offline fixture", "parameters": {"retry_after": 0}}),
                        );
                    }
                    4 => {
                        let b = batch(4);
                        record(b.len(), false);
                        respond("200 OK", json!({"ok": true, "result": b}));
                    }
                    5 => {
                        record(0, true);
                    } // dropped connection (ambiguous transport outcome)
                    _ => {
                        let b = batch(100);
                        record(b.len(), false);
                        respond("200 OK", json!({"ok": true, "result": b}));
                    }
                }
            });
            let _ = graceful.await;
        }
    };

    let url = format!("http://{addr}").parse().unwrap();
    let mut polling = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .backoff_strategy(|_| Duration::ZERO)
        .build();

    let client = async {
        let mut delivered: Vec<u32> = Vec::new();
        let mut token = polling.stop_token();
        let mut stream = Box::pin(polling.as_stream());
        let mut guard = 0usize;
        while delivered.len() < total {
            guard += 1;
            assert!(guard < 500, "client loop must make progress");
            match rand() % 10 {
                // Occasionally recreate the stream mid-buffer: buffered
                // but undelivered updates must be redelivered exactly
                // once via the watermark, never acked early.
                0 => {
                    drop(stream);
                    drop(token);
                    token = polling.stop_token();
                    stream = Box::pin(polling.as_stream());
                }
                _ => match tokio::time::timeout(Duration::from_secs(5), stream.next()).await {
                    Ok(Some(Ok(upd))) => {
                        assert!(
                            delivered.last().is_none_or(|last| upd.id.0 > *last),
                            "delivery must be strictly increasing, got {} after {:?}",
                            upd.id.0,
                            delivered.last()
                        );
                        delivered.push(upd.id.0);
                    }
                    Ok(Some(Err(err))) => {
                        // Scripted transport faults (429 / drop) surface
                        // as poll errors; the stream must recover.
                        let _ = err;
                    }
                    Ok(None) => break,
                    Err(_) => panic!("polling stream stalled"),
                },
            }
        }
        token.stop();
        while let Some(item) = stream.next().await {
            if let Ok(upd) = item {
                assert!(
                    delivered.last().is_none_or(|last| upd.id.0 > *last),
                    "post-stop delivery must stay increasing"
                );
                delivered.push(upd.id.0);
            }
        }
        assert_eq!(delivered, ids, "every update delivered exactly once, in order");
    };

    let server_handle = tokio::spawn(server);
    let outcome = tokio::time::timeout(Duration::from_secs(30), client).await;
    server_handle.abort();
    outcome.expect("randomized polling scenario completes");

    let seen = offsets_seen.lock().unwrap();
    assert!(!seen.is_empty(), "server must have seen requests");
    assert_eq!(seen[0].0, 0, "first request starts at offset 0");
    // Normal (non-graceful) requests: offsets never regress, and an
    // offset may repeat only when the previous response delivered
    // nothing new (empty batch or transport/API failure). Repeating an
    // offset after a delivering response is exactly the stale-prefetch
    // double-delivery mutant (audit B6R-01) and must be caught here
    // even when the consumer-side duplicate check is masked by
    // stream recreation timing.
    let normal: Vec<(i64, usize, bool)> = seen
        .iter()
        .filter(|(_, _, _, graceful)| !graceful)
        .map(|(off, returned, failed, _)| (*off, *returned, *failed))
        .collect();
    for pair in normal.windows(2) {
        let (prev_off, prev_returned, _prev_failed) = pair[0];
        let (off, _, _) = pair[1];
        assert!(off >= prev_off, "offsets never regress: {normal:?}");
        assert!(
            off != prev_off || prev_returned == 0,
            "offset {prev_off} repeated after delivering {prev_returned} updates (stale prefetch \
             double delivery): {normal:?}"
        );
        assert!(
            off == 0 || ids.contains(&((off - 1) as u32)),
            "offset {off} must acknowledge exactly a delivered update: {normal:?}"
        );
    }
}

/// Negative-control companion (maintainer review): dropping the stream
/// after a batch was buffered but before its first item was yielded
/// must NOT acknowledge the batch. The recreated stream must request
/// offset 0 again (nothing delivered yet), and no prefetch request may
/// have been issued before the drop. Detects the premature-ack mutant
/// (advance watermark at buffer time) and the stale-prefetch mutant.
///
/// Synchronization is two-phase gate-based: the server writes headers,
/// waits, then writes the body. Polls before the body lands are
/// unambiguously "waiting" polls; the first poll that starts after the
/// body write completed is the buffering poll (it returns Pending with
/// the fix, Ready-to-yield on the following poll). Dropping there is
/// deterministic — no Pending counting.
#[tokio::test]
async fn drop_after_buffering_before_first_yield_does_not_acknowledge() {
    use std::{
        pin::Pin,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
        task::{Context, Poll},
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let url = format!("http://{addr}").parse().unwrap();
    let mut polling = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .backoff_strategy(|_| Duration::ZERO)
        .build();

    let requests_seen: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
    let headers_written = Arc::new(AtomicBool::new(false));
    let release_body = Arc::new(AtomicBool::new(false));
    let body_written = Arc::new(AtomicBool::new(false));
    let server_seen = requests_seen.clone();
    let server_headers = headers_written.clone();
    let server_release = release_body.clone();
    let server_written = body_written.clone();
    let exchanges = vec![
        Exchange { offset: 0, graceful: false, ids: vec![10, 11] },
        Exchange { offset: 0, graceful: false, ids: vec![10, 11] },
        Exchange { offset: 12, graceful: true, ids: vec![] },
    ];
    let server = async move {
        for (index, exchange) in exchanges.into_iter().enumerate() {
            let (socket, _) = listener.accept().await.unwrap();
            *server_seen.lock().unwrap() += 1;
            let mut socket = socket.into_std().unwrap();
            socket.set_nonblocking(false).unwrap();
            let headers_flag = server_headers.clone();
            let release = server_release.clone();
            let written = server_written.clone();
            tokio::task::spawn_blocking(move || {
                socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
                let raw = read_http_request(&mut socket);
                let (head, body) =
                    std::str::from_utf8(&raw).unwrap().split_once("\r\n\r\n").unwrap();
                assert!(head.starts_with("POST /bot123:offline/GetUpdates "), "{head}");
                let body: Value = serde_json::from_str(body).unwrap();
                assert_eq!(body["offset"], json!(exchange.offset), "request {}", index + 1);
                if exchange.graceful {
                    assert_eq!(body.get("limit"), Some(&json!(1)), "request {}", index + 1);
                }
                let updates: Vec<Value> = exchange
                    .ids
                    .iter()
                    .map(|id| json!({"update_id": id, "future_update": {}}))
                    .collect();
                let response = json!({"ok": true, "result": updates}).to_string();
                if index == 0 {
                    // Two-phase gate: headers first, body only after release.
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                         {}\r\nConnection: close\r\n\r\n",
                        response.len()
                    )
                    .unwrap();
                    socket.flush().unwrap();
                    headers_flag.store(true, Ordering::SeqCst);
                    for _ in 0..5000 {
                        if release.load(Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    write!(socket, "{response}").unwrap();
                    socket.flush().unwrap();
                    written.store(true, Ordering::SeqCst);
                } else {
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                         {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .unwrap();
                }
            })
            .await
            .unwrap();
        }
    };
    let server_handle = tokio::spawn(server);

    let outcome = tokio::time::timeout(Duration::from_secs(10), async {
        let token = polling.stop_token();
        let mut stream = Box::pin(polling.as_stream());
        let waker = futures::task::noop_waker();
        let mut cx = Context::from_waker(&waker);

        // Phase 1: poll until response headers landed (all polls before
        // this are unambiguously waiting-for-response polls).
        loop {
            match Pin::as_mut(&mut stream).poll_next(&mut cx) {
                Poll::Pending => {
                    if headers_written.load(Ordering::SeqCst) {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
                other => panic!("unexpected poll result before headers: {other:?}"),
            }
        }
        // Phase 2: release the body, then poll until the first poll
        // that starts after the body write landed. With the fix that
        // poll buffers the batch and returns Pending; the next poll
        // would yield item 10 — drop the stream instead.
        release_body.store(true, Ordering::SeqCst);
        loop {
            let written_before = body_written.load(Ordering::SeqCst);
            match Pin::as_mut(&mut stream).poll_next(&mut cx) {
                Poll::Ready(Some(Ok(upd))) => {
                    panic!("stream yielded {} before the drop point (test drive drifted)", upd.id.0)
                }
                Poll::Ready(Some(Err(err))) => panic!("unexpected poll error: {err:?}"),
                Poll::Ready(None) => panic!("stream ended before buffering"),
                Poll::Pending => {
                    if written_before {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }
        }
        assert_eq!(
            *requests_seen.lock().unwrap(),
            1,
            "no prefetch request may be issued before buffer drain"
        );
        drop(stream);
        drop(token);

        // Recreated stream: nothing was delivered, so offset must be 0
        // again (premature ack would request 12 and lose [10, 11]).
        let token2 = polling.stop_token();
        let mut stream2 = Box::pin(polling.as_stream());
        assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 10);
        assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 11);
        token2.stop();
        assert!(stream2.next().await.is_none(), "graceful stop ends the stream");
    })
    .await;
    server_handle.abort();
    outcome.expect("drop-after-buffering scenario completes");
}
