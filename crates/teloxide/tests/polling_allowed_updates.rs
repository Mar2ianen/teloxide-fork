mod support;

use std::{io::Write, time::Duration};

use futures::StreamExt;
use serde_json::{json, Value};
use support::read_http_request;
use telorite::{
    prelude::*,
    types::AllowedUpdate,
    update_listeners::{AsUpdateStream, Polling, UpdateListener},
};
use tokio::net::TcpListener;

struct Exchange {
    allowed: Option<Value>,
    offset: i64,
    accepts: bool,
    updates: Vec<Value>,
}

impl Exchange {
    fn new(allowed: Option<Value>, offset: i64, accepts: bool, update: Option<u32>) -> Self {
        Self {
            allowed,
            offset,
            accepts,
            updates: update
                .into_iter()
                .map(|id| json!({"update_id": id, "future_update": {}}))
                .collect(),
        }
    }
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
            assert_eq!(body.get("allowed_updates"), exchange.allowed.as_ref(), "request {}", index + 1);
            assert_eq!(body["offset"], json!(exchange.offset), "request {}", index + 1);
            let (status, response) = if exchange.accepts {
                ("200 OK", json!({"ok": true, "result": exchange.updates}))
            } else {
                ("400 Bad Request", json!({"ok": false, "error_code": 400, "description": "Bad Request: offline fixture"}))
            };
            let response = response.to_string();
            write!(
                socket,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        })
        .await
        .unwrap();
    }
}

async fn exercise(
    configuration: Option<Vec<AllowedUpdate>>,
    discard_pending: bool,
    exchanges: Vec<Exchange>,
    visible_id: Option<u32>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let mut builder = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .backoff_strategy(|_| Duration::ZERO);
    if let Some(configuration) = configuration {
        builder = builder.allowed_updates(configuration);
    }
    if discard_pending {
        builder = builder.drop_pending_updates();
    }
    let mut polling = builder.build();
    let stop = polling.stop_token();
    let mut stream = Box::pin(polling.as_stream());
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            assert!(stream.next().await.unwrap().is_err(), "the first request must fail");
            if let Some(id) = visible_id {
                assert_eq!(stream.next().await.unwrap().unwrap().id.0, id);
            }
            stop.stop();
            assert!(stream.next().await.is_none());
        });
    })
    .await
    .expect("scripted request sequence completes");
}

#[tokio::test]
async fn nonempty_selection_repeats_until_acknowledged() {
    let pick = Some(json!(["message"]));
    exercise(
        Some(vec![AllowedUpdate::Message]),
        false,
        vec![
            Exchange::new(pick.clone(), 0, false, None),
            Exchange::new(pick, 0, true, None),
            Exchange::new(None, 0, true, Some(42)),
            Exchange::new(None, 43, true, None),
        ],
        Some(42),
    )
    .await;
}

#[tokio::test]
async fn explicit_empty_selection_is_not_an_omitted_field() {
    exercise(
        Some(vec![]),
        false,
        vec![
            Exchange::new(Some(json!([])), 0, false, None),
            Exchange::new(Some(json!([])), 0, true, Some(42)),
            Exchange::new(None, 43, true, None),
        ],
        Some(42),
    )
    .await;
}

#[tokio::test]
async fn omitted_selection_stays_omitted() {
    exercise(
        None,
        false,
        vec![
            Exchange::new(None, 0, false, None),
            Exchange::new(None, 0, true, Some(42)),
            Exchange::new(None, 43, true, None),
        ],
        Some(42),
    )
    .await;
}

#[tokio::test]
async fn discard_pending_acknowledges_the_selection_without_yielding_old_update() {
    let pick = Some(json!(["message"]));
    exercise(
        Some(vec![AllowedUpdate::Message]),
        true,
        vec![
            Exchange::new(pick.clone(), -1, false, None),
            Exchange::new(pick, -1, true, Some(41)),
            Exchange::new(None, 42, true, Some(42)),
            Exchange::new(None, 43, true, None),
        ],
        Some(42),
    )
    .await;
}

#[tokio::test]
async fn stopping_before_acknowledgement_preserves_the_pending_selection() {
    let pick = Some(json!(["message"]));
    exercise(
        Some(vec![AllowedUpdate::Message]),
        false,
        vec![Exchange::new(pick.clone(), 0, false, None), Exchange::new(pick, 0, true, None)],
        None,
    )
    .await;
}

#[tokio::test]
async fn recreated_stream_resends_selection_and_resumes_after_the_last_issued_id() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let mut polling = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .allowed_updates(vec![AllowedUpdate::Message])
        .build();
    let pick = Some(json!(["message"]));
    let mut first = Exchange::new(pick.clone(), 0, true, Some(u32::MAX - 1));
    first.updates.push(json!({"update_id": u32::MAX, "future_update": {}}));
    let exchanges = vec![
        first,
        Exchange::new(pick, i64::from(u32::MAX), true, Some(u32::MAX)),
        Exchange::new(None, 4_294_967_296, true, None),
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let mut first = Box::pin(polling.as_stream());
            assert_eq!(first.next().await.unwrap().unwrap().id.0, u32::MAX - 1);
            drop(first);

            let stop = polling.stop_token();
            let mut next = Box::pin(polling.as_stream());
            assert_eq!(next.next().await.unwrap().unwrap().id.0, u32::MAX);
            stop.stop();
            assert!(next.next().await.is_none());
        });
    })
    .await
    .expect("resumed polling and final acknowledgement complete");
}
