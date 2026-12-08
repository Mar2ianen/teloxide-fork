//! Exercises startup failures with a local Bot API mock and bounded teardown.

use std::{io::ErrorKind, net::SocketAddr, sync::Arc, time::Duration};

use super::axum_with_listener;
use crate::{
    update_listeners::webhooks::{self, Options},
    Bot, RequestError,
};
use axum::{extract::State, http::Uri, routing::post, Json, Router};
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot, Notify},
    task::JoinHandle,
    time::timeout,
};

const DEADLINE: Duration = Duration::from_secs(5);

struct Probe {
    address: SocketAddr,
    observed: mpsc::UnboundedSender<(String, Option<ErrorKind>)>,
    hold_response: Option<Arc<Notify>>,
}

async fn mock_api(State(probe): State<Arc<Probe>>, uri: Uri) -> Json<serde_json::Value> {
    let path = uri.path().to_ascii_lowercase();
    let bind_error = TcpListener::bind(probe.address).await.err().map(|error| error.kind());
    let _ = probe.observed.send((path, bind_error));
    if let Some(hold) = &probe.hold_response {
        hold.notified().await;
    }
    Json(
        serde_json::json!({"ok": false, "error_code": 400, "description": "Bad Request: bad webhook"}),
    )
}

struct Mock {
    bot: Bot,
    requests: mpsc::UnboundedReceiver<(String, Option<ErrorKind>)>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<std::io::Result<()>>,
}

impl Mock {
    async fn start(address: SocketAddr, hold_response: Option<Arc<Notify>>) -> Self {
        let api = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", api.local_addr().unwrap()).parse().unwrap();
        let (observed, requests) = mpsc::unbounded_channel();
        let state = Arc::new(Probe { address, observed, hold_response });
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

    async fn next_request(&mut self) -> (String, Option<ErrorKind>) {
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

fn assert_set_webhook_bound(observed: (String, Option<ErrorKind>)) {
    assert_eq!(observed, ("/bot123:offline/setwebhook".to_owned(), Some(ErrorKind::AddrInUse)));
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
async fn failed_registration_releases_the_bound_port() {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let mut mock = Mock::start(address, None).await;
    let result = timeout(DEADLINE, axum_with_listener(mock.bot.clone(), options(address), socket))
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
    let start = tokio::spawn(axum_with_listener(mock.bot.clone(), options(address), socket));
    assert_set_webhook_bound(mock.next_request().await);
    start.abort();
    assert!(matches!(timeout(DEADLINE, start).await.unwrap(), Err(err) if err.is_cancelled()));
    let _rebound = TcpListener::bind(address).await.expect("cancellation left socket bound");
    release.notify_one();
    mock.finish().await;
}
