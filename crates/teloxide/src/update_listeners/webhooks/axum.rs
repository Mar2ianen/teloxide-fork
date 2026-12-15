use std::{convert::Infallible, future::Future};

use axum::{
    extract::{FromRequestParts, State},
    http::{request::Parts, status::StatusCode},
};
use tokio::sync::mpsc;

use crate::{
    requests::Requester,
    stop::StopFlag,
    types::{AllowedUpdate, QuarantinedUpdate, Update, UpdateKind},
    update_listeners::{webhooks::Options, UpdateListener},
};

/// Default maximum number of accepted updates waiting in the Axum webhook
/// queue.
pub const DEFAULT_QUEUE_CAPACITY: usize = 256;

/// Maximum accepted webhook request body size, in bytes (2 MiB).
///
/// This is the same value axum applies by default to its body extractors;
/// it is set explicitly here so the bound is visible in code and cannot
/// silently change with an axum default. Bodies larger than this are
/// rejected before decoding.
pub const WEBHOOK_BODY_LIMIT: usize = 2 * 1024 * 1024;

/// Constant-time equality for webhook secrets.
///
/// Folds XOR differences over the longer input (including a length
/// difference and a presence difference) instead of short-circuiting on
/// the first mismatching byte, so the comparison does not leak the
/// position of the first difference through timing. `None` matches only
/// `None`.
fn secret_matches(header: Option<&[u8]>, configured: Option<&[u8]>) -> bool {
    let header_bytes = header.unwrap_or(&[]);
    let configured_bytes = configured.unwrap_or(&[]);
    let mut diff = (header.is_some() ^ configured.is_some()) as usize
        | (header_bytes.len() ^ configured_bytes.len());
    let max_len = header_bytes.len().max(configured_bytes.len());
    for i in 0..max_len {
        let a = header_bytes.get(i).copied().unwrap_or(0);
        let b = configured_bytes.get(i).copied().unwrap_or(0);
        diff |= (a ^ b) as usize;
    }
    diff == 0
}

fn validate_queue_capacity(capacity: usize) {
    assert!(
        (1..=tokio::sync::Semaphore::MAX_PERMITS).contains(&capacity),
        "webhook queue capacity must be in 1..=tokio::sync::Semaphore::MAX_PERMITS"
    );
}

/// Webhook implementation based on the [mod@axum] framework.
///
/// This function does all the work necessary for webhook to work, it:
/// - Binds the local server, so that binding failures happen *before* the
///   webhook is registered
/// - Calls [`set_webhook`], so telegram starts sending updates our way
/// - Spawns [mod@axum] server listening for updates
/// - When the update listener is [`stop`]ped, calls [`delete_webhook`]
///
/// [`set_webhook`]: crate::payloads::SetWebhook
/// [`delete_webhook`]: crate::payloads::DeleteWebhook
/// [`stop`]: crate::stop::StopToken::stop
///
/// ## Panics
///
/// If binding to the [address] fails. This is checked before the webhook is
/// registered, so a failed bind leaves the registration untouched. Also
/// panics if `options` carry an invalid `secret_token` or a `path`
/// without a leading `/` (assigned directly to the public fields).
///
/// [address]: Options::address
///
/// ## Note on `allowed_updates`
///
/// The dispatcher's `allowed_updates` hint is not applied by this
/// listener (a warning is logged when a hint is discarded): the
/// `set_webhook` call made here omits `allowed_updates`, so Telegram
/// keeps its previous setting for this bot.
///
/// ## Fails
///
/// If `set_webhook()` fails. The local listener is dropped on error.
///
/// ## Cancellation
///
/// Dropping this future while registration is pending releases the bound
/// socket. It does not roll back a registration already processed by Telegram.
///
/// ## See also
///
/// [`axum_to_router`] and [`axum_no_setup`] for lower-level versions of this
/// function. This entry point uses [`DEFAULT_QUEUE_CAPACITY`]; see
/// [`axum_with_queue_capacity`] to override it.
pub async fn axum<R>(
    bot: R,
    options: Options,
) -> Result<impl UpdateListener<Err = Infallible>, R::Err>
where
    R: Requester + Send + 'static,
    <R as Requester>::DeleteWebhook: Send,
{
    axum_with_queue_capacity(bot, options, DEFAULT_QUEUE_CAPACITY).await
}

/// Like [`axum()`], but sets the maximum number of updates waiting in the
/// queue.
///
/// ## Panics
///
/// Panics before binding or registering if `capacity` is outside
/// `1..=tokio::sync::Semaphore::MAX_PERMITS`. Binding failures also panic.
pub async fn axum_with_queue_capacity<R>(
    bot: R,
    options: Options,
    capacity: usize,
) -> Result<impl UpdateListener<Err = Infallible>, R::Err>
where
    R: Requester + Send + 'static,
    <R as Requester>::DeleteWebhook: Send,
{
    validate_queue_capacity(capacity);
    crate::update_listeners::webhooks::validate_webhook_options(&options);
    let Options { address, .. } = options;

    // Bind *before* registering the webhook: otherwise, on a bind failure,
    // Telegram would already be delivering updates to an address nothing
    // listens on. The panic happens here, at the call site, instead of
    // inside a detached spawned task after the registration.
    let tcp_listener =
        tokio::net::TcpListener::bind(address).await.expect("Couldn't bind to the address");

    axum_with_listener(bot, options, tcp_listener, capacity).await
}

async fn axum_with_listener<R>(
    bot: R,
    options: Options,
    tcp_listener: tokio::net::TcpListener,
    capacity: usize,
) -> Result<impl UpdateListener<Err = Infallible>, R::Err>
where
    R: Requester + Send + 'static,
    <R as Requester>::DeleteWebhook: Send,
{
    let (mut update_listener, stop_flag, app) =
        axum_to_router_with_queue_capacity(bot, options, capacity).await?;
    let stop_token = update_listener.stop_token();

    tokio::spawn(async move {
        axum::serve(tcp_listener, app)
            .with_graceful_shutdown(stop_flag)
            .await
            .inspect_err(|_| stop_token.stop())
            .expect("Axum server error");
    });

    Ok(update_listener)
}

/// Webhook implementation based on the [mod@axum] framework that can reuse
/// existing [mod@axum] server.
///
/// This function does most of the work necessary for webhook to work, it:
/// - Calls [`set_webhook`], so telegram starts sending updates our way
/// - When the update listener is [`stop`]ped, calls [`delete_webhook`]
///
/// The only missing part is running [mod@axum] server with a returned
/// [`axum::Router`].
///
/// This function is intended to be used in cases when you already have an
/// [mod@axum] server running and can reuse it for webhooks.
///
/// **Note**: in order for webhooks to work, you need to use returned
/// [`axum::Router`] in an [mod@axum] server that is bound to
/// [`options.address`].
///
/// ## Composing with an application router
///
/// The returned router has already been supplied with its internal webhook
/// state. Axum's `Router<S>` represents a router still missing state of type
/// `S`. To merge it into an application router with its own state, use
/// `webhook_router.with_state::<AppState>(())` before merging. See
/// [`axum_no_setup`] for an example.
///
/// It may also be desired to use [`with_graceful_shutdown`] with the returned
/// future in order to shutdown the server with the [`stop`] of the listener.
///
/// [`set_webhook`]: crate::payloads::SetWebhook
/// [`delete_webhook`]: crate::payloads::DeleteWebhook
/// [`stop`]: crate::stop::StopToken::stop
/// [`options.address`]: Options::address
/// [`with_graceful_shutdown`]: axum::serve::Serve::with_graceful_shutdown
///
/// ## Returns
///
/// A update listener, stop-future, axum router triplet on success.
///
/// The "stop-future" is resolved after [`stop`] is called on the stop token of
/// the returned update listener.
///
/// ## Fails
///
/// If `set_webhook()` fails.
///
/// ## See also
///
/// [`fn@axum`] for higher-level and [`axum_no_setup`] for lower-level
/// versions of this function. See [`axum_to_router_with_queue_capacity`] to
/// override [`DEFAULT_QUEUE_CAPACITY`].
pub async fn axum_to_router<R>(
    bot: R,
    options: Options,
) -> Result<
    (impl UpdateListener<Err = Infallible>, impl Future<Output = ()> + Send, axum::Router),
    R::Err,
>
where
    R: Requester + Send,
    <R as Requester>::DeleteWebhook: Send,
{
    axum_to_router_with_queue_capacity(bot, options, DEFAULT_QUEUE_CAPACITY).await
}

/// Like [`axum_to_router`], but sets the maximum number of updates waiting in
/// the queue.
///
/// ## Panics
///
/// Panics before webhook registration if `capacity` is outside
/// `1..=tokio::sync::Semaphore::MAX_PERMITS`.
pub async fn axum_to_router_with_queue_capacity<R>(
    bot: R,
    mut options: Options,
    capacity: usize,
) -> Result<
    (impl UpdateListener<Err = Infallible>, impl Future<Output = ()> + Send, axum::Router),
    R::Err,
>
where
    R: Requester + Send,
    <R as Requester>::DeleteWebhook: Send,
{
    use crate::{requests::Request, update_listeners::webhooks::setup_webhook};
    use futures::FutureExt;

    validate_queue_capacity(capacity);
    crate::update_listeners::webhooks::validate_webhook_options(&options);
    setup_webhook(&bot, &mut options).await?;

    let (listener, stop_flag, router) = axum_no_setup_with_queue_capacity(options, capacity);

    let stop_flag = stop_flag.then(move |()| async move {
        // This assignment is needed to not require `R: Sync` since without it `&bot`
        // temporary lives across `.await` points.
        let req = bot.delete_webhook().send();
        let res = req.await;
        if let Err(err) = res {
            log::error!("Couldn't delete webhook: {err}");
        }
    });

    Ok((listener, stop_flag, router))
}

/// Webhook implementation based on the [mod@axum] framework that doesn't
/// perform any setup work.
///
/// ## Composing with an application router
///
/// The webhook router has no remaining state requirements. Supply its unit
/// state while selecting the application's missing state type, then merge
/// the routers. This keeps the private webhook state independent of the
/// application's state.
///
/// ```
/// use axum::{extract::State, routing::get, Router};
/// use teloxide::update_listeners::webhooks::{axum_no_setup, Options};
///
/// #[derive(Clone)]
/// struct AppState {
///     name: String,
/// }
///
/// async fn health(State(state): State<AppState>) -> String {
///     state.name
/// }
///
/// let options = Options {
///     address: "127.0.0.1:8080".parse().unwrap(),
///     url: "https://example.com/telegram".parse().unwrap(),
///     path: "/telegram".into(),
///     certificate: None,
///     max_connections: None,
///     drop_pending_updates: false,
///     secret_token: None,
/// };
/// let (_listener, _stop, webhook_router) = axum_no_setup(options);
/// let app: Router<AppState> = Router::new()
///     .route("/health", get(health))
///     .merge(webhook_router.with_state::<AppState>(()));
/// let _ready: Router = app.with_state(AppState { name: "ready".into() });
/// ```
///
/// ## Delivery acknowledgement
///
/// A successful response means an update was accepted into the bounded
/// in-memory listener queue, not that it was processed or durably stored.
/// When the queue is full the handler returns `503` so Telegram can retry.
/// This entry point uses [`DEFAULT_QUEUE_CAPACITY`]; to override it, see
/// [`axum_no_setup_with_queue_capacity`]. A JSON update
/// that fails typed decoding but has exactly one valid update identifier enters
/// the queue as [`UpdateKind::Malformed`]. If it cannot be quarantined, the
/// handler returns `422`; this is a non-acknowledgement and Telegram may retry
/// it. Axum body extraction errors (such as invalid UTF-8) are handled before
/// decoding. A closed queue returns `503`.
///
/// ## Note about the stop-future
///
/// This function returns a future that is resolved when `.stop()` is called on
/// a stop token of the update listener. Note that even if the future is not
/// used, after `.stop()` is called, update listener will not produce new
/// updates.
///
/// ## See also
///
/// [`fn@axum`] and [`axum_to_router`] for higher-level versions of this
/// function.
pub fn axum_no_setup(
    options: Options,
) -> (impl UpdateListener<Err = Infallible>, impl Future<Output = ()>, axum::Router) {
    axum_no_setup_with_queue_capacity(options, DEFAULT_QUEUE_CAPACITY)
}

/// Like [`axum_no_setup`], but sets the maximum number of updates waiting in
/// the queue.
///
/// ## Panics
///
/// Panics if `capacity` is outside `1..=tokio::sync::Semaphore::MAX_PERMITS`.
pub fn axum_no_setup_with_queue_capacity(
    options: Options,
    capacity: usize,
) -> (impl UpdateListener<Err = Infallible>, impl Future<Output = ()>, axum::Router) {
    use crate::{
        stop::{mk_stop_token, StopToken},
        update_listeners::{webhooks::tuple_first_mut, StatefulListener},
    };
    use axum::{response::IntoResponse, routing::post};
    use tokio_stream::wrappers::ReceiverStream;
    use tower_http::trace::TraceLayer;

    validate_queue_capacity(capacity);
    crate::update_listeners::webhooks::validate_webhook_options(&options);
    let (tx, rx): (UpdateSender, _) = mpsc::channel(capacity);

    async fn telegram_request(
        State(WebhookState { secret, flag, mut tx }): State<WebhookState>,
        secret_header: XTelegramBotApiSecretToken,
        input: String,
    ) -> impl IntoResponse {
        if !secret_matches(secret_header.0.as_deref(), secret.as_deref().map(str::as_bytes)) {
            return StatusCode::UNAUTHORIZED;
        }

        let tx = match tx.get() {
            None => return StatusCode::SERVICE_UNAVAILABLE,
            // Do not process updates after `.stop()` is called even if the server is still
            // running (useful for when you need to stop the bot but can't stop the server).
            _ if flag.is_stopped() => {
                tx.close();
                return StatusCode::SERVICE_UNAVAILABLE;
            }
            Some(tx) => tx,
        };

        let update = match serde_json::from_str::<Update>(&input) {
            Ok(mut update) => {
                // See HACK comment in
                // `teloxide_core::net::request::deserialize_update_response`.
                restore_raw_update(&mut update, &input);
                update
            }
            Err(error) => match quarantine_update(&input) {
                Some(update) => {
                    log::warn!(
                        "Webhook update {} failed typed decoding: {}",
                        update.id.0,
                        update_parse_error_summary(&error, input.len())
                    );
                    update
                }
                None => {
                    log::error!("{}", update_parse_error_summary(&error, input.len()));
                    return StatusCode::UNPROCESSABLE_ENTITY;
                }
            },
        };

        // Acknowledge only after the bounded in-memory queue accepts
        // the update (#538): a full queue (or a closed receiver) is a
        // non-acknowledgement, so Telegram redelivers instead of this
        // process retaining an unbounded backlog.
        match tx.try_send(Ok(update)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                log::warn!("Webhook update queue is full, update not acknowledged");
                return StatusCode::SERVICE_UNAVAILABLE;
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                log::error!("Webhook update receiver is closed, update dropped");
                return StatusCode::SERVICE_UNAVAILABLE;
            }
        }

        StatusCode::OK
    }

    let (stop_token, stop_flag) = mk_stop_token();

    let app = axum::Router::new()
        .route(&options.path, post(telegram_request))
        // Explicit body bound (axum's default is the same 2 MiB; see
        // `WEBHOOK_BODY_LIMIT`): oversized bodies are rejected with 413
        // before the handler decodes them.
        .layer(axum::extract::DefaultBodyLimit::max(WEBHOOK_BODY_LIMIT))
        .layer(TraceLayer::new_for_http())
        .with_state(WebhookState {
            tx: ClosableSender::new(tx),
            flag: stop_flag.clone(),
            secret: options.secret_token,
        });

    let stream = ReceiverStream::new(rx);

    // `hint_allowed_updates` is intentionally not plumbed to a new
    // `set_webhook` call: by the time the dispatcher hints, this listener
    // may have no bot handle at all (`axum_no_setup`), and re-registering
    // would need the original webhook parameters (certificate included).
    // Instead of silently discarding the hint, warn that Telegram keeps
    // its previous `allowed_updates` setting.
    let listener = StatefulListener::new_with_hints(
        (stream, stop_token),
        tuple_first_mut,
        |state: &mut (_, StopToken)| state.1.clone(),
        Some(|_state: &mut (_, StopToken), hint: &mut dyn Iterator<Item = AllowedUpdate>| {
            let hinted: Vec<AllowedUpdate> = hint.collect();
            log::warn!(
                "Webhook listener ignoring `allowed_updates` hint {hinted:?}: Telegram keeps its \
                 previous `allowed_updates` setting for this bot; call `set_webhook` with \
                 explicit `allowed_updates` to filter server-side"
            );
        }),
    );

    (listener, stop_flag, app)
}

fn update_parse_error_summary(error: &serde_json::Error, body_len: usize) -> String {
    format!(
        "Cannot parse update JSON body ({body_len} bytes; {:?} at line {}, column {}; payload \
         omitted).",
        error.classify(),
        error.line(),
        error.column()
    )
}

/// Builds the quarantined form of a webhook body that failed typed
/// decoding, mirroring the polling decoder: succeeds only when the payload
/// carries exactly one trustworthy `update_id`.
fn quarantine_update(input: &str) -> Option<Update> {
    let raw = serde_json::from_str::<Box<serde_json::value::RawValue>>(input).ok()?;
    let quarantined = QuarantinedUpdate::new(raw).ok()?;
    Some(Update { id: quarantined.id(), kind: UpdateKind::Malformed(quarantined) })
}

fn restore_raw_update(update: &mut Update, input: &str) {
    if let UpdateKind::Error(value) = &mut update.kind {
        *value = serde_json::from_str(input).unwrap_or_default();
        if let Some(fields) = value.as_object_mut() {
            // `update_id` is already stored in `Update::id` and serialized by
            // the flattened `UpdateKind`.
            fields.remove("update_id");
        }
    }
}

type UpdateSender = mpsc::Sender<Result<Update, std::convert::Infallible>>;
type UpdateCSender = ClosableSender<Result<Update, std::convert::Infallible>>;

#[derive(Clone)]
struct WebhookState {
    tx: UpdateCSender,
    flag: StopFlag,
    secret: Option<String>,
}

/// A terrible workaround to drop axum extension
struct ClosableSender<T> {
    origin: std::sync::Arc<std::sync::RwLock<Option<mpsc::Sender<T>>>>,
}

impl<T> Clone for ClosableSender<T> {
    fn clone(&self) -> Self {
        Self { origin: self.origin.clone() }
    }
}

impl<T> ClosableSender<T> {
    fn new(sender: mpsc::Sender<T>) -> Self {
        Self { origin: std::sync::Arc::new(std::sync::RwLock::new(Some(sender))) }
    }

    fn get(&self) -> Option<mpsc::Sender<T>> {
        self.origin.read().unwrap().clone()
    }

    fn close(&mut self) {
        self.origin.write().unwrap().take();
    }
}

struct XTelegramBotApiSecretToken(Option<Vec<u8>>);

impl<S> FromRequestParts<S> for XTelegramBotApiSecretToken {
    type Rejection = StatusCode;

    fn from_request_parts(
        req: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        use crate::update_listeners::webhooks::check_secret;

        let res = req
            .headers
            .remove("x-telegram-bot-api-secret-token")
            .map(|header| {
                check_secret(header.as_bytes())
                    .map(<_>::to_owned)
                    .map_err(|_| StatusCode::BAD_REQUEST)
            })
            .transpose()
            .map(Self);

        async { res }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn webhook_router_merges_with_application_state() {
        use axum::{body::Body, http::Request, routing::get, Router};
        use futures::{FutureExt, StreamExt};
        use tower::ServiceExt;

        use crate::update_listeners::AsUpdateStream;

        #[derive(Clone)]
        struct AppState(&'static str);

        async fn health(State(state): State<AppState>) -> &'static str {
            state.0
        }

        let options = Options::new(
            "127.0.0.1:8080".parse().unwrap(),
            "https://example.com/telegram".parse().unwrap(),
        )
        .secret_token("fixture-webhook-secret".into());
        let (mut listener, _stop, webhook_router) = axum_no_setup(options);
        let app: Router<AppState> = Router::new()
            .route("/health", get(health))
            .merge(webhook_router.with_state::<AppState>(()));
        let app: Router = app.with_state(AppState("ready"));
        let response = app
            .clone()
            .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 32).await.unwrap();
        assert_eq!(&body[..], b"ready");

        let update_request = |secret: &str| {
            Request::post("/telegram")
                .header("x-telegram-bot-api-secret-token", secret)
                .body(Body::from(concat!(
                    r#"{"update_id":7,"message":{"message_id":1,"date":1700000000,"#,
                    r#""chat":{"id":42,"type":"private","first_name":"Fixture"},"text":"fixture"}}"#,
                )))
                .unwrap()
        };
        let mut updates = std::pin::pin!(listener.as_stream());
        let rejected = app.clone().oneshot(update_request("wrong-fixture-secret")).await.unwrap();
        assert_eq!(rejected.status(), StatusCode::UNAUTHORIZED);
        assert!(updates.next().now_or_never().is_none(), "rejected update reached listener");

        let accepted = app.oneshot(update_request("fixture-webhook-secret")).await.unwrap();
        assert_eq!(accepted.status(), StatusCode::OK);
        let update = tokio::time::timeout(std::time::Duration::from_secs(1), updates.next())
            .await
            .expect("valid update must reach webhook listener")
            .expect("listener must stay open")
            .unwrap();
        assert_eq!(update.id, teloxide_core::types::UpdateId(7));
        let UpdateKind::Message(message) = update.kind else {
            panic!("expected a decoded message");
        };
        assert_eq!(message.text(), Some("fixture"));
    }

    // A duplicated non-`update_id` key makes typed decoding fail, but
    // the update still carries one trustworthy `update_id`.
    const MALFORMED_WITH_ID: &str = concat!(
        r#"{"update_id":9,"message":{"message_id":1,"date":1700000000,"#,
        r#""chat":{"id":42,"type":"private","first_name":"Fixture"},"text":"one"},"#,
        r#""message":{"message_id":2,"date":1700000000,"chat":{"id":42,"type":"private","first_name":"Fixture"},"text":"two"}}"#,
    );

    #[tokio::test]
    async fn webhook_quarantines_malformed_update_with_valid_id() {
        use axum::{body::Body, http::Request, Router};
        use futures::StreamExt;
        use tower::ServiceExt;

        use crate::update_listeners::AsUpdateStream;

        let options = Options::new(
            "127.0.0.1:8080".parse().unwrap(),
            "https://example.com/telegram".parse().unwrap(),
        );
        let (mut listener, _stop, router) = axum_no_setup(options);
        let app: Router = router;
        let mut updates = std::pin::pin!(listener.as_stream());

        let body = MALFORMED_WITH_ID;
        let response =
            app.oneshot(Request::post("/telegram").body(Body::from(body)).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let update = tokio::time::timeout(std::time::Duration::from_secs(1), updates.next())
            .await
            .expect("quarantined update must reach the listener")
            .expect("listener must stay open")
            .unwrap();
        assert_eq!(update.id, teloxide_core::types::UpdateId(9));
        let UpdateKind::Malformed(quarantined) = update.kind else {
            panic!("expected a quarantined update, got {:?}", update.kind);
        };
        assert_eq!(quarantined.id(), update.id);
        assert_eq!(quarantined.raw(), body);
    }

    #[tokio::test]
    async fn webhook_does_not_acknowledge_quarantine_when_listener_is_dropped() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let options = Options::new(
            "127.0.0.1:8080".parse().unwrap(),
            "https://example.com/telegram".parse().unwrap(),
        );
        let (listener, _stop, router) = axum_no_setup(options);
        drop(listener);

        let response = router
            .oneshot(Request::post("/telegram").body(Body::from(MALFORMED_WITH_ID)).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn webhook_rejects_unquarantinable_updates_without_acknowledging() {
        use axum::{body::Body, http::Request, Router};
        use futures::{FutureExt, StreamExt};
        use tower::ServiceExt;

        use crate::update_listeners::AsUpdateStream;

        let options = Options::new(
            "127.0.0.1:8080".parse().unwrap(),
            "https://example.com/telegram".parse().unwrap(),
        );
        let (mut listener, _stop, router) = axum_no_setup(options);
        let app: Router = router;
        let mut updates = std::pin::pin!(listener.as_stream());

        for body in [
            // Missing update_id.
            r#"{"message":{"message_id":1,"date":1700000000,"chat":{"id":42,"type":"private","first_name":"Fixture"},"text":"fixture"}}"#,
            // Duplicate update_id.
            r#"{"update_id":9,"update_id":10,"message":{"message_id":"bad","date":1700000000,"chat":{"id":42,"type":"private","first_name":"Fixture"},"text":"fixture"}}"#,
            // Mistyped update_id.
            r#"{"update_id":"nine","message":{"message_id":1,"date":1700000000,"chat":{"id":42,"type":"private","first_name":"Fixture"},"text":"fixture"}}"#,
            // Not a JSON object at all.
            r#"["not","an","update"]"#,
            // Not JSON.
            "not json",
        ] {
            let response = app
                .clone()
                .oneshot(Request::post("/telegram").body(Body::from(body)).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
            assert!(
                updates.next().now_or_never().is_none(),
                "unquarantinable update reached listener: {body}"
            );
        }
    }

    #[test]
    fn secret_matches_covers_presence_content_and_length() {
        assert!(secret_matches(None, None));
        assert!(secret_matches(Some(b"abc"), Some(b"abc")));
        assert!(!secret_matches(Some(b"abc"), Some(b"abd")));
        assert!(!secret_matches(Some(b"abc"), Some(b"ab")));
        assert!(!secret_matches(Some(b"ab"), Some(b"abc")));
        assert!(!secret_matches(None, Some(b"abc")));
        assert!(!secret_matches(Some(b"abc"), None));
        assert!(!secret_matches(Some(b""), Some(b"a")));
    }

    #[test]
    fn webhook_options_validation_rejects_invalid_secret_and_path() {
        use crate::update_listeners::webhooks::validate_webhook_options;

        let base = || {
            Options::new(
                "127.0.0.1:8080".parse().unwrap(),
                "https://example.com/telegram".parse().unwrap(),
            )
        };

        validate_webhook_options(&base());

        // Direct public-field assignment bypasses the validating setter;
        // setup validation must still catch it.
        let mut bad_secret = base();
        bad_secret.secret_token = Some("not valid!".into());
        assert!(
            std::panic::catch_unwind(|| validate_webhook_options(&bad_secret)).is_err(),
            "invalid secret assigned via field must be rejected at setup"
        );

        let mut empty_secret = base();
        empty_secret.secret_token = Some(String::new());
        assert!(std::panic::catch_unwind(|| validate_webhook_options(&empty_secret)).is_err());

        let mut bad_path = base();
        bad_path.path = "telegram".into();
        assert!(
            std::panic::catch_unwind(|| validate_webhook_options(&bad_path)).is_err(),
            "path without leading `/` must be rejected at setup"
        );
    }

    #[test]
    fn webhook_queue_capacity_validates_both_bounds() {
        use tokio::sync::Semaphore;

        for capacity in [0, Semaphore::MAX_PERMITS + 1, usize::MAX] {
            assert!(std::panic::catch_unwind(|| validate_queue_capacity(capacity)).is_err());
        }
        validate_queue_capacity(1);
        validate_queue_capacity(Semaphore::MAX_PERMITS);
    }

    #[tokio::test]
    async fn webhook_queue_bound_rejects_with_503_when_full() {
        use axum::{body::Body, http::Request, Router};
        use futures::StreamExt;
        use tower::ServiceExt;

        use crate::update_listeners::AsUpdateStream;

        // #538: with a never-polled consumer, at most `queue_capacity`
        // updates are accepted (200); the rest get 503 (non-ack), and
        // the accepted ones are delivered in order once polling starts.
        let options = Options::new(
            "127.0.0.1:8080".parse().unwrap(),
            "https://example.com/telegram".parse().unwrap(),
        );
        let (mut listener, _stop, router) = axum_no_setup_with_queue_capacity(options, 2);
        let app: Router = router;

        let request = |update_id: u32| {
            let body = format!(
                r#"{{"update_id":{update_id},"message":{{"message_id":1,"date":1700000000,"chat":{{"id":42,"type":"private","first_name":"Fixture"}},"text":"fixture"}}}}"#
            );
            Request::post("/telegram").body(Body::from(body)).unwrap()
        };
        let mut statuses = Vec::new();
        for update_id in 1..=4 {
            statuses.push(app.clone().oneshot(request(update_id)).await.unwrap().status());
        }
        assert_eq!(
            statuses,
            [
                StatusCode::OK,
                StatusCode::OK,
                StatusCode::SERVICE_UNAVAILABLE,
                StatusCode::SERVICE_UNAVAILABLE
            ]
        );

        let mut updates = std::pin::pin!(listener.as_stream());
        let mut next = async || {
            tokio::time::timeout(std::time::Duration::from_secs(1), updates.next())
                .await
                .expect("queued update must be delivered once polling starts")
                .expect("listener must stay open")
                .unwrap()
                .id
        };
        assert_eq!(next().await, teloxide_core::types::UpdateId(1));
        // Retry the first rejected update after one slot is released.
        assert_eq!(app.oneshot(request(3)).await.unwrap().status(), StatusCode::OK);
        assert_eq!(next().await, teloxide_core::types::UpdateId(2));
        assert_eq!(next().await, teloxide_core::types::UpdateId(3));
    }

    #[test]
    fn restored_error_update_keeps_payload_without_duplicating_id() {
        let input = r#"{"update_id":7,"future_update":{"opaque":1}}"#;
        let mut update: Update = serde_json::from_str(input).unwrap();

        restore_raw_update(&mut update, input);

        let encoded = serde_json::to_vec(&update).unwrap();
        let update_id = b"\"update_id\"";
        assert_eq!(
            encoded.windows(update_id.len()).filter(|window| *window == update_id).count(),
            1
        );
        let replayed: Update = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(replayed, update);
        assert_eq!(replayed.id.0, 7);
        assert!(matches!(replayed.kind, UpdateKind::Error(_)));
    }

    #[test]
    fn webhook_parse_error_summary_redacts_source_contents() {
        let private = "private message text";
        let input = format!(r#"{{"update_id":{private:?}}}"#);
        let error = serde_json::from_str::<Update>(&input).unwrap_err();
        assert!(error.to_string().contains(private));

        let summary = update_parse_error_summary(&error, input.len());
        assert!(!summary.contains(private));
        assert!(!summary.contains(&input));
    }
}

#[cfg(test)]
#[path = "axum_lifecycle_tests.rs"]
mod lifecycle_tests;
