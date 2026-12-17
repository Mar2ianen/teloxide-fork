//! Regression test: the axum webhook handler must not panic when the update
//! receiver is closed.
//!
//! Requires the `webhooks-axum` feature; talks only to a local server.

#![cfg(feature = "webhooks-axum")]

use futures::{FutureExt, StreamExt};
use telorite::{
    types::UpdateKind,
    update_listeners::{
        webhooks::{self, Options},
        AsUpdateStream, UpdateListener,
    },
};

async fn spawn_router(router: axum::Router) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        if let Err(err) = axum::serve(tcp, router).await {
            eprintln!("webhook test server error: {err}");
        }
    });
    (address, handle)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_returns_503_when_receiver_is_closed() {
    let (listener, _stop_flag, router) = webhooks::axum_no_setup(Options::new(
        "127.0.0.1:0".parse().unwrap(),
        "https://example.org/tg".parse().unwrap(),
    ));

    // Dropping the listener closes the update receiver behind the router,
    // while the router (and the stop flag) remain usable.
    drop(listener);

    let (address, _server) = spawn_router(router).await;
    let url = format!("http://{address}/tg");

    // A valid update (an unknown update kind is still a valid `Update`), so
    // the request reaches the send-into-closed-receiver point.
    let response = reqwest::Client::new()
        .post(&url)
        .body(r#"{"update_id":5,"future_update_kind":true}"#)
        .send()
        .await
        .expect("handler must answer instead of panicking");

    // Before the fix the handler did `tx.send(..).expect(..)` on the closed
    // receiver: the handler task panicked, the connection was torn down
    // without a response, and the update was lost with no signal to the
    // sender. A 503 lets Telegram retry the delivery.
    assert_eq!(
        response.status(),
        reqwest::StatusCode::SERVICE_UNAVAILABLE,
        "expected 503 SERVICE UNAVAILABLE for a closed receiver"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_delivers_unknown_kind_until_listener_stops() {
    let (mut listener, _stop_flag, router) = webhooks::axum_no_setup(Options::new(
        "127.0.0.1:0".parse().unwrap(),
        "https://example.org/tg".parse().unwrap(),
    ));

    let stop = listener.stop_token();
    let mut updates = std::pin::pin!(listener.as_stream());
    let (address, _server) = spawn_router(router).await;
    let url = format!("http://{address}/tg");
    let client = reqwest::Client::new();
    let input = r#"{"update_id":5,"future_update_kind":{"value":true}}"#;

    let response = client.post(&url).body(input).send().await.unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let update = tokio::time::timeout(std::time::Duration::from_secs(1), updates.next())
        .await
        .expect("accepted update must be enqueued")
        .unwrap()
        .unwrap();
    assert_eq!(update.id.0, 5);
    let UpdateKind::Error(raw) = update.kind else {
        panic!("unknown update kind must reach the listener as Error");
    };
    assert_eq!(raw, serde_json::json!({ "future_update_kind": { "value": true } }));

    stop.stop();
    let response = client.post(&url).body(input).send().await.unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    assert!(!matches!(updates.next().now_or_never(), Some(Some(_))));
}

/// Hunt (webhook candidate 1): with `axum_no_setup` served plainly (no
/// graceful-shutdown wiring), `stop()` alone must terminate the update
/// stream after draining buffered updates — Dispatcher shutdown awaits
/// stream `None` and would hang forever if termination required a
/// further POST to close the sender.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_terminates_on_stop_without_further_requests() {
    let (mut listener, _stop_flag, router) = webhooks::axum_no_setup(Options::new(
        "127.0.0.1:0".parse().unwrap(),
        "https://example.org/tg".parse().unwrap(),
    ));

    let stop = listener.stop_token();
    let mut updates = std::pin::pin!(listener.as_stream());
    let (address, server) = spawn_router(router).await;
    let url = format!("http://{address}/tg");
    let client = reqwest::Client::new();

    let response = client
        .post(&url)
        .body(r#"{"update_id":5,"future_update_kind":{"value":true}}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let update = tokio::time::timeout(std::time::Duration::from_secs(1), updates.next())
        .await
        .expect("accepted update must be enqueued")
        .unwrap()
        .unwrap();
    assert_eq!(update.id.0, 5);

    // Buffer one more update without polling it yet.
    let response = client
        .post(&url)
        .body(r#"{"update_id":6,"future_update_kind":{"value":true}}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);

    stop.stop();
    let buffered = tokio::time::timeout(std::time::Duration::from_secs(1), updates.next())
        .await
        .expect("buffered update must drain after stop")
        .unwrap()
        .unwrap();
    assert_eq!(buffered.id.0, 6, "stop must drain already-buffered updates first");
    let end = tokio::time::timeout(std::time::Duration::from_secs(1), updates.next())
        .await
        .expect("stream must terminate on stop without any further POST");
    assert!(end.is_none(), "stream must end after draining on stop");

    let response = client
        .post(&url)
        .body(r#"{"update_id":7,"future_update_kind":true}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    server.abort();
}

#[tokio::test]
async fn idle_webhook_stream_wakes_when_stopped() {
    let (mut listener, _stop_flag, _router) = webhooks::axum_no_setup(Options::new(
        "127.0.0.1:0".parse().unwrap(),
        "https://example.org/tg".parse().unwrap(),
    ));

    let stop = listener.stop_token();
    let mut updates = std::pin::pin!(listener.as_stream());
    let mut next = std::pin::pin!(updates.next());
    assert!(futures::poll!(&mut next).is_pending());
    let stop_after_waiter_parks = async move { stop.stop() };
    let (end, ()) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        tokio::join!(next, stop_after_waiter_parks)
    })
    .await
    .expect("stopping an empty listener must wake its pending reader");
    assert!(end.is_none());
}
