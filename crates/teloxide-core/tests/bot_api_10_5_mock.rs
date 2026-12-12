//! Offline wire-level checks: no Telegram credentials or external network
//! needed.

#[cfg(feature = "cache_me")]
use std::time::Duration;
use std::{io::Write, net::TcpListener, thread};

mod support;

use serde_json::json;
use support::read_http_request;
use teloxide_core::{
    prelude::*,
    self_check::{
        check_bot, check_delivery, BotDeliveryMode, ExpectedBotCapabilities, ExpectedBotDelivery,
    },
    types::{CallbackQueryMode, ChatId, UpdateKind, UserId},
    RequestError,
};

fn mock_response(
    status: &'static str,
    response: serde_json::Value,
) -> (reqwest::Url, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let handle = thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let request = String::from_utf8(read_http_request(&mut client)).unwrap();
        let response = response.to_string();
        write!(
            client,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{}",
            response.len(),
            response
        )
        .unwrap();
        request
    });
    (url, handle)
}

#[tokio::test]
async fn self_check_uses_a_read_only_get_me_request() {
    let (url, handler) = mock_response(
        "200 OK",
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
        }),
    );
    let bot = Bot::new("123:offline").set_api_url(url);
    let expected = ExpectedBotCapabilities {
        id: Some(UserId(123)),
        supports_inline_queries: Some(true),
        can_read_all_group_messages: Some(true),
        ..ExpectedBotCapabilities::default()
    };
    let report = check_bot(&bot, &expected).await.unwrap();
    assert_eq!(report.issues.len(), 1);
    assert_eq!(report.info.user.username, None);

    let request = handler.join().unwrap();
    assert!(request.to_ascii_lowercase().starts_with("post /bot123:offline/getme http/1.1"));
    assert!(!request.to_ascii_lowercase().contains("setmysettings"));
}

#[tokio::test]
async fn get_chat_decodes_inherited_and_explicit_permissions() {
    let chat_id = ChatId(-1001234567890);
    let (url, handler) = mock_response(
        "200 OK",
        json!({
            "ok": true,
            "result": {
                "id": chat_id.0, "type": "supergroup", "title": "Local Test",
                "max_reaction_count": 0,
                "accepted_gift_types": {
                    "unlimited_gifts": false, "limited_gifts": false,
                    "unique_gifts": false, "premium_subscription": false
                },
                "permissions": {
                    "can_send_messages": true, "can_pin_messages": true, "can_edit_tag": false
                }
            }
        }),
    );
    let chat = Bot::new("123:offline").set_api_url(url).get_chat(chat_id).await.unwrap();
    let permissions = chat.permissions().unwrap();
    assert!(permissions.can_manage_topics());
    assert!(permissions.can_react_to_messages());
    assert!(!permissions.can_edit_tag());

    let request = handler.join().unwrap();
    let (headers, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(headers.to_ascii_lowercase().starts_with("post /bot123:offline/getchat http/1.1"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(body).unwrap(),
        json!({"chat_id": chat_id.0})
    );
}

#[tokio::test]
async fn long_polling_decodes_internal_channel_bot_update() {
    let (url, handler) = mock_response(
        "200 OK",
        json!({
            "ok": true,
            "result": [{
                "update_id": 88,
                "channel_post": {
                    "message_id": 1, "date": 0,
                    "chat": {"id": -1001234567890_i64, "type": "channel", "title": "Channel"},
                    "from": {
                        "id": 136817688, "is_bot": true,
                        "first_name": "Channel", "username": "Channel_Bot"
                    },
                    "sender_chat": {
                        "id": -1001234567890_i64, "type": "channel", "title": "Channel"
                    },
                    "text": "A channel post"
                }
            }]
        }),
    );
    let bot = Bot::new("123:offline").set_api_url(url);
    let updates = bot.get_updates().await.unwrap();
    assert_eq!(updates.len(), 1);
    let UpdateKind::ChannelPost(message) = &updates[0].kind else {
        panic!("channel post was not decoded");
    };
    assert!(message.from.as_ref().unwrap().is_channel());
    assert_ne!(message.sender_chat.as_ref().unwrap().id.0, 136817688);
    assert!(handler.join().unwrap().to_ascii_lowercase().contains("/getupdates"));
}

#[tokio::test]
async fn long_polling_rejects_marker_shaped_update_id() {
    let (url, handler) = mock_response(
        "200 OK",
        json!({
            "ok": true,
            "result": [{
                "update_id": {"$serde_json::private::Number": "42"},
                "future_update": {}
            }]
        }),
    );
    let bot = Bot::new("123:offline").set_api_url(url);
    assert!(matches!(bot.get_updates().await, Err(RequestError::InvalidJson { .. })));
    assert!(handler.join().unwrap().to_ascii_lowercase().contains("/getupdates"));
}

#[tokio::test]
async fn rate_limit_is_not_silently_treated_as_success() {
    let (url, handler) = mock_response(
        "429 Too Many Requests",
        json!({
            "ok": false, "error_code": 429,
            "description": "Too Many Requests: retry after 2",
            "parameters": {"retry_after": 2}
        }),
    );
    let bot = Bot::new("123:offline").set_api_url(url);
    let result = bot.set_my_settings().callback_query_mode(CallbackQueryMode::Auto).await;
    assert!(result.is_err());
    assert!(handler.join().unwrap().to_ascii_lowercase().contains("/setmysettings"));
}

#[tokio::test]
async fn delivery_self_check_distinguishes_polling_from_webhook() {
    let (url, handler) = mock_response(
        "200 OK",
        json!({
            "ok": true,
            "result": {
                "url": "",
                "has_custom_certificate": false,
                "pending_update_count": 8
            }
        }),
    );
    let bot = Bot::new("123:offline").set_api_url(url);
    let expected = ExpectedBotDelivery {
        mode: Some(Box::new(BotDeliveryMode::Polling)),
        max_pending_updates: Some(4),
    };
    let report = check_delivery(&bot, &expected).await.unwrap();
    assert_eq!(report.issues.len(), 1);
    assert!(report.info.url.is_none());
    assert!(handler.join().unwrap().to_ascii_lowercase().contains("/getwebhookinfo"));
}

#[test]
fn telegram_internal_sender_identifiers_are_disjoint() {
    use teloxide_core::types::{User, UserId};

    let telegram: User = serde_json::from_value(json!({
        "id": 777000,
        "is_bot": false,
        "first_name": "Telegram"
    }))
    .unwrap();
    assert!(telegram.is_telegram());
    assert!(!telegram.is_channel());
    assert!(!telegram.is_anonymous());

    assert!(UserId(136817688).is_channel());
    assert!(UserId(1087968824).is_anonymous());
    assert!(!UserId(777000).is_channel());
}

#[cfg(feature = "cache_me")]
#[tokio::test]
async fn cache_me_invalidates_all_clones_after_successful_settings_update() {
    use teloxide_core::adaptors::CacheMe;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let server = thread::spawn(move || {
        let mut calls = Vec::new();
        let mut me_fetches = 0;
        let mut settings_calls = 0;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while calls.len() < 8 && std::time::Instant::now() < deadline {
            let (mut client, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                }
                Err(error) => panic!("accept: {error}"),
            };
            let request =
                String::from_utf8(read_http_request(&mut client)).unwrap().to_ascii_lowercase();
            let (status, body) = if request.contains("/getme ") {
                me_fetches += 1;
                (
                    "200 OK",
                    json!({
                        "ok": true,
                        "result": {
                            "id": 123,
                            "is_bot": true,
                            "first_name": format!("generation-{me_fetches}"),
                            "can_join_groups": false,
                            "can_read_all_group_messages": false,
                            "supports_inline_queries": false,
                            "needs_inline_query_location": false,
                            "can_connect_to_business": false,
                            "supports_guest_queries": false,
                            "supports_join_request_queries": false,
                            "has_topics_enabled": false,
                            "allows_users_to_create_topics": false,
                            "has_topic_sidebar": false,
                            "can_manage_bots": false,
                            "has_main_web_app": false
                        }
                    }),
                )
            } else if request.contains("/setmysettings ") {
                settings_calls += 1;
                if settings_calls == 1 {
                    (
                        "429 Too Many Requests",
                        json!({
                            "ok": false,
                            "error_code": 429,
                            "description": "Too Many Requests: retry after 1",
                            "parameters": {"retry_after": 1}
                        }),
                    )
                } else {
                    ("200 OK", json!({"ok": true, "result": true}))
                }
            } else if request.contains("/setmyname ") {
                ("200 OK", json!({"ok": true, "result": true}))
            } else {
                panic!("unexpected mock API request: {request}");
            };
            let response = body.to_string();
            write!(
                client,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{}",
                response.len(),
                response
            )
            .unwrap();
            calls.push(request);
        }
        calls
    });

    let bot = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let cloned = bot.clone();

    let first = bot.get_me().await.unwrap();
    assert_eq!(first.user.first_name, "generation-1");
    assert_eq!(cloned.get_me().await.unwrap().user.first_name, "generation-1");

    // Constructing or dropping a lazy request never changes the cache.
    drop(bot.set_my_settings());
    assert_eq!(bot.get_me().await.unwrap().user.first_name, "generation-1");

    // The adaptor cannot classify an arbitrary `Requester::Err`, so an API
    // error is treated as potentially applied and invalidates the cache.
    assert!(cloned.set_my_settings().await.is_err());
    assert_eq!(bot.get_me().await.unwrap().user.first_name, "generation-2");

    // A successful settings update invalidates the entire clone family.
    cloned.set_my_settings().await.unwrap();
    assert_eq!(bot.get_me().await.unwrap().user.first_name, "generation-3");
    assert_eq!(cloned.get_me().await.unwrap().user.first_name, "generation-3");

    // setMyName also changes getMe data, so it needs the same invalidation.
    cloned.set_my_name().await.unwrap();
    assert_eq!(bot.get_me().await.unwrap().user.first_name, "generation-4");

    // clear() is shared, not a clone-local Arc::make_mut operation.
    assert!(cloned.clear().is_some());
    assert_eq!(bot.get_me().await.unwrap().user.first_name, "generation-5");

    let calls = server.join().unwrap();
    assert_eq!(calls.len(), 8);
    assert_eq!(calls.iter().filter(|request| request.contains("/getme ")).count(), 5);
    assert_eq!(calls.iter().filter(|request| request.contains("/setmysettings ")).count(), 2);
    assert_eq!(calls.iter().filter(|request| request.contains("/setmyname ")).count(), 1);
}

#[tokio::test]
async fn get_file_and_upload_sticker_file_decode_optional_paths() {
    use teloxide_core::types::{FileId, InputFile, StickerFormat};

    for (method, path) in
        [("getfile", None), ("getfile", Some("documents/report.txt")), ("uploadstickerfile", None)]
    {
        let mut result = json!({"file_id": "file", "file_unique_id": "unique", "file_size": 42});
        if let Some(path) = path {
            result["file_path"] = json!(path);
        }
        let (url, handler) = mock_response("200 OK", json!({"ok": true, "result": result}));
        let bot = Bot::new("123:offline").set_api_url(url);
        let file = if method == "getfile" {
            bot.get_file(FileId("file".to_owned())).await.unwrap()
        } else {
            bot.upload_sticker_file(UserId(1), InputFile::memory("offline"), StickerFormat::Static)
                .await
                .unwrap()
        };
        assert_eq!(file.path.as_deref(), path);
        assert!(handler
            .join()
            .unwrap()
            .to_ascii_lowercase()
            .starts_with(&format!("post /bot123:offline/{method} http/1.1")));
    }
}
