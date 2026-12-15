//! Webhook entrypoint: one Telegram update -> Durable Object receipt
//! (idempotency) -> finite Dispatcher listener -> Bot API via host Fetch.
//! Adapted from the experiment's bot_probe fixture (proven in workerd),
//! slimmed to the production shape: any message gets a `pong` reply,
//! callback queries are answered, nothing else.
use std::{
    convert::Infallible,
    pin::Pin,
    sync::{Arc, Mutex},
};

use futures_util::{stream, Stream, StreamExt};
use sha2::{Digest, Sha256};
use teloxide::{
    dispatching::{UpdateHandler, WorkerError},
    dptree,
    error_handlers::IgnoringErrorHandler,
    payloads::SendMessageSetters,
    prelude::*,
    requests::Request as _,
    stop::{mk_stop_token, StopToken},
    types::{CallbackQuery, Me},
    update_listeners::{AsUpdateStream, UpdateListener},
};
use teloxide_storage::{
    v2::{InsertOutcome, Scope, ScopedKey, VersionedStorage},
    DurableObjectSqliteStorage,
};
use worker::{durable_object, DurableObject, Env, Error, Method, Request, Response, Result, State};

#[derive(Debug)]
enum HandlerError {
    Bot(teloxide::RequestError),
}

impl From<teloxide::RequestError> for HandlerError {
    fn from(error: teloxide::RequestError) -> Self {
        Self::Bot(error)
    }
}

#[derive(Default)]
struct Evidence {
    events: Vec<(&'static str, u32)>,
    bot_id: Option<u64>,
    transport_error: Option<teloxide::RequestError>,
    worker_failed: bool,
}

type Recorder = Arc<Mutex<Evidence>>;

fn handler() -> UpdateHandler<HandlerError> {
    dptree::entry()
        .branch(Update::filter_message().endpoint(send_pong))
        .branch(Update::filter_callback_query().endpoint(
        |bot: Bot, query: CallbackQuery, me: Me, update: Update, recorder: Recorder| async move {
            bot.answer_callback_query(query.id).await?;
            let mut evidence = recorder.lock().unwrap();
            evidence.bot_id = Some(me.id.0);
            evidence.events.push(("callback", update.id.0));
            Ok(())
        },
    ))
}

async fn send_pong(
    bot: Bot,
    msg: Message,
    me: Me,
    update: Update,
    recorder: Recorder,
) -> std::result::Result<(), HandlerError> {
    bot.send_message("pong").chat_id(msg.chat.id).await?;
    let mut evidence = recorder.lock().unwrap();
    evidence.bot_id = Some(me.id.0);
    evidence.events.push(("message", update.id.0));
    Ok(())
}

// The HTTP request owns an already accepted, finite batch. As with other
// buffered listeners, stop prevents new input but the accepted batch drains.
struct FixtureListener {
    updates: Vec<Update>,
    stop: StopToken,
}

impl FixtureListener {
    fn new(updates: Vec<Update>) -> Self {
        Self { updates, stop: mk_stop_token().0 }
    }
}

impl<'a> AsUpdateStream<'a> for FixtureListener {
    type StreamErr = Infallible;
    type Stream = Pin<Box<dyn Stream<Item = std::result::Result<Update, Infallible>> + Send + 'a>>;

    fn as_stream(&'a mut self) -> Self::Stream {
        Box::pin(stream::iter(std::mem::take(&mut self.updates).into_iter().map(Ok)))
    }
}

impl UpdateListener for FixtureListener {
    type Err = Infallible;

    fn stop_token(&mut self) -> StopToken {
        self.stop.clone()
    }
}

/// Constant-time-ish secret compare: SHA-256 both sides (`sha2`, already
/// in the workspace lock via teloxide-core's dependency graph), then
/// xor-fold the fixed-size digests so the comparison does not early-exit
/// on the first differing byte.
fn secret_matches(provided: Option<&str>, expected: &str) -> bool {
    let Some(provided) = provided else { return false };
    let provided_hash = Sha256::digest(provided.as_bytes());
    let expected_hash = Sha256::digest(expected.as_bytes());
    let mut diff = 0_u8;
    for (left, right) in provided_hash.iter().zip(expected_hash.iter()) {
        diff |= left ^ right;
    }
    diff == 0
}

fn env_secret(env: &Env, name: &str) -> Option<String> {
    env.var(name).ok().map(|value| value.to_string()).filter(|value| !value.is_empty())
}

/// Typed Durable Object receipt response. `deny_unknown_fields` makes
/// shape violations (missing field, wrong type, unknown field,
/// non-JSON) fail parsing instead of being silently coerced.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReceiptResponse {
    duplicate: bool,
}

pub async fn exercise(mut req: Request, env: Env) -> Result<Response> {
    // Fail-closed: an unset/empty WEBHOOK_SECRET rejects every delivery
    // before the body is read or a receipt is claimed. Register the same
    // value with Telegram via setWebhook `secret_token`.
    let Some(expected_secret) = env_secret(&env, "WEBHOOK_SECRET") else {
        return Response::error("webhook secret not configured", 503);
    };
    let provided_secret = req.headers().get("x-telegram-bot-api-secret-token")?;
    if !secret_matches(provided_secret.as_deref(), &expected_secret) {
        return Response::error("invalid webhook secret", 401);
    }

    // Config errors must not burn a receipt: validate the bot token (and
    // API URL) before claiming the Durable Object receipt below.
    let Some(token) = env_secret(&env, "TELEGRAM_BOT_TOKEN") else {
        return Response::error("TELEGRAM_BOT_TOKEN is not configured", 503);
    };
    let mut bot = Bot::new(token);
    if let Some(api_url) = env_secret(&env, "TELEGRAM_API_URL") {
        let parsed: reqwest::Url = match api_url.parse() {
            Ok(parsed) => parsed,
            Err(_) => return Response::error("invalid TELEGRAM_API_URL", 503),
        };
        bot = bot.set_api_url(parsed);
    }

    const BODY_LIMIT: usize = 64 * 1024;
    let length = req.headers().get("content-length")?.and_then(|len| len.parse::<usize>().ok());
    if length.is_some_and(|len| len > BODY_LIMIT) {
        return Response::error("request body too large", 413);
    }
    let mut body = Vec::new();
    let mut stream = req.stream()?;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if chunk.len() > BODY_LIMIT - body.len() {
            return Response::error("request body too large", 413);
        }
        body.extend_from_slice(&chunk);
    }
    // Starter contract: single-update deliveries only. Telegram sends one
    // update per webhook delivery; batch bodies are rejected explicitly.
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Incoming {
        Single(Box<Update>),
        Batch(Vec<Update>),
    }
    let updates = match serde_json::from_slice::<Incoming>(&body) {
        Ok(Incoming::Single(update)) => vec![*update],
        Ok(Incoming::Batch(updates)) if updates.len() == 1 => updates,
        Ok(Incoming::Batch(_)) => {
            return Response::error("expected a single update per delivery", 400)
        }
        Err(_) => return Response::error("invalid update", 400),
    };

    let update_key = format!("update-{}", updates[0].id.0);
    let receipt_req = Request::new(&format!("https://receipt.invalid/{update_key}"), Method::Post)?;
    let mut receipt = env
        .durable_object("RECEIPTS")?
        .get_by_name("global")?
        .fetch_with_request(receipt_req)
        .await?;
    if receipt.status_code() != 200 {
        return Response::error("receipt store unavailable", 503);
    }
    // The receipt is already claimed at this point (the DO inserted it
    // before responding); a malformed DO response must surface as a
    // dispatch-style 502 explicitly BEFORE dispatch, not a framework
    // 500 and never a dispatch. Residual at-most-once semantics: a
    // malformed DO response after the claim means the DO has already
    // consumed this update — the 502 is the log/signal of that loss,
    // and Telegram retries will read as duplicates. This acceptance
    // protocol relies on our own DO code returning exactly
    // `{"duplicate": bool}` (see `ReceiptResponse`); there is no
    // rollback of the claimed receipt.
    let receipt_response: ReceiptResponse = match receipt.json::<ReceiptResponse>().await {
        Ok(value) => value,
        Err(_) => return Response::error("dispatch failed", 502),
    };
    if receipt_response.duplicate {
        return Response::from_json(&serde_json::json!({ "duplicate": true }));
    }

    tokio::task::LocalSet::new()
        .run_until(async move {
            // The recorder allows a single GetMe: dropping a new unpolled
            // request cannot start Fetch. Dispatcher resolves Me itself.
            drop(bot.get_me().send());
            let recorder = Recorder::default();
            let default = Arc::clone(&recorder);
            let errors = Arc::clone(&recorder);
            let worker_errors = Arc::clone(&recorder);
            let mut dispatcher = Dispatcher::builder(bot.clone(), handler())
                .dependencies(dptree::deps![Arc::clone(&recorder)])
                .worker_queue_size(1)
                .default_handler(move |update: Arc<Update>| {
                    let recorder = Arc::clone(&default);
                    async move { recorder.lock().unwrap().events.push(("default", update.id.0)) }
                })
                .error_handler(Arc::new(move |error: HandlerError| {
                    let recorder = Arc::clone(&errors);
                    async move {
                        let mut evidence = recorder.lock().unwrap();
                        let HandlerError::Bot(error) = error;
                        evidence.transport_error = Some(error);
                    }
                }))
                .worker_error_handler(Arc::new(move |_: WorkerError| {
                    let recorder = Arc::clone(&worker_errors);
                    async move { recorder.lock().unwrap().worker_failed = true }
                }))
                .build();
            let count = updates.len();
            // The receipt is already claimed: a dispatch failure surfaces
            // as 502 (not a generic 500), and Telegram retries of this
            // delivery will read as duplicates.
            if dispatcher
                .try_dispatch_with_listener(
                    FixtureListener::new(updates),
                    IgnoringErrorHandler::new(),
                )
                .await
                .is_err()
            {
                return Response::error("dispatch failed", 502);
            }

            let (events, bot_id) = {
                let mut evidence = recorder.lock().unwrap();
                if evidence.transport_error.take().is_some() {
                    return Response::error("dispatch failed", 502);
                }
                if evidence.worker_failed || evidence.events.len() != count {
                    return Response::error("dispatch failed", 502);
                }
                let events = std::mem::take(&mut evidence.events);
                (events, evidence.bot_id)
            };

            Response::from_json(&serde_json::json!({
                "duplicate": false,
                "bot_id": bot_id, "dispatched": count, "events": events,
            }))
        })
        .await
}

/// SQLite-backed receipt store: `insert_if_absent` is the durable
/// acceptance claim for one `update_id`. Lazy open mirrors the
/// experiment's DurableStorageContract fixture.
#[durable_object(fetch)]
pub struct ReceiptStore {
    state: State,
    storage: std::sync::OnceLock<DurableObjectSqliteStorage>,
}

impl DurableObject for ReceiptStore {
    fn new(state: State, _env: Env) -> Self {
        Self { state, storage: std::sync::OnceLock::new() }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        if self.storage.get().is_none() {
            let storage = DurableObjectSqliteStorage::open(self.state.storage().sql())
                .map_err(|_| Error::RustError("receipt store open failed".into()))?;
            let _ = self.storage.set(storage);
        }
        let storage = self.storage.get().expect("initialized");
        let update_key = req.path().trim_start_matches('/').to_owned();
        let scope = Scope::new("webhook-receipts")
            .map_err(|_| Error::RustError("invalid receipt scope".into()))?;
        let key = ScopedKey::new(scope, update_key)
            .map_err(|_| Error::RustError("invalid receipt key".into()))?;
        let outcome = storage
            .insert_if_absent(key, vec![1_u8])
            .await
            .map_err(|_| Error::RustError("receipt store failed".into()))?;
        let duplicate = matches!(outcome, InsertOutcome::Existing { .. });
        Response::from_json(&serde_json::json!({ "duplicate": duplicate }))
    }
}
