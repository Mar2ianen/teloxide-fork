#![cfg(all(feature = "webhooks-axum", feature = "update-queue-limit"))]

use std::{sync::Arc, time::Duration};

use axum::{http::StatusCode, routing::post, Json};
use futures::FutureExt;
use serde_json::json;
use telorite::{
    dispatching::Dispatcher,
    dptree,
    error_handlers::IgnoringErrorHandlerSafe,
    types::Update,
    update_listeners::webhooks::{self, Options},
    Bot,
};
use tokio::sync::{mpsc, Notify};

async fn post_update(client: &reqwest::Client, url: &str, id: u32) -> StatusCode {
    let body = json!({
        "update_id": id,
        "message": {"message_id":id, "date":1700000000, "chat":{"id":7,"type":"private"}, "text":"test"}
    });
    client.post(url).body(body.to_string()).send().await.unwrap().status()
}

#[tokio::test]
async fn graceful_shutdown_drains_acknowledged_webhooks_while_backpressured() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = socket.local_addr().unwrap();
        let root = format!("http://{addr}");
        let url = format!("{root}/tg");
        let (listener, _stop, router) = webhooks::axum_no_setup_with_queue_capacity(
            Options::new(addr, "https://example.org/tg".parse().unwrap()),
            1,
        );
        let router = router.route(
            "/bot123:offline/GetMe",
            post(|| async {
                Json(json!({"ok":true,"result":{
                    "id":1,"is_bot":true,"first_name":"Demo","username":"fixture_bot",
                    "can_join_groups":true,"can_read_all_group_messages":false,
                    "supports_inline_queries":false,"needs_inline_query_location":false,
                    "can_connect_to_business":false,"supports_guest_queries":false,
                    "supports_join_request_queries":false,"has_topics_enabled":false,
                    "allows_users_to_create_topics":false,"has_topic_sidebar":false,
                    "can_manage_bots":false,"has_main_web_app":false
                }}))
            }),
        );
        let server = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let bot =
            Bot::with_client("123:offline", client.clone()).set_api_url(root.parse().unwrap());
        let release = Arc::new(Notify::new());
        let gate = release.clone();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let handler = dptree::endpoint(move |update: Update| {
            let tx = tx.clone();
            let gate = gate.clone();
            async move {
                tx.send(update.id.0).unwrap();
                if update.id.0 == 1 {
                    gate.notified().await;
                }
                Ok::<(), ()>(())
            }
        });
        let mut dispatcher = Dispatcher::builder(bot, handler).update_queue_limit(1).build();
        let token = dispatcher.shutdown_token();
        let run = dispatcher.try_dispatch_with_listener(listener, IgnoringErrorHandlerSafe::new());
        let control = async {
            assert_eq!(post_update(&client, &url, 1).await, StatusCode::OK);
            assert_eq!(rx.recv().await, Some(1));
            assert_eq!(post_update(&client, &url, 2).await, StatusCode::OK);
            // Once 3 enters the one-slot listener, 2 must be waiting for
            // admission behind 1. Only retry a non-acknowledged POST.
            loop {
                match post_update(&client, &url, 3).await {
                    StatusCode::OK => break,
                    StatusCode::SERVICE_UNAVAILABLE => tokio::task::yield_now().await,
                    other => panic!("unexpected status {other}"),
                }
            }
            assert_eq!(post_update(&client, &url, 4).await, StatusCode::SERVICE_UNAVAILABLE);
            let first = token.shutdown().unwrap();
            let late = token.shutdown().unwrap();
            tokio::pin!(first);
            assert!(first.as_mut().now_or_never().is_none());
            assert!(rx.try_recv().is_err());
            release.notify_one();
            first.await;
            late.await;
            assert_eq!(rx.try_recv().unwrap(), 2);
            assert_eq!(rx.try_recv().unwrap(), 3);
            assert!(rx.try_recv().is_err());
            assert_eq!(post_update(&client, &url, 4).await, StatusCode::SERVICE_UNAVAILABLE);
        };
        let (result, ()) = tokio::join!(run, control);
        result.unwrap();
        assert!(token.shutdown().is_err());
        server.abort();
        let _ = server.await;
    })
    .await
    .expect("dispatcher and both shutdown waiters must drain");
}
