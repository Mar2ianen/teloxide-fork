//! Regression test: the axum webhook handler must not panic when the update
//! receiver is closed.
//!
//! Requires the `webhooks-axum` feature; talks only to a local server.

#![cfg(feature = "webhooks-axum")]

use teloxide::update_listeners::webhooks::{self, Options};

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
async fn webhook_answers_ok_while_receiver_is_open() {
    let (_listener, _stop_flag, router) = webhooks::axum_no_setup(Options::new(
        "127.0.0.1:0".parse().unwrap(),
        "https://example.org/tg".parse().unwrap(),
    ));

    let (address, _server) = spawn_router(router).await;
    let url = format!("http://{address}/tg");

    // Control path: with the receiver open, the same request is accepted.
    // The update is consumed by the listener's stream (not polled here), so
    // only the HTTP answer matters.
    let response = reqwest::Client::new()
        .post(&url)
        .body(r#"{"update_id":5,"future_update_kind":true}"#)
        .send()
        .await
        .expect("handler must answer");

    assert_eq!(response.status(), reqwest::StatusCode::OK);
}
