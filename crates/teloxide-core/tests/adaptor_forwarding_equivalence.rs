//! Requester/adaptor forwarding equivalence (#381): the same logical
//! request sent through the direct bot, the erased requester, the
//! parse-mode adaptor and the cache-me adaptor must produce the same
//! wire request (method path + parameters), except for each adaptor's
//! documented intentional difference (parse-mode injection, getMe
//! caching), which is asserted explicitly rather than by comparing
//! the adaptors to each other alone: bodies are checked against
//! independent expected JSON/part contents.

#[cfg(feature = "erased")]
#[path = "support/multipart.rs"]
mod multipart;
mod support;

use std::{
    io::Write,
    net::TcpListener,
    sync::mpsc::{channel, Receiver},
    thread,
    time::Duration,
};

use serde_json::{json, Value};
use support::read_http_request;
use teloxide_core::{prelude::*, types::ChatId, Bot};

fn canned_result(path: &str) -> Value {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with("/getme") {
        json!({
            "ok": true,
            "result": {
                "id": 123, "is_bot": true, "first_name": "Local Test",
                "can_join_groups": true, "can_read_all_group_messages": false,
                "supports_inline_queries": true, "needs_inline_query_location": false,
                "can_connect_to_business": false, "supports_guest_queries": false,
                "supports_join_request_queries": false, "has_topics_enabled": false,
                "allows_users_to_create_topics": false, "has_topic_sidebar": false,
                "can_manage_bots": false, "has_main_web_app": false
            }
        })
    } else if lower.ends_with("/answercallbackquery") {
        json!({ "ok": true, "result": true })
    } else if lower.ends_with("/sendmediagroup") {
        let message = json!({
            "message_id": 9,
            "date": 1569518829,
            "chat": { "id": 7, "type": "private", "first_name": "Chat" },
            "from": { "id": 123, "is_bot": true, "first_name": "Local Test" },
            "text": "hi"
        });
        json!({ "ok": true, "result": [message.clone(), message.clone(), message.clone(), message.clone(), message] })
    } else {
        // sendMessage / sendPhoto: minimal message result.
        json!({
            "ok": true,
            "result": {
                "message_id": 9,
                "date": 1569518829,
                "chat": { "id": 7, "type": "private", "first_name": "Chat" },
                "from": { "id": 123, "is_bot": true, "first_name": "Local Test" },
                "text": "hi"
            }
        })
    }
}

/// Mock server accepting exactly `expected` requests, reporting each
/// raw request on the returned channel. `error` switches every
/// response to a Telegram 403 error envelope.
fn spawn_server(
    expected: usize,
    error: bool,
) -> (reqwest::Url, Receiver<Vec<u8>>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let (tx, rx) = channel();
    let handle = thread::spawn(move || {
        for _ in 0..expected {
            let (mut client, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(_) => return,
            };
            let request = read_http_request(&mut client);
            let path = request_path(&request).to_owned();
            let _ = tx.send(request);
            let (status, body) = if error {
                (
                    "403 Forbidden",
                    json!({
                        "ok": false,
                        "error_code": 403,
                        "description": "Forbidden: bot was blocked by the user"
                    })
                    .to_string(),
                )
            } else {
                ("200 OK", canned_result(&path).to_string())
            };
            let _ = write!(
                client,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    (url, rx, handle)
}

fn recv_request(rx: &Receiver<Vec<u8>>) -> Vec<u8> {
    rx.recv_timeout(Duration::from_secs(10)).expect("mock server must receive the request")
}

fn request_head_and_body(raw: &[u8]) -> (&str, &[u8]) {
    let end = raw.windows(4).position(|bytes| bytes == b"\r\n\r\n").expect("HTTP headers");
    (std::str::from_utf8(&raw[..end]).expect("ASCII HTTP headers"), &raw[end + 4..])
}

fn request_path(raw: &[u8]) -> &str {
    request_head_and_body(raw).0.split_whitespace().nth(1).expect("request line has a path")
}

fn request_json_body(raw: &[u8]) -> Value {
    serde_json::from_slice(request_head_and_body(raw).1).expect("JSON request body must parse")
}

fn bot_at(url: reqwest::Url) -> Bot {
    Bot::new("123:test").set_api_url(url)
}

#[tokio::test]
async fn direct_request_wire_shape() {
    let (url, rx, server) = spawn_server(1, false);
    bot_at(url).send_message("hi").chat_id(ChatId(7)).await.unwrap();
    let raw = recv_request(&rx);
    assert!(request_path(&raw).to_ascii_lowercase().ends_with("/sendmessage"));
    assert_eq!(request_json_body(&raw), json!({ "chat_id": 7, "text": "hi" }));
    server.join().unwrap();
}

#[cfg(feature = "erased")]
#[tokio::test]
async fn erased_requester_forwards_identically() {
    use teloxide_core::{requests::RequesterExt, types::Message};

    let (url, rx, server) = spawn_server(2, false);
    let bot = bot_at(url);
    let direct_message: Message = bot.send_message("hi").chat_id(ChatId(7)).await.unwrap();
    let erased_message: Message =
        RequesterExt::erase(bot.clone()).send_message("hi").chat_id(ChatId(7)).await.unwrap();
    let direct_raw = recv_request(&rx);
    let erased_raw = recv_request(&rx);
    server.join().unwrap();

    assert_eq!(request_path(&direct_raw), request_path(&erased_raw));
    assert_eq!(request_json_body(&direct_raw), request_json_body(&erased_raw));
    assert_eq!(direct_message, erased_message);
}

#[cfg(feature = "erased")]
#[tokio::test]
async fn erased_forward_message_preserves_distinct_chat_ids() {
    // Mutation-catalog pin (#377, class: wrong field identity in erased
    // forwarding): destination and source chat ids use the same type,
    // so swapping them compiles — only the exact wire values catch it.
    use teloxide_core::{
        requests::RequesterExt,
        types::{ChatId, MessageId},
    };

    let (url, rx, server) = spawn_server(2, false);
    let bot = bot_at(url);
    bot.forward_message(ChatId(7), ChatId(9), MessageId(42)).await.unwrap();
    RequesterExt::erase(bot.clone())
        .forward_message(ChatId(7), ChatId(9), MessageId(42))
        .await
        .unwrap();
    let direct_raw = recv_request(&rx);
    let erased_raw = recv_request(&rx);
    server.join().unwrap();

    let expected = json!({ "chat_id": 7, "from_chat_id": 9, "message_id": 42 });
    assert_eq!(request_json_body(&direct_raw), expected);
    assert_eq!(request_json_body(&erased_raw), expected);
    assert!(request_path(&erased_raw).to_ascii_lowercase().ends_with("/forwardmessage"));
}

#[cfg(feature = "erased")]
#[tokio::test]
async fn erased_requester_forwards_no_param_and_optionals() {
    use teloxide_core::{
        requests::RequesterExt,
        types::{CallbackQueryId, True},
    };

    let (url, rx, server) = spawn_server(6, false);
    let bot = bot_at(url);
    let erased = RequesterExt::erase(bot.clone());

    let direct_me = bot.get_me().await.unwrap();
    let erased_me = erased.get_me().await.unwrap();
    assert_eq!(direct_me.id, erased_me.id);

    let _: True = bot.answer_callback_query(CallbackQueryId("cbq".to_owned())).await.unwrap();
    let _: True = erased.answer_callback_query(CallbackQueryId("cbq".to_owned())).await.unwrap();

    let _: True = bot
        .answer_callback_query(CallbackQueryId("cbq".to_owned()))
        .text("notice")
        .show_alert(false)
        .cache_time(0)
        .send_ref()
        .await
        .unwrap();
    let _: True = erased
        .answer_callback_query(CallbackQueryId("cbq".to_owned()))
        .text("notice")
        .show_alert(false)
        .cache_time(0)
        .send_ref()
        .await
        .unwrap();
    server.join().unwrap();

    let raws: Vec<Vec<u8>> = (0..6).map(|_| recv_request(&rx)).collect();
    for (pair, method, expected) in [
        (0, "/getme", json!({})),
        (2, "/answercallbackquery", json!({ "callback_query_id": "cbq" })),
        (
            4,
            "/answercallbackquery",
            json!({
                "callback_query_id": "cbq", "text": "notice", "show_alert": false, "cache_time": 0
            }),
        ),
    ] {
        assert_eq!(request_path(&raws[pair]), request_path(&raws[pair + 1]));
        for raw in &raws[pair..=pair + 1] {
            assert!(request_path(raw).to_ascii_lowercase().ends_with(method));
            assert_eq!(request_json_body(raw), expected);
        }
    }
}

#[tokio::test]
async fn parse_mode_adaptor_only_injects_default_parse_mode() {
    let (url, rx, server) = spawn_server(2, false);
    let bot = bot_at(url);
    bot.send_message("hi").chat_id(ChatId(7)).await.unwrap();
    bot.parse_mode(teloxide_core::types::ParseMode::Html)
        .send_message("hi")
        .chat_id(ChatId(7))
        .await
        .unwrap();
    let direct_raw = recv_request(&rx);
    let adapted_raw = recv_request(&rx);
    server.join().unwrap();

    assert_eq!(request_path(&direct_raw), request_path(&adapted_raw));
    let mut expected = request_json_body(&direct_raw);
    expected.as_object_mut().unwrap().insert("parse_mode".to_owned(), json!("HTML"));
    assert_eq!(request_json_body(&adapted_raw), expected);
}

#[cfg(feature = "erased")]
#[tokio::test]
async fn erased_multipart_forwarding_preserves_parts() {
    use teloxide_core::{requests::RequesterExt, types::InputFile};

    const PHOTO: &[u8] = b"fixture\xff\x00\xfe\r\n";
    let (url, rx, server) = spawn_server(2, false);
    let bot = bot_at(url);
    let photo = || InputFile::memory(PHOTO).file_name("photo.jpg");
    bot.send_photo(photo()).chat_id(ChatId(7)).await.unwrap();
    RequesterExt::erase(bot.clone()).send_photo(photo()).chat_id(ChatId(7)).await.unwrap();
    let raws = [recv_request(&rx), recv_request(&rx)];
    server.join().unwrap();

    for raw in &raws {
        assert!(request_path(raw).to_ascii_lowercase().ends_with("/sendphoto"));
        let (head, body) = request_head_and_body(raw);
        let content_type: mime::Mime = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| {
                name.eq_ignore_ascii_case("content-type").then_some(value.trim())
            })
            .expect("Content-Type")
            .parse()
            .unwrap();
        assert_eq!(content_type.essence_str(), "multipart/form-data");
        let boundary = content_type.get_param(mime::BOUNDARY).expect("multipart boundary");
        let parts = multipart::raw_parts(body, boundary.as_str());
        assert_eq!(parts.len(), 3, "one scalar, one reference and one file part");
        let part = |name| parts.iter().find(|p| p.0 == name).expect("expected multipart part");
        assert_eq!(part("chat_id").2, b"7", "exact destination chat id");
        let file_ref = std::str::from_utf8(&part("photo").2).unwrap();
        let file_id = file_ref.strip_prefix("attach://").filter(|id| !id.is_empty()).unwrap();
        let (_, filename, bytes) = part(file_id);
        assert_eq!(filename, "photo.jpg");
        assert_eq!(bytes, PHOTO, "uploaded file must be byte-exact");
    }
}

// #137 review: all five permitted media-group types compile and
// serialize through the public Bot Requester API and through the
// erased adaptor, with identical media kinds on the wire. Items are
// built from the bare permitted types via Into<InputMediaGroupItem>,
// exercising each From impl through the public entry points (and, for
// erased, the concrete Vec<InputMediaGroupItem> signature).
#[cfg(feature = "erased")]
#[tokio::test]
async fn send_media_group_all_permitted_types_direct_and_erased() {
    use teloxide_core::{
        requests::RequesterExt,
        types::{
            ChatId, InputFile, InputMediaAudio, InputMediaDocument, InputMediaGroupItem,
            InputMediaLivePhoto, InputMediaPhoto, InputMediaVideo,
        },
    };

    fn album() -> Vec<InputMediaGroupItem> {
        vec![
            InputMediaPhoto::new(InputFile::file_id("photo-id".into())).into(),
            InputMediaLivePhoto::new(
                InputFile::file_id("live-video-id".into()),
                InputFile::file_id("live-photo-id".into()),
            )
            .into(),
            InputMediaVideo::new(InputFile::file_id("video-id".into())).into(),
            InputMediaAudio::new(InputFile::file_id("audio-id".into())).into(),
            InputMediaDocument::new(InputFile::file_id("document-id".into())).into(),
        ]
    }

    fn media_kinds(raw: &[u8]) -> Value {
        assert!(request_path(raw).to_ascii_lowercase().ends_with("/sendmediagroup"));
        let (head, body) = request_head_and_body(raw);
        let content_type: mime::Mime = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| {
                name.eq_ignore_ascii_case("content-type").then_some(value.trim())
            })
            .expect("Content-Type")
            .parse()
            .unwrap();
        assert_eq!(content_type.essence_str(), "multipart/form-data");
        let boundary = content_type.get_param(mime::BOUNDARY).expect("multipart boundary");
        let parts = multipart::raw_parts(body, boundary.as_str());
        let media_part = parts.iter().find(|p| p.0 == "media").expect("media part");
        serde_json::from_slice(&media_part.2).expect("media JSON part")
    }

    let (url, rx, server) = spawn_server(2, false);
    let bot = bot_at(url);
    let direct = bot.send_media_group(ChatId(7), album()).await.unwrap();
    let erased = RequesterExt::erase(bot.clone())
        .send_media_group(teloxide_core::types::Recipient::from(ChatId(7)), album())
        .await
        .unwrap();
    let raws = [recv_request(&rx), recv_request(&rx)];
    server.join().unwrap();

    assert_eq!(direct.len(), 5);
    assert_eq!(direct, erased);

    let medias: Vec<Value> = raws.iter().map(|raw| media_kinds(raw)).collect();
    assert_eq!(medias[0], medias[1], "direct and erased media JSON must be identical");
    let media = medias[0].as_array().unwrap();
    let kinds: Vec<&str> = media.iter().map(|entry| entry["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["photo", "live_photo", "video", "audio", "document"]);
    assert_eq!(media[0]["media"], "photo-id");
    assert_eq!(media[1]["media"], "live-video-id");
    assert_eq!(media[1]["photo"], "live-photo-id");
    assert_eq!(media[2]["media"], "video-id");
    assert_eq!(media[3]["media"], "audio-id");
    assert_eq!(media[4]["media"], "document-id");
}

#[cfg(feature = "cache_me")]
#[tokio::test]
async fn cache_me_elides_second_get_me() {
    use teloxide_core::adaptors::CacheMe;

    // Direct: two getMe calls, two wire requests.
    let (url, rx, server) = spawn_server(2, false);
    let bot = bot_at(url);
    bot.get_me().await.unwrap();
    bot.get_me().await.unwrap();
    let _ = recv_request(&rx);
    let _ = recv_request(&rx);
    server.join().unwrap();

    // CacheMe: second getMe is served from cache — one wire request.
    let (url, rx, server) = spawn_server(1, false);
    let cached = CacheMe::new(bot_at(url));
    let first = cached.get_me().await.unwrap();
    let second = cached.get_me().await.unwrap();
    assert_eq!(first.id, second.id);
    let _ = recv_request(&rx);
    assert!(
        rx.recv_timeout(Duration::from_millis(300)).is_err(),
        "cached getMe must not hit the wire again"
    );
    server.join().unwrap();
}

#[cfg(feature = "erased")]
#[tokio::test]
async fn adaptor_error_propagation_matches_direct() {
    use teloxide_core::{requests::RequesterExt, ApiError, RequestError};

    let (url, _rx, server) = spawn_server(2, true);
    let bot = bot_at(url);
    let direct = bot.send_message("hi").chat_id(ChatId(7)).await;
    let erased = RequesterExt::erase(bot).send_message("hi").chat_id(ChatId(7)).await;
    server.join().unwrap();

    for result in [direct, erased] {
        assert!(
            matches!(result, Err(RequestError::Api(ApiError::BotBlocked))),
            "expected BotBlocked, got {result:?}"
        );
    }
}
