//! Exercise the real Bot API client against canonical HTTP 409 responses.

use std::{io::Write, net::TcpListener, thread, time::Duration};

use serde_json::json;
use teloxide_core::{prelude::*, ApiError, RequestError};

mod support;

#[tokio::test]
async fn classifies_polling_conflicts_without_changing_display() {
    // Official Bot API server Client.cpp @
    // 5df614c91dab8662cfbb24a501ec89949fdcfebb.
    let webhook_active = "Conflict: can't use getUpdates method while webhook is active; use \
                          deleteWebhook to delete the webhook first";
    let other_polling = "Conflict: terminated by other getUpdates request; make sure that only \
                         one bot instance is running";
    let set_webhook = "Conflict: terminated by setWebhook request";
    let unknown = "Conflict: terminated by setWebhook request (different host)";
    for (description, expected, display) in [
        (
            webhook_active,
            ApiError::CantGetUpdates,
            "can't use getUpdates method while webhook is active",
        ),
        (other_polling, ApiError::TerminatedByOtherGetUpdates, other_polling),
        (set_webhook, ApiError::TerminatedBySetWebhook, set_webhook),
        (
            unknown,
            ApiError::Unknown(unknown.to_owned()),
            "Unknown error: \"Conflict: terminated by setWebhook request (different host)\"",
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let client =
            reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
        let bot = Bot::with_client("123:offline", client).set_api_url(url);
        let fixture = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let request = support::read_http_request(&mut client);
            let request = std::str::from_utf8(&request).unwrap();
            assert!(request.to_ascii_lowercase().starts_with("post /bot123:offline/getupdates "));
            let body =
                json!({ "ok": false, "error_code": 409, "description": description }).to_string();
            write!(
                client,
                "HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });

        let RequestError::Api(error) = bot.get_updates().await.unwrap_err() else {
            panic!("expected a typed Bot API error");
        };
        fixture.join().unwrap();
        assert_eq!(error, expected);
        assert_eq!(error.to_string(), display);
    }
}
