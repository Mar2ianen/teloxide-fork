//! Real Teloxide Bot and Telegram types against a local, synthetic Bot API.
use std::ops::ControlFlow;

use futures_util::StreamExt;

use teloxide::{
    dispatching::UpdateHandler,
    payloads::{EditMessageTextSetters, SendDocumentSetters, SendMessageSetters, SendPhotoSetters},
    prelude::*,
    requests::Request as _,
    types::{CallbackQuery, InputFile, Me, MessageEntity, ParseMode},
    utils::{command::BotCommands, render::Renderer},
};
use worker::{Env, Error, Request, Response, Result};

#[derive(BotCommands, Clone)]
#[command(rename_rule = "lowercase")]
enum Command {
    Ping,
}

fn handler() -> UpdateHandler<teloxide::RequestError> {
    dptree::entry()
        .branch(
            Update::filter_message()
                .filter_command::<Command>()
                .endpoint(send_fixture_replies),
        )
        .branch(Update::filter_callback_query().endpoint(|bot: Bot, query: CallbackQuery| async move {
            bot.answer_callback_query(query.id).await?;
            Ok(())
        }))
}

async fn send_fixture_replies(bot: Bot, msg: Message, _me: Me, Command::Ping: Command)
    -> std::result::Result<(), teloxide::RequestError>
{
    let chat = msg.chat.id;
    let sent = bot.send_message("pong").chat_id(chat).await?;
    let html = Renderer::new("x<&", &[MessageEntity::bold(0, 1)]).as_html();
    bot.edit_message_text(chat, sent.id, html).parse_mode(ParseMode::Html).await?;
    let bytes = &b"\x00\x80\xffpayload"[..];
    bot.send_document(InputFile::memory(bytes).file_name("fixture.bin")).chat_id(chat).await?;
    bot.send_photo(InputFile::memory(bytes).file_name("fixture.jpg")).chat_id(chat).await?;
    Ok(())
}

pub async fn exercise(mut req: Request, env: Env) -> Result<Response> {
    const BODY_LIMIT: usize = 8192;
    let length = req.headers().get("content-length")?.and_then(|len| len.parse::<usize>().ok());
    if length.is_some_and(|len| len > BODY_LIMIT) {
        return Response::error("Fixture body too large", 413);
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
        Pair(Box<[Update; 2]>),
    }
    let updates = match serde_json::from_slice::<Fixture>(&body) {
        Ok(Fixture::Single(update)) => vec![*update],
        Ok(Fixture::Pair(updates)) => Vec::from(*updates),
        Err(_) => return Response::error("Invalid fixture updates", 400),
    };
    tokio::task::LocalSet::new()
        .run_until(async move {
            let bot = Bot::new("fixture").set_api_url("https://telorite-probe.invalid".parse()?);
            // The recorder allows a single GetMe: dropping a new unpolled
            // request cannot start Fetch.
            drop(bot.get_me().send());
            // Resolve once, then inject it when routing each update.
            let me = bot.get_me().await.map_err(bot_error)?;
            let h = handler();
            let count = updates.len();
            for update in updates {
                match h.dispatch(dptree::deps![bot.clone(), me.clone(), update]).await {
                    ControlFlow::Break(Ok(())) => {}
                    ControlFlow::Break(Err(err)) => return Err(bot_error(err)),
                    ControlFlow::Continue(_) => return Response::error("Unhandled fixture", 422),
                }
            }

            // Negative wires: non-memory attachment inputs must fail before
            // Fetch. The local recorder rejects any unexpected extra call.
            for file in [InputFile::file("unused-fixture-file"), InputFile::read(&b"unpolled"[..])] {
                let err = bot.send_document(file).chat_id(ChatId(42)).await;
                if !matches!(err, Err(teloxide::RequestError::Io(error))
                    if error.kind() == std::io::ErrorKind::Unsupported)
                {
                    return Response::error("Expected unsupported attachment", 500);
                }
            }
            let receipt = crate::sqlite_probe::store_fixture_receipt(&env).await?;
            Response::from_json(&serde_json::json!({
                "bot_id": me.id.0, "dispatched": count, "sqlite_revision": receipt,
            }))
        })
        .await
}

fn bot_error(err: teloxide::RequestError) -> Error {
    Error::RustError(err.to_string())
}
