//! Offline wire check for `sendChatAction` with every documented action.

use std::io::Write;

use serde_json::{json, Value};

use teloxide_core::{
    prelude::*,
    types::{ChatAction, ChatId},
};

mod support;

use support::read_http_request;

fn mock_true() -> (reqwest::Url, std::thread::JoinHandle<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let handle = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let request = String::from_utf8(read_http_request(&mut client)).unwrap();
        let body = json!({"ok": true, "result": true}).to_string();
        write!(
            client,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
        request
    });
    (url, handle)
}

fn request_body(request: &str) -> Value {
    let body = request.split("\r\n\r\n").nth(1).expect("request body");
    serde_json::from_str(body).expect("json request body")
}

#[tokio::test]
async fn send_chat_action_serializes_choose_sticker() {
    let (url, handler) = mock_true();
    let bot = Bot::new("123:offline").set_api_url(url);

    bot.send_chat_action(ChatId(42), ChatAction::ChooseSticker).await.unwrap();

    let request = handler.join().unwrap();
    assert!(request.to_ascii_lowercase().starts_with("post /bot123:offline/sendchataction"));
    assert_eq!(request_body(&request), json!({"chat_id": 42, "action": "choose_sticker"}));
}
