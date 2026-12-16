// SPDX-License-Identifier: MIT
//! Check generated request shapes at the HTTP boundary without contacting
//! Telegram. Split payloads must use the same endpoint, different target
//! fields, and the correct response binding.

use std::{
    io::Write,
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use serde_json::{json, Value};
use teloxide_core::{
    prelude::*,
    requests::Request,
    types::{
        ChatId, InlineQueryId, InlineQueryResult, InlineQueryResultArticle, InputMessageContent,
        InputMessageContentInvoice, LabeledPrice, MessageId, ParseMode, TargetMessage, True,
        UserId,
    },
    RequestError,
};

const TIMEOUT: Duration = Duration::from_secs(10);

fn mock_ok(response: Value) -> (reqwest::Url, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let handle = thread::spawn(move || {
        let until = Instant::now() + TIMEOUT;
        let mut client = loop {
            match listener.accept() {
                Ok((client, _)) => break client,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < until, "no request to the loopback mock");
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("loopback accept failed: {error}"),
            }
        };
        client.set_nonblocking(false).unwrap();
        client.set_write_timeout(Some(TIMEOUT)).unwrap();
        let request = String::from_utf8(read_request(&mut client)).unwrap();
        let response = response.to_string();
        write!(
            client,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{}",
            response.len(),
            response
        )
        .unwrap();
        request
    });
    (url, handle)
}

fn read_request(stream: &mut std::net::TcpStream) -> Vec<u8> {
    use std::io::Read;
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut request = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let size = stream.read(&mut buffer).unwrap();
        assert!(size > 0);
        request.extend_from_slice(&buffer[..size]);
        if let Some(end) = request.windows(4).position(|x| x == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
            if let Some(length) = headers.lines().find_map(|line| {
                line.strip_prefix("content-length:").and_then(|s| s.trim().parse::<usize>().ok())
            }) {
                if request.len() >= end + 4 + length {
                    break;
                }
            }
        }
    }
    request
}

async fn capture_ok<R>(response: Value, build: impl FnOnce(Bot) -> R) -> (R::Output, String)
where
    R: Request<Err = RequestError>,
{
    let (url, handler) = mock_ok(response);
    let bot = Bot::new("123:test").set_api_url(url);
    let result = build(bot).send().await;
    let request = handler.join().unwrap();
    (result, request)
}

fn assert_endpoint(request: &str, endpoint: &str, body: Value) {
    let (headers, payload) = request.split_once("\r\n\r\n").unwrap();
    assert!(
        headers.to_ascii_lowercase().starts_with(&format!(
            "post /bot123:test/{endpoint} http/1.1",
            endpoint = endpoint.to_ascii_lowercase()
        )),
        "headers: {headers}"
    );
    let parsed: Value = serde_json::from_str(payload).unwrap_or_else(|e| {
        panic!("request body is not JSON ({e}): {}", &payload[..payload.len().min(300)])
    });
    assert_eq!(parsed, body);
}
fn message_json() -> Value {
    json!({
        "message_id": 9,
        "date": 1700000000,
        "chat": {"id": 7, "type": "private"}
    })
}

#[tokio::test]
async fn edit_message_text_chat_and_inline_over_mock_transport() {
    let (result, request) = capture_ok(json!({"ok": true, "result": message_json()}), |bot| {
        bot.edit_message_text(ChatId(7), MessageId(9), "hi")
    })
    .await;
    let message = result.expect("chat edit decodes Message");
    assert_eq!(message.id, MessageId(9));
    // EditMessageText is a multipart payload (rich_message slot):
    // even a plain text edit goes out as multipart/form-data with
    // the chat pair as form fields and no inline_message_id part.
    let (headers, payload) = request.split_once("\r\n\r\n").unwrap();
    assert!(
        headers.to_ascii_lowercase().starts_with("post /bot123:test/editmessagetext http/1.1"),
        "headers: {headers}"
    );
    assert!(
        headers.to_ascii_lowercase().contains("content-type: multipart/form-data"),
        "headers: {headers}"
    );
    for part in
        ["name=\"chat_id\"\r\n\r\n7", "name=\"message_id\"\r\n\r\n9", "name=\"text\"\r\n\r\nhi"]
    {
        assert!(payload.contains(part), "missing part {part:?} in:\n{payload}");
    }
    assert!(!payload.contains("inline_message_id"), "unexpected inline part:\n{payload}");

    let (result, request) = capture_ok(json!({"ok": true, "result": true}), |bot| {
        bot.edit_message_text_inline("inline", "hi")
    })
    .await;
    assert_eq!(result.expect("inline edit decodes True"), True);
    assert_endpoint(
        &request,
        "editMessageText",
        json!({"inline_message_id": "inline", "text": "hi"}),
    );
}

#[tokio::test]
async fn edit_message_caption_chat_and_inline_over_mock_transport() {
    let (result, request) = capture_ok(json!({"ok": true, "result": message_json()}), |bot| {
        bot.edit_message_caption(ChatId(7), MessageId(9)).caption("cap")
    })
    .await;
    let message = result.expect("chat caption edit decodes Message");
    assert_eq!(message.id, MessageId(9));
    assert_endpoint(
        &request,
        "editMessageCaption",
        json!({"chat_id": 7, "message_id": 9, "caption": "cap"}),
    );

    let (result, request) = capture_ok(json!({"ok": true, "result": true}), |bot| {
        bot.edit_message_caption_inline("inline").caption("cap")
    })
    .await;
    assert_eq!(result.expect("inline caption edit decodes True"), True);
    assert_endpoint(
        &request,
        "editMessageCaption",
        json!({"inline_message_id": "inline", "caption": "cap"}),
    );
}

#[tokio::test]
async fn get_game_high_scores_over_mock_transport() {
    let scores = json!([{
        "position": 1,
        "user": {"id": 42, "is_bot": false, "first_name": "A"},
        "score": 100
    }]);
    let (result, request) = capture_ok(json!({"ok": true, "result": scores.clone()}), |bot| {
        bot.get_game_high_scores(
            UserId(42),
            TargetMessage::Common { chat_id: ChatId(7).into(), message_id: MessageId(9) },
        )
    })
    .await;
    let decoded = result.expect("scores decode");
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].position, 1);
    assert_eq!(decoded[0].score, 100);
    assert_endpoint(
        &request,
        "getGameHighScores",
        json!({"user_id": 42, "chat_id": 7, "message_id": 9}),
    );

    let (result, request) = capture_ok(json!({"ok": true, "result": scores}), |bot| {
        bot.get_game_high_scores(
            UserId(42),
            TargetMessage::Inline { inline_message_id: "inline".into() },
        )
    })
    .await;
    assert_eq!(result.expect("inline scores decode").len(), 1);
    assert_endpoint(
        &request,
        "getGameHighScores",
        json!({"user_id": 42, "inline_message_id": "inline"}),
    );
}

#[tokio::test]
async fn set_my_settings_true_literal_over_mock_transport() {
    let (result, request) = capture_ok(json!({"ok": true, "result": true}), |bot| {
        bot.set_my_settings().supports_inline_queries(true)
    })
    .await;
    assert_eq!(result.expect("setMySettings decodes True"), True);
    assert_endpoint(&request, "setMySettings", json!({"supports_inline_queries": true}));

    // A `false` result must be rejected at decode: Output is the
    // True literal, not bool.
    let (result, _) = capture_ok(json!({"ok": true, "result": false}), |bot| {
        bot.set_my_settings().supports_inline_queries(true)
    })
    .await;
    // The failure is a JSON decode error (`True` visitor rejects
    // `false`), not a transport/API error envelope.
    assert!(
        matches!(result, Err(RequestError::InvalidJson { .. })),
        "false must fail True decoding as InvalidJson: {result:?}"
    );
}

#[tokio::test]
async fn invoice_tip_fields_keep_their_wire_shape_through_requester() {
    // Loopback only: these values probe the Rust wire representation, not
    // currency/provider limits or hosted Telegram acceptance.
    let max = u32::MAX;
    let tips = [1_u32, 145, max];
    let price = || [LabeledPrice::new("Product", 10_000)];

    let (result, wire) = capture_ok(json!({"ok": true, "result": message_json()}), |bot| {
        bot.parse_mode(ParseMode::Html)
            .send_invoice(ChatId(7), "Product", "Description", "receipt", "RUB", price())
            .max_tip_amount(max)
            .suggested_tip_amounts(tips)
    })
    .await;
    assert_eq!(result.unwrap().id, MessageId(9));
    assert_endpoint(
        &wire,
        "sendInvoice",
        json!({
            "chat_id": 7, "title": "Product", "description": "Description", "payload": "receipt",
            "currency": "RUB", "prices": [{"label": "Product", "amount": 10_000}],
            "max_tip_amount": max, "suggested_tip_amounts": tips,
        }),
    );

    let mut link_body = json!({
        "title": "Product", "description": "Description", "payload": "receipt",
        "currency": "RUB", "prices": [{"label": "Product", "amount": 10_000}]
    });
    let fake_link = "https://example.invalid/invoice";
    let (result, wire) = capture_ok(json!({"ok": true, "result": fake_link}), |bot| {
        bot.create_invoice_link("Product", "Description", "receipt", "RUB", price())
    })
    .await;
    assert_eq!(result.unwrap().as_str(), fake_link);
    assert_endpoint(&wire, "createInvoiceLink", link_body.clone());

    let (result, wire) = capture_ok(json!({"ok": true, "result": fake_link}), |bot| {
        bot.parse_mode(ParseMode::Html)
            .create_invoice_link("Product", "Description", "receipt", "RUB", price())
            .max_tip_amount(max)
            .suggested_tip_amounts(tips)
    })
    .await;
    assert_eq!(result.unwrap().as_str(), fake_link);
    link_body["max_tip_amount"] = json!(max);
    link_body["suggested_tip_amounts"] = json!(tips);
    assert_endpoint(&wire, "createInvoiceLink", link_body.clone());

    let invoice = InputMessageContentInvoice::new::<_, _, _, String, _, _>(
        "Product",
        "Description",
        "receipt",
        "RUB",
        price(),
    )
    .max_tip_amount(max)
    .suggested_tip_amounts(tips);
    let inline_result: InlineQueryResult =
        InlineQueryResultArticle::new("invoice", "Product", InputMessageContent::Invoice(invoice))
            .into();
    let (result, wire) = capture_ok(json!({"ok": true, "result": true}), |bot| {
        bot.parse_mode(ParseMode::Html)
            .answer_inline_query(InlineQueryId("offline".into()), [inline_result])
    })
    .await;
    assert_eq!(result.unwrap(), True);
    let (headers, body) = wire.split_once("\r\n\r\n").unwrap();
    assert!(headers
        .to_ascii_lowercase()
        .starts_with("post /bot123:test/answerinlinequery http/1.1"));
    assert!(headers.to_ascii_lowercase().contains("content-type: multipart/form-data"));
    let results_part = body
        .split("\r\n--")
        .find(|part| part.contains("name=\"results\"\r\n"))
        .expect("multipart request contains the results field");
    let (_, value) = results_part.split_once("\r\n\r\n").unwrap();
    let value: Value = serde_json::from_str(value).unwrap();
    assert_eq!(value[0]["input_message_content"], link_body);
}
