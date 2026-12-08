//! Exercises the public axum router adapter with a pre-bound listener.
//! No webhook request is delivered, and the Bot API is a local HTTP mock.
#![cfg(feature = "webhooks-axum")]

use std::{
    io::ErrorKind,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use axum::{
    extract::State,
    http::{StatusCode, Uri},
    routing::post,
    Json, Router,
};
use teloxide::{
    update_listeners::{
        webhooks::{self, Options},
        UpdateListener,
    },
    Bot,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::oneshot,
    time::timeout,
};

const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Calls {
    set: AtomicUsize,
    delete: AtomicUsize,
    unexpected: AtomicUsize,
}

async fn bot_api(
    State(calls): State<Arc<Calls>>,
    uri: Uri,
) -> (StatusCode, Json<serde_json::Value>) {
    let path = uri.path().to_ascii_lowercase();
    let status = match path.as_str() {
        "/bot123:offline/setwebhook" => {
            calls.set.fetch_add(1, Ordering::Relaxed);
            StatusCode::OK
        }
        "/bot123:offline/deletewebhook" => {
            calls.delete.fetch_add(1, Ordering::Relaxed);
            StatusCode::OK
        }
        _ => {
            calls.unexpected.fetch_add(1, Ordering::Relaxed);
            StatusCode::NOT_FOUND
        }
    };
    (status, Json(serde_json::json!({"ok": status.is_success(), "result": true})))
}

#[tokio::test]
async fn axum_stops_gracefully_without_incoming_requests() {
    let api = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_url = format!("http://{}", api.local_addr().unwrap()).parse().unwrap();
    let calls = Arc::new(Calls::default());
    let api_router =
        Router::new().route("/{*method}", post(bot_api)).with_state(Arc::clone(&calls));
    let (api_stop, api_stopped) = oneshot::channel::<()>();
    let api_task = tokio::spawn(async move {
        axum::serve(api, api_router)
            .with_graceful_shutdown(async {
                let _ = api_stopped.await;
            })
            .await
    });

    // This public adapter returns the same stop future used by webhooks::axum,
    // but lets the test own the already-bound socket and await server exit.
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let webhook_addr = socket.local_addr().unwrap();
    let opts = Options::new(webhook_addr, "https://example.org/tg".parse().unwrap());
    let bot = Bot::new("123:offline").set_api_url(api_url);
    let (mut updates, stop_flag, app) = timeout(DEADLINE, webhooks::axum_to_router(bot, opts))
        .await
        .expect("registering the webhook timed out")
        .expect("mock setWebhook must succeed");
    assert_eq!(calls.set.load(Ordering::Relaxed), 1);
    assert_eq!(calls.delete.load(Ordering::Relaxed), 0);

    let server =
        tokio::spawn(
            async move { axum::serve(socket, app).with_graceful_shutdown(stop_flag).await },
        );
    // Confirm the socket accepts TCP, without making an HTTP request.
    let probe = timeout(DEADLINE, TcpStream::connect(webhook_addr)).await.unwrap().unwrap();
    drop(probe);

    updates.stop_token().stop();
    timeout(DEADLINE, server)
        .await
        .expect("webhook server did not stop")
        .expect("webhook server task panicked")
        .expect("webhook server returned an I/O error");
    let refusal = timeout(DEADLINE, TcpStream::connect(webhook_addr))
        .await
        .expect("checking the closed socket timed out")
        .expect_err("webhook socket still accepts connections");
    assert_eq!(refusal.kind(), ErrorKind::ConnectionRefused);

    api_stop.send(()).unwrap();
    timeout(DEADLINE, api_task).await.unwrap().unwrap().unwrap();
    assert_eq!(calls.set.load(Ordering::Relaxed), 1);
    assert_eq!(calls.delete.load(Ordering::Relaxed), 1);
    assert_eq!(calls.unexpected.load(Ordering::Relaxed), 0);
}
