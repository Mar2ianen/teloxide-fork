use std::time::Duration;

use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use teloxide::net::Download as _;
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
