//! Exercises webhook startup, delivery, and bounded teardown with local
//! sockets.

use std::{io::ErrorKind, net::SocketAddr, sync::Arc, time::Duration};

use super::{axum_with_listener, DEFAULT_QUEUE_CAPACITY};
use crate::{
    types::{AllowedUpdate, UpdateKind},
    update_listeners::{
        webhooks::{self, Options},
        AsUpdateStream, UpdateListener,
    },
    Bot, RequestError,
};
use axum::{body::Bytes, extract::State, http::Uri, routing::post, Json, Router};
use futures::StreamExt;
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot, Notify},
    task::JoinHandle,
    time::timeout,
};

const DEADLINE: Duration = Duration::from_secs(5);

type Observed = (String, Option<ErrorKind>, Bytes);

struct Probe {
    address: SocketAddr,
    observed: mpsc::UnboundedSender<Observed>,
    hold_response: Option<Arc<Notify>>,
    succeed: bool,
}

async fn mock_api(
    State(probe): State<Arc<Probe>>,
    uri: Uri,
    body: Bytes,
) -> Json<serde_json::Value> {
    let path = uri.path().to_ascii_lowercase();
    let bind_error = TcpListener::bind(probe.address).await.err().map(|error| error.kind());
    let _ = probe.observed.send((path, bind_error, body));
    if let Some(hold) = &probe.hold_response {
        hold.notified().await;
    }
    if probe.succeed {
        Json(serde_json::json!({"ok": true, "result": true}))
    } else {
        Json(
            serde_json::json!({"ok": false, "error_code": 400, "description": "Bad Request: bad webhook"}),
        )
    }
}

struct Mock {
    bot: Bot,
    requests: mpsc::UnboundedReceiver<Observed>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<std::io::Result<()>>,
}

impl Mock {
    async fn start(address: SocketAddr, hold_response: Option<Arc<Notify>>) -> Self {
        Self::start_with_result(address, hold_response, false).await
    }

    async fn start_with_result(
        address: SocketAddr,
        hold_response: Option<Arc<Notify>>,
        succeed: bool,
    ) -> Self {
        let api = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", api.local_addr().unwrap()).parse().unwrap();
        let (observed, requests) = mpsc::unbounded_channel();
        let state = Arc::new(Probe { address, observed, hold_response, succeed });
        let app = Router::new().route("/{*method}", post(mock_api)).with_state(state);
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            axum::serve(api, app)
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .await
        });
        Self { bot: Bot::new("123:offline").set_api_url(url), requests, stop, task }
    }

    async fn next_request(&mut self) -> Observed {
        timeout(DEADLINE, self.requests.recv()).await.unwrap().unwrap()
    }

    async fn finish(mut self) {
        self.stop.send(()).unwrap();
        timeout(DEADLINE, self.task).await.unwrap().unwrap().unwrap();
        assert!(self.requests.try_recv().is_err(), "unexpected Bot API request");
    }
}

fn options(address: SocketAddr) -> Options {
    Options::new(address, "https://example.org/tg".parse().unwrap())
}

fn assert_set_webhook_bound(observed: Observed) {
    assert_eq!(
        (observed.0, observed.1),
        ("/bot123:offline/setwebhook".to_owned(), Some(ErrorKind::AddrInUse))
    );
}

#[tokio::test]
async fn axum_binds_before_registering_webhook() {
    let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = occupied.local_addr().unwrap();
    let mock = Mock::start(address, None).await;

    let start = tokio::spawn(webhooks::axum(mock.bot.clone(), options(address)));
    let panic = match timeout(DEADLINE, start).await.unwrap() {
        Err(join_error) => join_error.into_panic(),
        Ok(Ok(_)) => panic!("axum succeeded even though the webhook port was occupied"),
        Ok(Err(err)) => panic!("registration ran before the bind: {err}"),
    };
    let message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or_default();
    assert!(message.contains("Couldn't bind to the address"), "unexpected panic: {message}");
    mock.finish().await;
}

#[tokio::test]
async fn axum_router_rejects_invalid_capacity_before_registering() {
    let address = "127.0.0.1:0".parse().unwrap();
    let mock = Mock::start_with_result(address, None, true).await;

    let start = tokio::spawn(webhooks::axum_to_router_with_queue_capacity(
        mock.bot.clone(),
        options(address),
        0,
    ));
    assert!(matches!(timeout(DEADLINE, start).await.unwrap(), Err(err) if err.is_panic()));
    mock.finish().await;
}

#[tokio::test]
async fn webhook_rejects_invalid_route_before_registering() {
    let address = "127.0.0.1:0".parse().unwrap();
    // Exercise both public setup paths with two independent Axum route errors.
    for path in ["missing-leading-slash", "/unclosed/{segment"] {
        let mock = Mock::start_with_result(address, None, true).await;
        let start = tokio::spawn(webhooks::axum_to_router(
            mock.bot.clone(),
            options(address).path(path.into()),
        ));
        assert!(matches!(timeout(DEADLINE, start).await.unwrap(), Err(err) if err.is_panic()));
        mock.finish().await;

        let mock = Mock::start_with_result(address, None, true).await;
        let start =
            tokio::spawn(webhooks::axum(mock.bot.clone(), options(address).path(path.into())));
        assert!(matches!(timeout(DEADLINE, start).await.unwrap(), Err(err) if err.is_panic()));
        mock.finish().await;
    }
}

#[tokio::test]
async fn webhook_registers_and_routes_default_and_custom_paths() {
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    let address = "127.0.0.1:0".parse().unwrap();
    for (options, path, unmatched) in [
        (options(address).secret_token("setup-fixture".into()), "/tg", "/internal/tg"),
        (
            options(address).path("/internal/tg".into()).secret_token("setup-fixture".into()),
            "/internal/tg",
            "/tg",
        ),
    ] {
        let mut mock = Mock::start_with_result(address, None, true).await;
        let (mut listener, stop, router) =
            timeout(DEADLINE, webhooks::axum_to_router(mock.bot.clone(), options))
                .await
                .unwrap()
                .unwrap();
        assert_eq!(mock.next_request().await.0, "/bot123:offline/setwebhook");
        let body = r#"{"update_id":42,"future_update":{"fixture":true}}"#;
        let send = |uri| {
            Request::post(uri)
                .header("x-telegram-bot-api-secret-token", "setup-fixture")
                .body(Body::from(body))
                .unwrap()
        };
        assert_eq!(
            router.clone().oneshot(send(unmatched)).await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(router.oneshot(send(path)).await.unwrap().status(), StatusCode::OK);
        {
            let mut updates = std::pin::pin!(listener.as_stream());
            let update = timeout(DEADLINE, updates.next()).await.unwrap().unwrap().unwrap();
            assert_eq!(update.id.0, 42);
        }

        listener.stop_token().stop();
        timeout(DEADLINE, stop).await.unwrap();
        assert_eq!(mock.next_request().await.0, "/bot123:offline/deletewebhook");
        mock.finish().await;
    }
}

#[tokio::test]
async fn failed_registration_releases_the_bound_port() {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let mut mock = Mock::start(address, None).await;
    let result = timeout(
        DEADLINE,
        axum_with_listener(
            mock.bot.clone(),
            options(address),
            socket,
            DEFAULT_QUEUE_CAPACITY,
            None,
        ),
    )
    .await
    .unwrap();
    assert!(matches!(result, Err(RequestError::Api(_))));
    assert_set_webhook_bound(mock.next_request().await);
    let _rebound = TcpListener::bind(address).await.expect("failed registration left socket bound");
    mock.finish().await;
}

#[tokio::test]
async fn cancelling_registration_releases_the_bound_port() {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let release = Arc::new(Notify::new());
    let mut mock = Mock::start(address, Some(release.clone())).await;
    let start = tokio::spawn(axum_with_listener(
        mock.bot.clone(),
        options(address),
        socket,
        DEFAULT_QUEUE_CAPACITY,
        None,
    ));
    assert_set_webhook_bound(mock.next_request().await);
    start.abort();
    assert!(matches!(timeout(DEADLINE, start).await.unwrap(), Err(err) if err.is_cancelled()));
    let _rebound = TcpListener::bind(address).await.expect("cancellation left socket bound");
    release.notify_one();
    mock.finish().await;
}

#[tokio::test]
async fn public_axum_registers_and_deletes_on_normal_stop() {
    // Port zero keeps the public-constructor test free of a pick-and-release race.
    let address = "127.0.0.1:0".parse().unwrap();
    let mut mock = Mock::start_with_result(address, None, true).await;
    let mut listener = timeout(DEADLINE, webhooks::axum(mock.bot.clone(), options(address)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(mock.next_request().await.0, "/bot123:offline/setwebhook");
    listener.stop_token().stop();

    assert_eq!(mock.next_request().await.0, "/bot123:offline/deletewebhook");
    let stream = listener.as_stream();
    futures::pin_mut!(stream);
    assert!(timeout(DEADLINE, stream.next()).await.unwrap().is_none());
    mock.finish().await;
}

#[tokio::test]
async fn accepted_webhook_reaches_the_listener_stream_before_normal_stop() {
    // The public API does not expose the selected ephemeral port. Use the same
    // startup helper with an already bound socket to check real HTTP delivery.
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let mut mock = Mock::start_with_result(address, None, true).await;
    let options = options(address).secret_token("test-only-secret".into());
    let mut listener = timeout(
        DEADLINE,
        axum_with_listener(mock.bot.clone(), options, socket, DEFAULT_QUEUE_CAPACITY, None),
    )
    .await
    .unwrap()
    .unwrap();
    assert_set_webhook_bound(mock.next_request().await);
    let response = timeout(
        DEADLINE,
        reqwest::Client::new()
            .post(format!("http://{address}/tg"))
            .header("X-Telegram-Bot-Api-Secret-Token", "test-only-secret")
            .body(r#"{"update_id":42,"message":{"message_id":1,"date":1,"chat":{"id":1,"type":"private"},"text":"hello"}}"#)
            .send(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let stop = listener.stop_token();
    let stream = listener.as_stream();
    futures::pin_mut!(stream);
    let update = timeout(DEADLINE, stream.next()).await.unwrap().unwrap().unwrap();
    assert_eq!(update.id.0, 42);
    let UpdateKind::Message(message) = update.kind else { panic!("expected message") };
    assert_eq!(message.text(), Some("hello"));

    stop.stop();
    assert_eq!(mock.next_request().await.0, "/bot123:offline/deletewebhook");
    assert!(timeout(DEADLINE, stream.next()).await.unwrap().is_none());
    mock.finish().await;
}

#[tokio::test]
async fn explicit_webhook_subscription_preserves_absent_empty_and_list() {
    for composed in [false, true] {
        for (subscription, expected) in [
            (None, None),
            (Some(vec![]), Some(serde_json::json!([]))),
            (
                Some(vec![AllowedUpdate::Message, AllowedUpdate::ChatMember]),
                Some(serde_json::json!(["message", "chat_member"])),
            ),
        ] {
            let address = "127.0.0.1:0".parse().unwrap();
            let mut mock = Mock::start_with_result(address, None, true).await;
            let check = |(path, _, body): Observed| {
                assert_eq!(path, "/bot123:offline/setwebhook");
                let body = std::str::from_utf8(&body).unwrap();
                let actual =
                    body.split_once("name=\"allowed_updates\"\r\n\r\n").map(|(_, rest)| {
                        serde_json::from_str::<serde_json::Value>(
                            rest.split_once("\r\n").unwrap().0,
                        )
                        .unwrap()
                    });
                assert_eq!(actual, expected);
            };
            if composed {
                type Shutdown = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;
                let (listener, shutdown, _router): (_, Shutdown, _) = match subscription {
                    Some(updates) => webhooks::axum_to_router_with_allowed_updates(
                        mock.bot.clone(),
                        options(address),
                        updates,
                        DEFAULT_QUEUE_CAPACITY,
                    )
                    .await
                    .map(|(mut l, s, r)| (l.stop_token(), Box::pin(s) as _, r))
                    .unwrap(),
                    None => webhooks::axum_to_router(mock.bot.clone(), options(address))
                        .await
                        .map(|(mut l, s, r)| (l.stop_token(), Box::pin(s) as _, r))
                        .unwrap(),
                };
                check(mock.next_request().await);
                listener.stop();
                timeout(DEADLINE, shutdown).await.unwrap();
            } else {
                match subscription {
                    Some(updates) => {
                        let listener = webhooks::axum_with_allowed_updates(
                            mock.bot.clone(),
                            options(address),
                            updates,
                            DEFAULT_QUEUE_CAPACITY,
                        )
                        .await
                        .unwrap();
                        check(mock.next_request().await);
                        drop(listener);
                    }
                    None => {
                        let listener =
                            webhooks::axum(mock.bot.clone(), options(address)).await.unwrap();
                        check(mock.next_request().await);
                        drop(listener);
                    }
                }
            };
            assert_eq!(mock.next_request().await.0, "/bot123:offline/deletewebhook");
            mock.finish().await;
        }
    }
}

#[tokio::test]
async fn no_setup_still_does_not_register_or_delete() {
    let address = "127.0.0.1:0".parse().unwrap();
    let mock = Mock::start_with_result(address, None, true).await;
    let (mut listener, shutdown, _router) = webhooks::axum_no_setup(options(address));
    listener.stop_token().stop();
    timeout(DEADLINE, shutdown).await.unwrap();
    mock.finish().await;
}
