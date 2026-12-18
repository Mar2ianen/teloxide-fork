//! Exercise both real Bot API error decoders against ordinary HTTP 409
//! responses.

use std::{
    io::{self, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use serde_json::json;
use teloxide_core::{prelude::*, ApiError, RequestError};

mod support;

const LEGACY_WEBHOOK_ACTIVE: &str = "can't use getUpdates method while webhook is active";
const WEBHOOK_ACTIVE: &str = "Conflict: can't use getUpdates method while webhook is active; use \
                              deleteWebhook to delete the webhook first";
const OTHER_POLLER: &str = "Conflict: terminated by other getUpdates request; make sure that only \
                            one bot instance is running";
const SET_WEBHOOK: &str = "Conflict: terminated by setWebhook request";

#[derive(Clone, Copy)]
enum Outcome {
    ActiveWebhook,
    OtherPoller,
    SetWebhook,
    Unknown,
}

// Canonical descriptions are from the pinned Bot API server Client.cpp
// (5df614c91dab8662cfbb24a501ec89949fdcfebb); the short form predates the
// prefix.
const CASES: [(&str, Outcome); 9] = [
    (LEGACY_WEBHOOK_ACTIVE, Outcome::ActiveWebhook),
    (WEBHOOK_ACTIVE, Outcome::ActiveWebhook),
    (OTHER_POLLER, Outcome::OtherPoller),
    (SET_WEBHOOK, Outcome::SetWebhook),
    ("Conflict: terminated by other setWebhook", Outcome::Unknown),
    ("Conflict: another request is in progress", Outcome::Unknown),
    ("Conflict: terminated by setWebhook request (different host)", Outcome::Unknown),
    ("Conflict: terminated by other getUpdates request", Outcome::Unknown),
    ("Conflict: can't use getUpdates method while webhook is active", Outcome::Unknown),
];

#[derive(Clone, Copy, Debug)]
enum RequestPath {
    Ordinary,
    Polling,
}

impl RequestPath {
    fn method(self) -> &'static str {
        match self {
            Self::Ordinary => "getme",
            Self::Polling => "getupdates",
        }
    }

    async fn error(self, bot: &Bot) -> RequestError {
        match self {
            Self::Ordinary => bot.get_me().await.unwrap_err(),
            Self::Polling => bot.get_updates().await.unwrap_err(),
        }
    }
}

async fn check_conflict_matrix(path: RequestPath) {
    const TIMEOUT: Duration = Duration::from_secs(5);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    listener.set_nonblocking(true).unwrap();
    let fixture = thread::spawn(move || {
        for (description, _) in CASES {
            let deadline = Instant::now() + TIMEOUT;
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("accepting {path:?} request: {error}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(TIMEOUT)).unwrap();
            socket.set_write_timeout(Some(TIMEOUT)).unwrap();

            let request = support::read_http_request(&mut socket);
            let request = std::str::from_utf8(&request).unwrap();
            assert!(request
                .to_ascii_lowercase()
                .starts_with(&format!("post /bot123:offline/{} ", path.method())));
            let body =
                json!({ "ok": false, "error_code": 409, "description": description }).to_string();
            write!(
                socket,
                "HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });

    let client = reqwest::Client::builder().no_proxy().timeout(TIMEOUT).build().unwrap();
    let bot = Bot::with_client("123:offline", client).set_api_url(url);
    for (description, outcome) in CASES {
        let (expected, display) = match outcome {
            Outcome::ActiveWebhook => (ApiError::CantGetUpdates, LEGACY_WEBHOOK_ACTIVE.to_owned()),
            Outcome::OtherPoller => (ApiError::TerminatedByOtherGetUpdates, description.to_owned()),
            Outcome::SetWebhook => (ApiError::TerminatedBySetWebhook, description.to_owned()),
            Outcome::Unknown => (
                ApiError::Unknown(description.to_owned()),
                format!("Unknown error: {description:?}"),
            ),
        };
        let RequestError::Api(error) = path.error(&bot).await else {
            panic!("expected typed Bot API error on {path:?} for {description:?}");
        };
        assert_eq!(error, expected, "{path:?}: {description}");
        assert_eq!(error.to_string(), display, "{path:?}: {description}");
    }
    fixture.join().unwrap();
}

#[tokio::test]
async fn ordinary_api_request_classifies_exact_conflict_envelopes() {
    check_conflict_matrix(RequestPath::Ordinary).await;
}

#[tokio::test]
async fn get_updates_classifies_exact_conflict_envelopes() {
    check_conflict_matrix(RequestPath::Polling).await;
}
