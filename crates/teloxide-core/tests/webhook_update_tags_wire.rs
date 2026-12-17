mod support;

use std::{io::Write, net::TcpListener, thread, time::Duration};

use serde_json::{json, Value};
use teloxide_core::{prelude::*, types::AllowedUpdate};

#[tokio::test]
async fn reported_tags_do_not_leak_into_webhook_or_polling_request_allowlists() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        for (method, result) in [
            (
                "getwebhookinfo",
                json!({
                    "url": "http://127.0.0.1:8080/telegram",
                    "max_connections": 100_000,
                    "has_custom_certificate": false,
                    "pending_update_count": 0,
                    "allowed_updates": ["message", "future_update", "guest_message"],
                }),
            ),
            ("setwebhook", json!(true)),
            ("getupdates", json!([])),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            let received = support::read_http_request(&mut stream);
            let split = received.windows(4).position(|bytes| bytes == b"\r\n\r\n").unwrap() + 4;
            let headers = std::str::from_utf8(&received[..split]).unwrap();
            assert!(headers
                .lines()
                .next()
                .unwrap()
                .to_ascii_lowercase()
                .contains(&format!("/{method} ")));

            let content_type = || {
                headers
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
                    .unwrap()
                    .1
                    .trim()
            };
            let allowed = match method {
                "setwebhook" => {
                    let boundary =
                        content_type().strip_prefix("multipart/form-data; boundary=").unwrap();
                    let body = std::str::from_utf8(&received[split..]).unwrap();
                    let marker = format!("--{boundary}");
                    let mut fields = body.split(&marker).filter_map(|part| {
                        let (headers, value) = part.split_once("\r\n\r\n")?;
                        headers
                            .lines()
                            .any(|line| line.contains("name=\"allowed_updates\""))
                            .then(|| serde_json::from_str::<Value>(value.trim()).unwrap())
                    });
                    let allowed = fields.next().expect("allowed_updates part");
                    assert!(fields.next().is_none(), "multiple allowed_updates parts");
                    Some(allowed)
                }
                "getupdates" => {
                    let body: Value = serde_json::from_slice(&received[split..]).unwrap();
                    Some(body["allowed_updates"].clone())
                }
                _ => None,
            };
            if let Some(allowed) = allowed {
                assert_eq!(
                    allowed,
                    json!(["message", "guest_message"]),
                    "{method} must only send the explicitly selected known tags",
                );
            }
            let body = json!({"ok": true, "result": result}).to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });

    let client =
        reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
    let bot = Bot::with_client("123:test", client).set_api_url(endpoint.parse().unwrap());
    let info = bot.get_webhook_info().await.unwrap();
    // Local servers can report limits above the typed setWebhook input.
    assert_eq!(info.max_connections, Some(100_000));
    let tags = info.allowed_updates.unwrap();
    assert_eq!(tags[1].as_str(), "future_update");
    assert_eq!(tags[1].known(), None);
    assert!(serde_json::from_str::<AllowedUpdate>(r#""future_update""#).is_err());
    let known: Vec<_> = tags.iter().filter_map(|tag| tag.known()).collect();
    assert_eq!(known, [AllowedUpdate::Message, AllowedUpdate::GuestMessage],);
    bot.set_webhook("https://example.test/telegram".parse().unwrap())
        .allowed_updates(known.clone())
        .await
        .unwrap();
    bot.get_updates().allowed_updates(known).await.unwrap();
    server.join().unwrap();
}
