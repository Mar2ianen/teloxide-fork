//! Regression test for audit candidate B6R-01 (maintainer-triaged P0,
//! docs/audit/candidates.md): the polling stream must not issue the next
//! `getUpdates` request with an offset frozen before the buffered batch
//! has been delivered to the consumer. Every drained batch must be
//! delivered exactly once, and the request offset must be
//! `last_delivered_update_id + 1` (Telegram getUpdates contract:
//! "recalculate offset after each server response").

mod support;

use std::{io::Write, time::Duration};

use futures::StreamExt;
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
            let updates: Vec<Value> =
                exchange.ids.iter().map(|id| json!({"update_id": id, "future_update": {}})).collect();
            let response = json!({"ok": true, "result": updates}).to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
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
