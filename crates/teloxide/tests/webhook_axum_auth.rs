//! Regression tests for the webhook authentication policy.
//!
//! Requires the `webhooks-axum` feature; talks only to a local server.

#![cfg(feature = "webhooks-axum")]

use teloxide::update_listeners::webhooks::{self, Options};

const UPDATE_BODY: &str = r#"{"update_id":5,"future_update_kind":true}"#;

async fn spawn_router(router: axum::Router) -> std::net::SocketAddr {
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    tokio::spawn(async move {
        if let Err(err) = axum::serve(tcp, router).await {
            eprintln!("webhook test server error: {err}");
        }
    });
    address
}

async fn post_with_secret(address: std::net::SocketAddr, secret: Option<&str>) -> u16 {
    let mut request = reqwest::Client::new().post(format!("http://{address}/tg"));
    if let Some(secret) = secret {
        request = request.header("x-telegram-bot-api-secret-token", secret);
    }
    request.body(UPDATE_BODY).send().await.expect("handler must answer").status().as_u16()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_auth_policy() {
    let (_listener, _stop_flag, router) = webhooks::axum_no_setup(
        Options::new("127.0.0.1:0".parse().unwrap(), "https://example.org/tg".parse().unwrap())
            .secret_token("valid-token".to_owned()),
    );
    let address = spawn_router(router).await;

    assert_eq!(post_with_secret(address, Some("valid-token")).await, 200);
    assert_eq!(post_with_secret(address, Some("wrong-token")).await, 401);
    assert_eq!(post_with_secret(address, None).await, 401);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_without_secret_accepts_everyone() {
    let (_listener, _stop_flag, router) = webhooks::axum_no_setup(Options::new(
        "127.0.0.1:0".parse().unwrap(),
        "https://example.org/tg".parse().unwrap(),
    ));
    let address = spawn_router(router).await;

    // The documented policy: with no secret configured every request is
    // accepted (a warning is logged at router construction time).
    assert_eq!(post_with_secret(address, None).await, 200);
    assert_eq!(post_with_secret(address, Some("whatever")).await, 200);
}
