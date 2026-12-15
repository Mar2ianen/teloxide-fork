// SPDX-License-Identifier: MIT
//! Acceptance pins for the IR-source switch: either-or payload splits
//! and literal return types, checked at three levels — payload wire
//! JSON, compile-time `Payload::Output` binding (a generator mutation
//! `True -> bool` must break compilation here), and real mock
//! transport (endpoint, request JSON, response decoding).

use std::{io::Write, net::TcpListener, thread};

use serde_json::{json, Value};
use teloxide_core::{
    payloads::*,
    prelude::*,
    requests::{Payload, Request},
    types::{ChatId, GameHighScore, Message, MessageId, TargetMessage, True, UserId},
    RequestError,
};

fn mock_ok(response: Value) -> (reqwest::Url, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let handle = thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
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
    stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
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

// Compile-time Output bindings: mutating a payload's declared return
// type (e.g. True -> bool in the generator) must fail here.
fn assert_true_output<P: Payload<Output = True>>() {}
fn assert_message_output<P: Payload<Output = Message>>() {}
fn assert_scores_output<P: Payload<Output = Vec<GameHighScore>>>() {}

#[test]
fn payload_output_types_are_bound() {
    assert_true_output::<SetMySettings>();
    assert_true_output::<EditMessageTextInline>();
    assert_true_output::<EditMessageCaptionInline>();
    assert_message_output::<EditMessageText>();
    assert_message_output::<EditMessageCaption>();
    assert_scores_output::<GetGameHighScores>();

    type SetMySettingsOutput = <SetMySettings as Payload>::Output;
    let decoded: SetMySettingsOutput = serde_json::from_str("true").unwrap();
    assert_eq!(decoded, True);
    assert!(serde_json::from_str::<SetMySettingsOutput>("false").is_err());
}

#[test]
fn edit_message_text_chat_and_inline_wire_shapes() {
    let chat = EditMessageText::new(ChatId(7), MessageId(9), "hi");
    assert_eq!(EditMessageText::NAME, "EditMessageText");
    assert_eq!(
        serde_json::to_value(&chat).unwrap(),
        json!({"chat_id": 7, "message_id": 9, "text": "hi"})
    );

    let inline = EditMessageTextInline::new("inline", "hi");
    assert_eq!(EditMessageTextInline::NAME, "EditMessageTextInline");
    let wire = serde_json::to_value(&inline).unwrap();
    assert_eq!(wire, json!({"inline_message_id": "inline", "text": "hi"}));
    assert!(wire.get("chat_id").is_none() && wire.get("message_id").is_none());
}

#[test]
fn edit_message_caption_chat_and_inline_wire_shapes() {
    let mut chat = EditMessageCaption::new(ChatId(7), MessageId(9));
    chat.caption = Some("cap".into());
    assert_eq!(
        serde_json::to_value(&chat).unwrap(),
        json!({"chat_id": 7, "message_id": 9, "caption": "cap"})
    );

    let mut inline = EditMessageCaptionInline::new("inline");
    inline.caption = Some("cap".into());
    let wire = serde_json::to_value(&inline).unwrap();
    assert_eq!(wire, json!({"inline_message_id": "inline", "caption": "cap"}));
    assert!(wire.get("chat_id").is_none() && wire.get("message_id").is_none());
}

#[test]
fn get_game_high_scores_common_and_inline_wire_shapes() {
    let common = GetGameHighScores::new(
        UserId(42),
        TargetMessage::Common { chat_id: ChatId(7).into(), message_id: MessageId(9) },
    );
    assert_eq!(
        serde_json::to_value(&common).unwrap(),
        json!({"user_id": 42, "chat_id": 7, "message_id": 9})
    );

    let inline = GetGameHighScores::new(
        UserId(42),
        TargetMessage::Inline { inline_message_id: "inline".into() },
    );
    let wire = serde_json::to_value(&inline).unwrap();
    assert_eq!(wire, json!({"user_id": 42, "inline_message_id": "inline"}));
    assert!(wire.get("chat_id").is_none() && wire.get("message_id").is_none());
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
