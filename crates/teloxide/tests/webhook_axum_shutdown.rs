//! Exercises the public webhook listener and router adapter.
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

use futures::{FutureExt, StreamExt};

use axum::{
    extract::State,
    http::{StatusCode, Uri},
    routing::post,
    Json, Router,
};
use telorite::{
    update_listeners::{
        webhooks::{self, Options},
        AsUpdateStream, UpdateListener,
    },
    Bot,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::oneshot,
    task::JoinHandle,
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

async fn mock_bot_api() -> (Bot, Arc<Calls>, oneshot::Sender<()>, JoinHandle<std::io::Result<()>>) {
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

    (Bot::new("123:offline").set_api_url(api_url), calls, api_stop, api_task)
}

#[tokio::test]
async fn axum_router_stops_gracefully_without_incoming_requests() {
    let (bot, calls, api_stop, api_task) = mock_bot_api().await;

    // This public adapter returns the same stop future used by webhooks::axum,
    // but lets the test own the already-bound socket and await server exit.
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let webhook_addr = socket.local_addr().unwrap();
    let opts = Options::new(webhook_addr, "https://example.org/tg".parse().unwrap());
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

#[tokio::test]
async fn axum_stops_gracefully_without_incoming_requests() {
    let (bot, calls, api_stop, api_task) = mock_bot_api().await;
    // The high-level listener binds its own socket. Port zero avoids a
    // reserve/release race and no webhook request is needed to trigger shutdown.
    let opts =
        Options::new("127.0.0.1:0".parse().unwrap(), "https://example.org/tg".parse().unwrap());
    let mut listener = timeout(DEADLINE, webhooks::axum(bot, opts))
        .await
        .expect("registering the webhook timed out")
        .expect("mock setWebhook must succeed");
    assert_eq!(calls.set.load(Ordering::Relaxed), 1);
    let stop = listener.stop_token();
    let mut updates = std::pin::pin!(listener.as_stream());
    assert!(updates.next().now_or_never().is_none(), "webhook stream closed before stop");
    assert_eq!(calls.delete.load(Ordering::Relaxed), 0);

    stop.stop();
    // With no incoming request the router keeps the only sender. EOF observes
    // that the spawned server has released it after running the delete future.
    assert!(timeout(DEADLINE, updates.next())
        .await
        .expect("spawned webhook stream did not release its router")
        .is_none());

    api_stop.send(()).unwrap();
    timeout(DEADLINE, api_task).await.unwrap().unwrap().unwrap();
    assert_eq!(calls.set.load(Ordering::Relaxed), 1);
    assert_eq!(calls.delete.load(Ordering::Relaxed), 1);
    assert_eq!(calls.unexpected.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn dropping_axum_listener_runs_delete_webhook() {
    // Hunt H16: dropping the high-level listener without an explicit
    // stop() must still shut the spawned server down (delete_webhook
    // observed) instead of leaking the socket and registration.
    let (bot, calls, api_stop, api_task) = mock_bot_api().await;
    let opts =
        Options::new("127.0.0.1:0".parse().unwrap(), "https://example.org/tg".parse().unwrap());
    let listener = timeout(DEADLINE, webhooks::axum(bot, opts))
        .await
        .expect("registering the webhook timed out")
        .expect("mock setWebhook must succeed");
    assert_eq!(calls.set.load(Ordering::Relaxed), 1);
    assert_eq!(calls.delete.load(Ordering::Relaxed), 0);

    drop(listener);

    let deadline = std::time::Instant::now() + DEADLINE;
    while calls.delete.load(Ordering::Relaxed) == 0 {
        assert!(std::time::Instant::now() < deadline, "deleteWebhook must run after listener drop");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    api_stop.send(()).unwrap();
    timeout(DEADLINE, api_task).await.unwrap().unwrap().unwrap();
    assert_eq!(calls.delete.load(Ordering::Relaxed), 1);
    assert_eq!(calls.unexpected.load(Ordering::Relaxed), 0);
}
