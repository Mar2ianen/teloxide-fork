//! Real Teloxide Dispatcher and Bot against a local, synthetic Bot API.
use std::{
    convert::Infallible,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{stream, Stream, StreamExt};
use teloxide::{
    dispatching::{UpdateHandler, WorkerError},
    dptree,
    error_handlers::IgnoringErrorHandler,
    payloads::{EditMessageTextSetters, SendDocumentSetters, SendMessageSetters, SendPhotoSetters},
    prelude::*,
    requests::Request as _,
    stop::{mk_stop_token, StopToken},
    types::{CallbackQuery, InputFile, Me, MessageEntity, ParseMode, UpdateId},
    update_listeners::{AsUpdateStream, UpdateListener},
    utils::{command::BotCommands, render::Renderer},
};
use worker::{Env, Error, Request, Response, Result};

#[derive(BotCommands, Clone)]
#[command(rename_rule = "lowercase")]
enum Command {
    Ping,
    Fail,
}

#[derive(Debug)]
enum FixtureError {
    Bot(teloxide::RequestError),
    Synthetic(UpdateId),
}

impl From<teloxide::RequestError> for FixtureError {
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

fn handler() -> UpdateHandler<FixtureError> {
    dptree::entry()
        .branch(
            Update::filter_message()
                .filter_command::<Command>()
                .endpoint(send_fixture_replies),
        )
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

async fn send_fixture_replies(
    bot: Bot,
    msg: Message,
    me: Me,
    update: Update,
    command: Command,
    recorder: Recorder,
) -> std::result::Result<(), FixtureError> {
    recorder.lock().unwrap().bot_id = Some(me.id.0);
    if matches!(command, Command::Fail) {
        return Err(FixtureError::Synthetic(update.id));
    }
    let chat = msg.chat.id;
    let sent = bot.send_message("pong").chat_id(chat).await?;
    let html = Renderer::new("x<&", &[MessageEntity::bold(0, 1)]).as_html();
    bot.edit_message_text(chat, sent.id, html).parse_mode(ParseMode::Html).await?;
    let bytes = &b"\x00\x80\xffpayload"[..];
    bot.send_document(InputFile::memory(bytes).file_name("fixture.bin")).chat_id(chat).await?;
    bot.send_photo(InputFile::memory(bytes).file_name("fixture.jpg")).chat_id(chat).await?;
    recorder.lock().unwrap().events.push(("command", update.id.0));
    Ok(())
}

// The HTTP request owns an already accepted, finite batch. As with other
// buffered listeners, stop prevents new input but the accepted batch drains.
struct FixtureListener {
    updates: Vec<Update>,
    stop: StopToken,
    input_witness: Option<tokio::sync::mpsc::UnboundedSender<()>>,
}

impl FixtureListener {
    fn new(updates: Vec<Update>) -> Self {
        Self { updates, stop: mk_stop_token().0, input_witness: None }
    }
}

impl<'a> AsUpdateStream<'a> for FixtureListener {
    type StreamErr = Infallible;
    type Stream = Pin<Box<dyn Stream<Item = std::result::Result<Update, Infallible>> + Send + 'a>>;

    fn as_stream(&'a mut self) -> Self::Stream {
        let witness = self.input_witness.take();
        Box::pin(stream::iter(std::mem::take(&mut self.updates).into_iter().map(move |update| {
            if let Some(witness) = &witness {
                let _ = witness.send(());
            }
            Ok(update)
        })))
    }
}

impl UpdateListener for FixtureListener {
    type Err = Infallible;

    fn stop_token(&mut self) -> StopToken {
        self.stop.clone()
    }
}

use teloxide::types as fixture_types;

#[path = "../../../crates/teloxide-core/tests/fixtures/mixed_message_lifecycle.rs"]
mod mixed_message_fixture;

#[path = "service_message_fixture.rs"]
mod service_message_fixture;

// Fixed, ordinary three-message chain. This is a lifecycle smoke
// test, not a stack measurement or a portable depth-limit assertion.
fn reply_chain_lifecycle(update: &Update) -> bool {
    fn ids(update: &Update) -> Option<[i32; 3]> {
        let teloxide::types::UpdateKind::Message(message) = &update.kind else { return None };
        let parent = message.reply_to_message()?;
        let leaf = parent.reply_to_message()?;
        if leaf.reply_to_message().is_some() {
            return None;
        }
        Some([message.id.0, parent.id.0, leaf.id.0])
    }

    let expected = Some([73, 72, 71]);
    let cloned = update.clone();
    if ids(update) != expected || ids(&cloned) != expected {
        return false;
    }
    let Ok(value) = serde_json::to_value(&cloned) else { return false };
    drop(cloned);
    let Ok(round_trip) = serde_json::from_value::<Update>(value) else { return false };
    let preserved = round_trip.id == update.id && ids(&round_trip) == expected;
    drop(round_trip);
    preserved
}

#[path = "../../../crates/teloxide-core/tests/fixtures/rich_inline_round_trip.rs"]
mod rich_inline_fixture;

use teloxide::{
    types as fixture_message,
    utils::{html as fixture_html, markdown as fixture_markdown, render as fixture_render},
};

#[path = "../../../crates/teloxide-renderer/tests/fixtures/quote_line_feed_routes.rs"]
mod quote_line_feed_fixture;

pub async fn exercise(mut req: Request, env: Env) -> Result<Response> {
    if !rich_inline_fixture::rich_inline_round_trip() {
        return Response::error("Fixture Rich inline round trip changed its wire form", 500);
    }

    const BODY_LIMIT: usize = 8192;
    let length = req.headers().get("content-length")?.and_then(|len| len.parse::<usize>().ok());
    if length.is_some_and(|len| len > BODY_LIMIT) {
        return Response::error("Fixture body too large", 413);
    }
    let cancel = req.headers().get("x-fixture-dispatch-cancel")?;
    let check_replies = req.headers().get("x-fixture-reply-chain")?;
    if check_replies.as_deref() == Some("1") {
        if let Err(message) = quote_line_feed_fixture::quote_line_feed_routes() {
            return Response::error(message, 500);
        }
        if let Err(field) = service_message_fixture::service_message_lifecycle() {
            return Response::error(format!("Fixture service lifecycle changed at {field}"), 500);
        }
        if let Err(field) = service_message_fixture::recursive_service_message_lifecycle() {
            return Response::error(format!("Fixture recursive service changed at {field}"), 500);
        }
        if let Err(reason) = mixed_message_fixture::nine_message_candidate_lifecycle() {
            return Response::error(reason, 500);
        }
        if let Err(route) = mixed_message_fixture::message_update_entry_points() {
            return Response::error(format!("Fixture reply lifecycle changed at {route}"), 500);
        }
    }
    let mut body = Vec::new();
    let mut stream = req.stream()?;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if chunk.len() > BODY_LIMIT - body.len() {
            return Response::error("Fixture body too large", 413);
        }
        body.extend_from_slice(&chunk);
    }
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Fixture {
        Single(Box<Update>),
        Batch(Vec<Update>),
    }
    let updates = match serde_json::from_slice::<Fixture>(&body) {
        Ok(Fixture::Single(update)) => vec![*update],
        Ok(Fixture::Batch(updates)) if (1..=4).contains(&updates.len()) => updates,
        _ => return Response::error("Invalid fixture updates", 400),
    };

    if check_replies.as_deref() == Some("1")
        && !updates.iter().find(|update| update.id.0 == 1).is_some_and(reply_chain_lifecycle)
    {
        return Response::error("Fixture reply chain changed during lifecycle", 500);
    }

    if check_replies.as_deref() == Some("1")
        && !updates
            .iter()
            .find(|update| update.id.0 == 2)
            .is_some_and(mixed_message_fixture::callback_message_lifecycle)
    {
        return Response::error("Fixture callback reply/pin changed during lifecycle", 500);
    }

    if check_replies.as_deref() == Some("2")
        && !updates
            .iter()
            .find(|update| update.id.0 == 3)
            .is_some_and(mixed_message_fixture::mixed_message_lifecycle)
    {
        return Response::error("Fixture reply/pin chain changed during lifecycle", 500);
    }

    let bot = Bot::new("fixture").set_api_url("https://telorite-probe.invalid".parse()?);
    match cancel.as_deref() {
        Some("1") => return exercise_cancellation(bot, updates, false).await,
        Some("2") => return exercise_cancellation(bot, updates, true).await,
        _ => {}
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
                .error_handler(Arc::new(move |error: FixtureError| {
                    let recorder = Arc::clone(&errors);
                    async move {
                        let mut evidence = recorder.lock().unwrap();
                        match error {
                            FixtureError::Bot(error) => evidence.transport_error = Some(error),
                            FixtureError::Synthetic(id) => evidence.events.push(("error", id.0)),
                        }
                    }
                }))
                .worker_error_handler(Arc::new(move |_: WorkerError| {
                    let recorder = Arc::clone(&worker_errors);
                    async move { recorder.lock().unwrap().worker_failed = true }
                }))
                .build();
            let count = updates.len();
            dispatcher
                .try_dispatch_with_listener(
                    FixtureListener::new(updates),
                    IgnoringErrorHandler::new(),
                )
                .await
                .map_err(bot_error)?;

            let (events, bot_id) = {
                let mut evidence = recorder.lock().unwrap();
                if let Some(error) = evidence.transport_error.take() {
                    return Err(bot_error(error));
                }
                if evidence.worker_failed || evidence.events.len() != count {
                    return Response::error("Dispatcher did not drain every fixture update", 500);
                }
                let events = std::mem::take(&mut evidence.events);
                (events, evidence.bot_id)
            };

            // Negative wires: non-memory attachment inputs must fail before
            // Fetch. The local recorder rejects any unexpected extra call.
            for file in [InputFile::file("unused-fixture-file"), InputFile::read(&b"unpolled"[..])]
            {
                let err = bot.send_document(file).chat_id(ChatId(42)).await;
                if !matches!(err, Err(teloxide::RequestError::Io(error))
                    if error.kind() == std::io::ErrorKind::Unsupported)
                {
                    return Response::error("Expected unsupported attachment", 500);
                }
            }
            let receipt = crate::sqlite_probe::store_fixture_receipt(&env).await?;
            Response::from_json(&serde_json::json!({
                "bot_id": bot_id, "dispatched": count, "sqlite_revision": receipt, "events": events,
            }))
        })
        .await
}

async fn exercise_cancellation(
    bot: Bot,
    updates: Vec<Update>,
    backpressure: bool,
) -> Result<Response> {
    let count = if backpressure { 4 } else { 2 };
    let chat = updates.first().and_then(Update::chat).map(|chat| chat.id);
    if updates.len() != count
        || chat.is_none()
        || updates[1].chat().is_some()
        || updates[2..].iter().any(|update| update.chat().map(|chat| chat.id) != chat)
    {
        return Response::error("Cancellation fixture needs keyed and unkeyed updates", 400);
    }
    let mut expected = [updates[0].id.0, updates[1].id.0];
    expected.sort_unstable();

    struct PendingHandler(u32, tokio::sync::mpsc::UnboundedSender<u32>);
    impl Drop for PendingHandler {
        fn drop(&mut self) {
            let _ = self.1.send(self.0);
        }
    }

    let scope = tokio::task::LocalSet::new();
    let (drops, mut dropped) = tokio::sync::mpsc::unbounded_channel();
    let mut observed = scope
        .run_until(async {
            let (started, mut starts) = tokio::sync::mpsc::unbounded_channel();
            let (witness, mut taken) = tokio::sync::mpsc::unbounded_channel();
            let mut listener = FixtureListener::new(updates);
            listener.input_witness = Some(witness);
            let handler: UpdateHandler<Infallible> =
                dptree::entry().endpoint(move |update: Update| {
                    let started = started.clone();
                    let drops = drops.clone();
                    async move {
                        let _pending = PendingHandler(update.id.0, drops);
                        let _ = started.send(update.id.0);
                        std::future::pending::<std::result::Result<(), Infallible>>().await
                    }
                });
            let mut dispatcher = Dispatcher::builder(bot, handler).worker_queue_size(1).build();
            let dispatch =
                dispatcher.try_dispatch_with_listener(listener, IgnoringErrorHandler::new());
            tokio::pin!(dispatch);
            // Both worker kinds started. If the listener yielded four updates,
            // the final same-chat send is blocked behind the full keyed queue;
            // otherwise the finite two-update stream has entered the drain.
            tokio::select! {
                result = &mut dispatch => match result {
                    Ok(()) => Err(Error::RustError("Dispatch returned before cancellation".into())),
                    Err(error) => Err(bot_error(error)),
                },
                observation = tokio::time::timeout(Duration::from_secs(2), async {
                    for _ in 0..count {
                        taken.recv().await?;
                    }
                    Some([starts.recv().await?, starts.recv().await?])
                }) => observation.ok().flatten()
                    .ok_or_else(|| Error::RustError("Workers did not start".into())),
            }
        })
        .await?;
    drop(scope);

    // In Cloudflare the host LocalRuntime owns the scheduler; aborting a
    // worker notifies it and its pending handler is dropped on a later poll.
    let cancellation = tokio::time::timeout(Duration::from_secs(2), async {
        Some([dropped.recv().await?, dropped.recv().await?])
    })
    .await
    .ok()
    .flatten();
    let Some(mut cancelled) = cancellation else {
        return Response::error("Dispatcher workers escaped the request scope", 500);
    };
    observed.sort_unstable();
    cancelled.sort_unstable();
    if observed != expected || cancelled != expected {
        return Response::error("Unexpected workers started or cancelled", 500);
    }
    Response::from_json(&serde_json::json!({ "started": observed, "cancelled": cancelled.len() }))
}

fn bot_error(err: teloxide::RequestError) -> Error {
    Error::RustError(err.to_string())
}
