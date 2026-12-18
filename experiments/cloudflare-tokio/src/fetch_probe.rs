use std::time::Duration;

use futures_util::TryStreamExt as _;
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use teloxide::{
    net::Download as _,
    payloads::SendPhotoSetters as _,
    requests::{Request as _, Requester as _},
    types::{ChatId, InputFile, InputMediaGroupItem, InputMediaPhoto},
};
use tokio::io::BufWriter;
use worker::{Error, Response, Result};

const DESTINATION: &str = "https://telorite-probe.invalid";
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Deserialize)]
struct Receipt {
    received: String,
}

fn request_error(error: reqwest::Error) -> Error {
    Error::RustError(error.to_string())
}

/// The .invalid host can only succeed through the local fixture. No bot token,
/// Bot API implementation, image decoding, or production endpoints are
/// involved.
pub async fn exercise() -> Result<Response> {
    let client = reqwest::Client::builder().build().map_err(request_error)?;
    let checked = client
        .post(format!("{DESTINATION}/json"))
        .timeout(TIMEOUT)
        .json(&serde_json::json!({ "chat_id": 42, "text": "é & <b>text</b>" }))
        .send()
        .await
        .map_err(request_error)?
        .error_for_status()
        .map_err(request_error)?
        .json::<Receipt>()
        .await
        .map_err(request_error)?;
    let mut receipts = vec![checked.received];

    for (field, filename) in [("document", "fixture.bin"), ("photo", "fixture.jpg")] {
        let media = Part::bytes(&b"\x00\x80\xffpayload"[..])
            .file_name(filename)
            .mime_str("application/octet-stream")
            .map_err(request_error)?;
        let form = Form::new().text("chat_id", "42").text("caption", "é").part(field, media);
        let receipt = client
            .post(format!("{DESTINATION}/{field}"))
            .timeout(TIMEOUT)
            .multipart(form)
            .send()
            .await
            .map_err(request_error)?
            .error_for_status()
            .map_err(request_error)?
            .json::<Receipt>()
            .await
            .map_err(request_error)?;
        receipts.push(receipt.received);
    }
    let bot = teloxide::Bot::with_client("fixture", client.clone()).set_api_url(
        DESTINATION
            .parse()
            .map_err(|error| Error::RustError(format!("Invalid fixture destination: {error}")))?,
    );
    let mut download = BufWriter::new(Vec::new());
    bot.download_file("document.txt", &mut download)
        .await
        .map_err(|error| Error::RustError(error.to_string()))?;
    if download.into_inner() != b"ordinary file bytes" {
        return Response::error("Successful Fetch download did not flush its writer", 500);
    }
    receipts.push("download".to_owned());

    // Exercise both method transports and both public download wrappers at a
    // custom Bot API prefix. Only its final separator is removed at the join.
    let prefixed_url = format!("{DESTINATION}/gateway//telegram/")
        .parse()
        .map_err(|error| Error::RustError(format!("Invalid fixture API prefix: {error}")))?;
    let bot = teloxide::Bot::with_client("fixture", client.clone()).set_api_url(prefixed_url);
    let me = bot.get_me().await.map_err(|error| Error::RustError(error.to_string()))?;
    if me.id.0 != 7 {
        return Response::error("Prefixed Fetch JSON method returned the wrong bot fixture", 500);
    }
    receipts.push("prefix-json".to_owned());

    let photo = bot
        .send_photo(InputFile::memory(&b"\x00\x80\xffpayload"[..]).file_name("fixture.jpg"))
        .chat_id(ChatId(42))
        .await
        .map_err(|error| Error::RustError(error.to_string()))?;
    if photo.id.0 != 73 {
        return Response::error("Prefixed Fetch multipart method returned the wrong message", 500);
    }
    receipts.push("prefix-multipart".to_owned());

    // Initialize a standalone attachment name before cloning. The two
    // occurrences share bytes but carry separate filenames, so they must
    // end up with separate form references. A third file varies the bytes.
    let first = InputFile::memory(&b"shared-photo-data"[..]).file_name("fixture-first.jpg");
    serde_json::to_value(&first).map_err(|error| Error::RustError(error.to_string()))?;
    let second = first.clone().file_name("fixture-second.jpg");
    let other = InputFile::memory(&b"other-photo-data"[..]).file_name("fixture-other.jpg");
    let request = bot.send_media_group(
        ChatId(42),
        [first, second, other].map(|file| InputMediaGroupItem::from(InputMediaPhoto::new(file))),
    );
    let borrowed = request.send_ref().await.map_err(|error| Error::RustError(error.to_string()))?;
    let owned = request.send().await.map_err(|error| Error::RustError(error.to_string()))?;
    for messages in [borrowed, owned] {
        let ids = messages.into_iter().map(|message| message.id.0).collect::<Vec<_>>();
        if ids != [74, 75, 76] {
            return Response::error("Prefixed Fetch media group returned the wrong fixtures", 500);
        }
        receipts.push("prefix-multipart-occurrences".to_owned());
    }

    let mut download = BufWriter::new(Vec::new());
    bot.download_file("writer/my photo.jpg", &mut download)
        .await
        .map_err(|error| Error::RustError(error.to_string()))?;
    if download.into_inner() != b"prefixed writer" {
        return Response::error("Prefixed Fetch download did not flush its writer", 500);
    }
    receipts.push("prefix-writer".to_owned());

    let chunks: Vec<_> = bot
        .download_file_stream("stream/my photo.jpg")
        .try_collect()
        .await
        .map_err(request_error)?;
    if chunks.into_iter().flatten().collect::<Vec<_>>() != b"prefixed stream" {
        return Response::error("Prefixed Fetch stream did not deliver its bytes", 500);
    }
    receipts.push("prefix-stream".to_owned());

    let deadline = client
        .get(format!("{DESTINATION}/controlled-timeout"))
        .timeout(Duration::from_millis(25))
        .send()
        .await;
    if !matches!(deadline, Err(error) if error.is_timeout()) {
        return Response::error("Expected a Fetch timeout", 500);
    }
    Response::from_json(&receipts)
}
