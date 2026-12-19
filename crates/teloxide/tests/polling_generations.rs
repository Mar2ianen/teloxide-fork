//! Regression tests for #214: polling generations.
//!
//! The offset watermark (`last issued update id + 1`) and the one-time
//! initial-drop state live in the parent `Polling`, not in a stream
//! generation. A stream recreation must therefore resume at the last
//! *issued* update + 1 — never at `0`, never at the last *buffered*
//! (but unissued) update + 1 — and a stop token from an earlier
//! generation must not stop a later stream.

mod support;

use std::{
    io::Write,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures::StreamExt;
use serde_json::{json, Value};
use support::read_http_request;
use telorite::{
    prelude::*,
    update_listeners::{AsUpdateStream, Polling, UpdateListener},
};
use tokio::{net::TcpListener, sync::oneshot};

enum Action {
    /// Respond `200 OK` with these update ids as `result`.
    Updates(Vec<u32>),
    /// Respond with an explicit Telegram API error (400).
    ApiError,
    /// Respond with a parameterized Bot API rejection.
    ApiErrorWithParameters(u16, Value),
    /// Send a response whose payload cannot be decoded as a Bot API envelope.
    InvalidJson,
    /// Respond with the given HTTP status and an `ok:false` envelope
    /// carrying that `error_code` (used to exercise the core 5xx delay
    /// inside a polling cycle).
    Status(u16),
    /// Close the connection without any response (ambiguous transport
    /// outcome: the request may or may not have been applied).
    DropConnection,
    /// Acknowledge receipt to the test but keep the HTTP response pending.
    HoldResponse(oneshot::Sender<()>),
}

struct Exchange {
    offset: i64,
    graceful: bool,
    expected_timeout: Option<u32>,
    action: Action,
}

impl Exchange {
    fn new(offset: i64, ids: &[u32]) -> Self {
        Self {
            offset,
            graceful: false,
            expected_timeout: None,
            action: Action::Updates(ids.to_vec()),
        }
    }

    fn graceful(offset: i64, ids: &[u32]) -> Self {
        Self {
            offset,
            graceful: true,
            expected_timeout: Some(0),
            action: Action::Updates(ids.to_vec()),
        }
    }

    fn api_error(offset: i64) -> Self {
        Self { offset, graceful: false, expected_timeout: None, action: Action::ApiError }
    }

    fn drop_connection(offset: i64) -> Self {
        Self { offset, graceful: false, expected_timeout: None, action: Action::DropConnection }
    }
}

async fn serve(listener: TcpListener, exchanges: Vec<Exchange>) {
    serve_inner(listener, exchanges, None).await;
}

/// Like [`serve`], but records the arrival instant of every request
/// (after it is fully read) into `arrivals` when provided.
async fn serve_inner(
    listener: TcpListener,
    exchanges: Vec<Exchange>,
    arrivals: Option<Arc<Mutex<Vec<Instant>>>>,
) {
    let mut held_connections = Vec::new();
    for (index, exchange) in exchanges.into_iter().enumerate() {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = socket.into_std().unwrap();
        socket.set_nonblocking(false).unwrap();
        let arrivals = arrivals.clone();
        let held = tokio::task::spawn_blocking(move || {
            socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            let raw = read_http_request(&mut socket);
            if let Some(arrivals) = &arrivals {
                arrivals.lock().unwrap().push(Instant::now());
            }
            let (head, body) = std::str::from_utf8(&raw).unwrap().split_once("\r\n\r\n").unwrap();
            assert!(head.starts_with("POST /bot123:offline/GetUpdates "), "{head}");
            let body: Value = serde_json::from_str(body).unwrap();
            assert_eq!(body["offset"], json!(exchange.offset), "request {}", index + 1);
            if exchange.graceful {
                assert_eq!(body.get("limit"), Some(&json!(1)), "request {}", index + 1);
            }
            if let Some(timeout) = exchange.expected_timeout {
                assert_eq!(body.get("timeout"), Some(&json!(timeout)), "request {}", index + 1);
            }
            match exchange.action {
                Action::Updates(ids) => {
                    let updates: Vec<Value> =
                        ids.iter().map(|id| json!({"update_id": id, "future_update": {}})).collect();
                    let response = json!({"ok": true, "result": updates}).to_string();
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .unwrap();
                }
                Action::ApiError => {
                    let response = json!({"ok": false, "error_code": 400, "description": "Bad Request: offline fixture"}).to_string();
                    write!(
                        socket,
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .unwrap();
                }
                Action::ApiErrorWithParameters(status, parameters) => {
                    let response = json!({
                        "ok": false,
                        "error_code": status,
                        "description": "offline fixture",
                        "parameters": parameters,
                    })
                    .to_string();
                    write!(
                        socket,
                        "HTTP/1.1 {status} Rejected\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .unwrap();
                }
                Action::InvalidJson => {
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1\r\nConnection: close\r\n\r\n{{"
                    )
                    .unwrap();
                }
                Action::Status(status) => {
                    let reason = match status {
                        400 => "Bad Request",
                        500 => "Internal Server Error",
                        _ => "Status",
                    };
                    let response = json!({"ok": false, "error_code": status, "description": "offline fixture"}).to_string();
                    write!(
                        socket,
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .unwrap();
                }
                // Ambiguous outcome: consume the request, then close
                // without responding.
                Action::DropConnection => {}
                Action::HoldResponse(received) => {
                    received.send(()).unwrap();
                    return Some(socket);
                }
            }
            None
        })
        .await
        .unwrap();
        held_connections.extend(held);
    }
}

fn build_polling(addr: String, drop_pending: bool) -> Polling<Bot> {
    let url = format!("http://{addr}").parse().unwrap();
    let mut builder = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .backoff_strategy(|_| Duration::ZERO);
    if drop_pending {
        builder = builder.drop_pending_updates();
    }
    builder.build()
}

#[tokio::test]
async fn watermark_resumes_at_last_issued_plus_one_across_generations() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut polling = build_polling(addr, false);

    let exchanges = vec![
        Exchange::new(0, &[10, 11, 12]),
        // After issuing only 10 and dropping the stream, the next
        // generation must request offset 11 — not 0 (fresh stream),
        // not 13 (last buffered update of the dropped generation).
        Exchange::new(11, &[11, 12]),
        Exchange::graceful(13, &[]),
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token1 = polling.stop_token();
            let mut stream1 = Box::pin(polling.as_stream());
            assert_eq!(stream1.next().await.unwrap().unwrap().id.0, 10);
            drop(stream1);
            drop(token1);

            let token2 = polling.stop_token();
            let mut stream2 = Box::pin(polling.as_stream());
            assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 11);
            assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 12);
            token2.stop();
            assert!(stream2.next().await.is_none(), "graceful stop ends the stream");
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn repoll_after_graceful_none_does_not_reissue_ack_request() {
    // Hunt (dispatcher scout candidate 2): after a graceful stop the
    // stream returns None; termination must be sticky like the
    // stopping-error arm (force_stop). Re-polling must return None
    // immediately without issuing another acknowledgement request
    // (the scripted server has no third exchange to serve).
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut polling = build_polling(addr, false);

    let exchanges = vec![Exchange::new(0, &[10]), Exchange::graceful(11, &[])];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token = polling.stop_token();
            let mut stream = Box::pin(polling.as_stream());
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 10);
            token.stop();
            assert!(stream.next().await.is_none(), "graceful stop ends the stream");
            let repoll = tokio::time::timeout(Duration::from_secs(2), stream.next()).await;
            assert!(
                matches!(repoll, Ok(None)),
                "re-poll after None must be an immediate sticky None, got {repoll:?}"
            );
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn old_generation_token_does_not_stop_new_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut polling = build_polling(addr, false);

    let exchanges = vec![Exchange::new(0, &[20]), Exchange::graceful(21, &[])];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let old_token = polling.stop_token();
            let stream1 = Box::pin(polling.as_stream());
            drop(stream1);

            // Firing the previous generation's token must not affect
            // the next generation (and recreating the stream after
            // `stop_token` must not panic).
            old_token.stop();

            let token2 = polling.stop_token();
            let mut stream2 = Box::pin(polling.as_stream());
            assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 20);
            token2.stop();
            assert!(stream2.next().await.is_none());
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn stop_before_first_poll_does_not_acknowledge_unobserved_updates() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut polling = build_polling(addr, false);

    let exchanges = vec![
        // Graceful shutdown request; whatever it returns is discarded.
        Exchange::graceful(0, &[10, 11, 12]),
        // Nothing was issued, so the next generation still starts at 0.
        Exchange::new(0, &[10, 11]),
        Exchange::graceful(12, &[]),
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token1 = polling.stop_token();
            let mut stream1 = Box::pin(polling.as_stream());
            token1.stop();
            assert!(stream1.next().await.is_none());
            drop(stream1);

            let token2 = polling.stop_token();
            let mut stream2 = Box::pin(polling.as_stream());
            assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 10);
            assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 11);
            token2.stop();
            assert!(stream2.next().await.is_none());
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn successful_initial_drop_is_not_repeated_across_generations() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut polling = build_polling(addr, true);

    let exchanges = vec![
        Exchange::new(-1, &[41]),
        Exchange::new(42, &[42, 43]),
        // Second generation: ordinary request at the watermark
        // (42 was issued, so 43; 43 is still unissued), no repeated
        // destructive drop.
        Exchange::new(43, &[43]),
        Exchange::graceful(44, &[]),
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token1 = polling.stop_token();
            let mut stream1 = Box::pin(polling.as_stream());
            assert_eq!(stream1.next().await.unwrap().unwrap().id.0, 42);
            drop(stream1);
            drop(token1);

            let token2 = polling.stop_token();
            let mut stream2 = Box::pin(polling.as_stream());
            assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 43);
            token2.stop();
            assert!(stream2.next().await.is_none());
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn api_error_initial_drop_is_retried() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut polling = build_polling(addr, true);

    let exchanges = vec![
        Exchange::api_error(-1),
        // An explicit API rejection proves the drop was not applied,
        // so retrying the destructive request once is safe.
        Exchange::new(-1, &[41]),
        Exchange::new(42, &[42]),
        Exchange::graceful(43, &[]),
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token = polling.stop_token();
            let mut stream = Box::pin(polling.as_stream());
            assert!(stream.next().await.unwrap().is_err(), "the drop request is rejected");
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 42);
            token.stop();
            assert!(stream.next().await.is_none());
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn ambiguous_initial_drop_response_loss_is_not_replayed() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut polling = build_polling(addr, true);

    let exchanges = vec![
        // The response to the destructive drop is lost: it may or may
        // not have been applied server-side.
        Exchange::drop_connection(-1),
        // Documented #214 policy: never silently replay. Polling
        // continues with ordinary requests at the unchanged watermark.
        Exchange::new(0, &[30, 31]),
        Exchange::graceful(32, &[]),
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token = polling.stop_token();
            let mut stream = Box::pin(polling.as_stream());
            assert!(
                stream.next().await.unwrap().is_err(),
                "the lost drop response surfaces as an error"
            );
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 30);
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 31);
            token.stop();
            assert!(stream.next().await.is_none());
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn outbound_polling_replays_only_the_confirmed_rejection() {
    use telorite::outbound::{OutboundQueue, OutboundSettings};

    let initial_drop =
        |action| Exchange { offset: -1, graceful: false, expected_timeout: Some(0), action };
    for (kind, action, retry_offset) in [
        ("API rejection", Action::ApiError, -1),
        ("retry after", Action::ApiErrorWithParameters(429, json!({"retry_after": 0})), -1),
        (
            "migration",
            Action::ApiErrorWithParameters(400, json!({"migrate_to_chat_id": -1000000000042_i64})),
            -1,
        ),
        ("lost response", Action::DropConnection, 0),
        ("invalid envelope", Action::InvalidJson, 0),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let queue = OutboundQueue::new_spawn(OutboundSettings::default()).unwrap();
        let bot = Bot::new("123:offline").set_api_url(url).outbound(queue);
        let mut polling = Polling::builder(bot)
            .drop_pending_updates()
            .backoff_strategy(|_| Duration::ZERO)
            .build();

        let mut exchanges = vec![initial_drop(action)];
        if retry_offset < 0 {
            exchanges.push(Exchange::new(retry_offset, &[41]));
            exchanges.push(Exchange::new(42, &[42]));
        } else {
            exchanges.push(Exchange::new(0, &[42]));
        }
        exchanges.push(Exchange::graceful(43, &[]));

        tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(serve(listener, exchanges), async {
                let token = polling.stop_token();
                let mut stream = Box::pin(polling.as_stream());
                assert!(stream.next().await.unwrap().is_err());
                assert_eq!(stream.next().await.unwrap().unwrap().id.0, 42);
                token.stop();
                assert!(stream.next().await.is_none());
            });
        })
        .await
        .unwrap_or_else(|_| panic!("{kind}: outbound polling did not follow the expected offsets"));
    }
}

#[tokio::test]
async fn dropping_a_stream_cannot_replay_an_initial_drop_with_no_response() {
    cancelled_initial_drop_is_not_replayed(false).await;
}

#[tokio::test]
async fn stop_token_cannot_replay_an_initial_drop_with_no_response() {
    cancelled_initial_drop_is_not_replayed(true).await;
}

async fn cancelled_initial_drop_is_not_replayed(graceful_stop: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut polling = build_polling(listener.local_addr().unwrap().to_string(), true);
    let (received, accepted) = oneshot::channel();
    let mut exchanges = vec![Exchange {
        offset: -1,
        graceful: false,
        expected_timeout: None,
        action: Action::HoldResponse(received),
    }];
    if graceful_stop {
        exchanges.push(Exchange::graceful(0, &[]));
    }
    exchanges.extend([Exchange::new(0, &[51]), Exchange::graceful(52, &[])]);

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token1 = polling.stop_token();
            let mut stream1 = Box::pin(polling.as_stream());
            tokio::select! {
                accepted = accepted => accepted.expect("mock saw the destructive request"),
                _ = stream1.next() => panic!("destructive request completed without a response"),
            }
            if graceful_stop {
                token1.stop();
                assert!(stream1.next().await.is_none());
            }
            drop(stream1);

            let token2 = polling.stop_token();
            let mut stream2 = Box::pin(polling.as_stream());
            assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 51);
            token2.stop();
            assert!(stream2.next().await.is_none());
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn forgetting_unpolled_stream_keeps_the_initial_drop_and_allows_recreation() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut polling = build_polling(listener.local_addr().unwrap().to_string(), true);
    let token1 = polling.stop_token();
    std::mem::forget(Box::pin(polling.as_stream()));
    token1.stop();

    let exchanges =
        vec![Exchange::new(-1, &[61]), Exchange::new(62, &[62]), Exchange::graceful(63, &[])];
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token2 = polling.stop_token();
            let mut stream2 = Box::pin(polling.as_stream());
            assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 62);
            token2.stop();
            assert!(stream2.next().await.is_none());
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn configured_timeout_uses_whole_seconds_on_the_wire() {
    // The limit here is local representation, not a Telegram server limit.
    let cases = [
        ("zero", Duration::ZERO, 0),
        ("subsecond", Duration::from_millis(999), 0),
        ("fractional", Duration::new(1, 999_999_999), 1),
        ("maximum with nanos", Duration::new(u64::from(u32::MAX), 999_999_999), u32::MAX),
    ];
    for (name, timeout, expected) in cases {
        for direct_assignment in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let builder = Polling::builder(
                Bot::new("123:offline").set_api_url(format!("http://{addr}").parse().unwrap()),
            );
            let mut polling = if direct_assignment {
                let mut builder = builder;
                builder.timeout = Some(timeout);
                builder.build()
            } else {
                builder.timeout(timeout).build()
            };
            let request = Exchange { expected_timeout: Some(expected), ..Exchange::new(0, &[71]) };

            tokio::time::timeout(Duration::from_secs(10), async {
                tokio::join!(serve(listener, vec![request, Exchange::graceful(72, &[])]), async {
                    let stop = polling.stop_token();
                    let mut stream = Box::pin(polling.as_stream());
                    assert_eq!(stream.next().await.unwrap().unwrap().id.0, 71);
                    stop.stop();
                    assert!(stream.next().await.is_none());
                });
            })
            .await
            .unwrap_or_else(|_| {
                panic!("timeout case {name}, direct assignment: {direct_assignment}")
            });
        }
    }
}

/// #273 composition measurement (D1): with the *default* polling
/// backoff, the inter-arrival gap between the failed `getUpdates`
/// request and its polling retry is ~1s after a 400 (polling backoff
/// only) and ~11s after a 500 (core 10s `DELAY_ON_SERVER_ERROR` inside
/// the call, then the same 1s polling backoff). Real clock, ~12s
/// total; run explicitly with `--ignored`.
#[tokio::test]
#[ignore = "real-clock polling 5xx composition measurement (#273 D1); run explicitly"]
async fn polling_5xx_stacks_core_delay_and_polling_backoff() {
    let mut deltas = Vec::new();
    for status in [400_u16, 500_u16] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let url = format!("http://{addr}").parse().unwrap();
        // Default backoff strategy (first step 1s): do not override.
        let mut polling = Polling::builder(Bot::new("123:offline").set_api_url(url)).build();
        let arrivals = Arc::new(Mutex::new(Vec::new()));
        let exchanges = vec![
            Exchange {
                offset: 0,
                graceful: false,
                expected_timeout: None,
                action: Action::Status(status),
            },
            Exchange::new(0, &[91]),
            Exchange::graceful(92, &[]),
        ];
        tokio::time::timeout(Duration::from_secs(40), async {
            tokio::join!(serve_inner(listener, exchanges, Some(Arc::clone(&arrivals))), async {
                let stop = polling.stop_token();
                let mut stream = Box::pin(polling.as_stream());
                assert!(stream.next().await.unwrap().is_err(), "status {status} errors");
                assert_eq!(stream.next().await.unwrap().unwrap().id.0, 91);
                stop.stop();
                assert!(stream.next().await.is_none());
            });
        })
        .await
        .unwrap_or_else(|_| panic!("status {status} composition run completes"));
        let arrivals = arrivals.lock().unwrap();
        assert_eq!(arrivals.len(), 3, "status {status}: request, retry, graceful stop");
        let delta = arrivals[1] - arrivals[0];
        eprintln!("status {status}: retry inter-arrival delta={delta:?}");
        deltas.push(delta);
    }
    let [after_400, after_500] = deltas.as_slice() else { panic!("expected two measured deltas") };
    assert!(
        *after_400 >= Duration::from_millis(900) && *after_400 < Duration::from_secs(5),
        "400 retry waits only the first polling backoff (~1s), got {after_400:?}"
    );
    assert!(
        *after_500 >= Duration::from_millis(10_900) && *after_500 < Duration::from_secs(17),
        "500 retry stacks core 10s + polling backoff (~11s), got {after_500:?}"
    );
    assert!(
        *after_500 > *after_400 + Duration::from_secs(9),
        "500 must add the core 10s on top of the identical polling backoff: 400={after_400:?} \
         500={after_500:?}"
    );
}

#[tokio::test]
async fn uninterrupted_polling_advances_offset_after_each_batch() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut polling = build_polling(listener.local_addr().unwrap().to_string(), false);
    let exchanges = vec![
        Exchange::new(0, &[10, 11]),
        Exchange::new(12, &[15]),
        Exchange::new(16, &[16]),
        Exchange::graceful(17, &[]),
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let stop = polling.stop_token();
            let mut stream = Box::pin(polling.as_stream());
            for id in [10, 11, 15, 16] {
                assert_eq!(stream.next().await.unwrap().unwrap().id.0, id);
            }
            stop.stop();
            assert!(stream.next().await.is_none());
        });
    })
    .await
    .expect("successive batches and final acknowledgement complete");
}
