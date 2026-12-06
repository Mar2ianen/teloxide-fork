//! Regression test: the webhook update queue is bounded and answers 503 with
//! backpressure once it is full.
//!
//! Requires the `webhooks-axum` feature; talks only to a local server.

#![cfg(feature = "webhooks-axum")]

use teloxide::update_listeners::{
    webhooks::{self, Options},
    AsUpdateStream,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_queue_is_bounded_with_backpressure() {
    let (_listener, _stop_flag, router) = webhooks::axum_no_setup(
        Options::new("127.0.0.1:0".parse().unwrap(), "https://example.org/tg".parse().unwrap())
            .update_queue_capacity(2),
    );

    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    let _server = tokio::spawn(async move {
        if let Err(err) = axum::serve(tcp, router).await {
            eprintln!("webhook test server error: {err}");
        }
    });
    let url = format!("http://{address}/tg");

    // The listener is not polled, so nothing drains the queue. Before the
    // fix the queue was unbounded: every request was accepted with 200 and
    // memory grew without a limit.
    let client = reqwest::Client::new();
    let mut statuses = Vec::new();
    for _ in 0..5 {
        let response = client
            .post(&url)
            .body(r#"{"update_id":5,"future_update_kind":true}"#)
            .send()
            .await
            .expect("handler must answer");
        statuses.push(response.status());
    }

    assert_eq!(
        statuses,
        vec![
            reqwest::StatusCode::OK,
            reqwest::StatusCode::OK,
            reqwest::StatusCode::SERVICE_UNAVAILABLE,
            reqwest::StatusCode::SERVICE_UNAVAILABLE,
            reqwest::StatusCode::SERVICE_UNAVAILABLE,
        ],
        "expected the first two updates to fill the queue and the rest to get backpressure 503s"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_queue_drains_into_the_listener() {
    let (mut listener, _stop_flag, router) = webhooks::axum_no_setup(
        Options::new("127.0.0.1:0".parse().unwrap(), "https://example.org/tg".parse().unwrap())
            .update_queue_capacity(2),
    );

    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    let _server = tokio::spawn(async move {
        if let Err(err) = axum::serve(tcp, router).await {
            eprintln!("webhook test server error: {err}");
        }
    });

    let client = reqwest::Client::new();
    let response = client
        .post(format!("http://{address}/tg"))
        .body(r#"{"update_id":42,"future_update_kind":true}"#)
        .send()
        .await
        .expect("handler must answer");
    assert_eq!(response.status(), reqwest::StatusCode::OK);

    // The queued update must reach a polling listener.
    use futures::StreamExt;
    let mut stream = Box::pin(listener.as_stream());
    let update = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
        .await
        .expect("listener must receive the delivered update")
        .expect("stream must not end")
        .expect("update must be valid");
    assert_eq!(update.id.0, 42);
}
