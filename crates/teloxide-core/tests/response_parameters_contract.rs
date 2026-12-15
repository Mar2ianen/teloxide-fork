mod support;

use std::{
    io::Write,
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use teloxide_core::{
    prelude::*,
    types::{ChatId, Seconds},
    ApiError, RequestError,
};

const CASES: [(&str, Expected); 3] = [
    (r#"{"future":1e400}"#, Expected::Api),
    (r#"{"retry_after":30,"future":{"number":1e400}}"#, Expected::Retry(30)),
    (r#"{"retry_after":1e400,"migrate_to_chat_id":777}"#, Expected::Migrate(777)),
];

#[derive(Clone, Copy, Debug)]
enum Expected {
    Api,
    Retry(u32),
    Migrate(i64),
}

impl Expected {
    fn check<T: std::fmt::Debug>(self, result: Result<T, RequestError>) {
        match (self, result) {
            (Self::Api, Err(RequestError::Api(ApiError::BotBlocked))) => {}
            (Self::Retry(expected), Err(RequestError::RetryAfter(actual))) => {
                assert_eq!(actual, Seconds::from_seconds(expected));
            }
            (Self::Migrate(expected), Err(RequestError::MigrateToChatId(actual))) => {
                assert_eq!(actual, ChatId(expected));
            }
            (expected, actual) => panic!("expected {expected:?}, got {actual:?}"),
        }
    }
}

#[tokio::test]
async fn api_parameters_keep_error_class_on_public_request_paths() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let api_url = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let worker = thread::spawn(move || {
        for (parameters, _) in CASES {
            for method in ["GetMe", "GetUpdates"] {
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(err)
                            if err.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(err) => panic!("accepting {method}: {err}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                let request = support::read_http_request(&mut stream);
                let first_line = request.split(|byte| *byte == b'\n').next().unwrap();
                let first_line = std::str::from_utf8(first_line).unwrap().to_ascii_lowercase();
                assert!(first_line.contains(&format!("/{} ", method.to_ascii_lowercase())));
                let body = format!(
                    r#"{{"ok":false,"description":"Forbidden: bot was blocked by the user","parameters":{parameters}}}"#
                );
                write!(
                    stream,
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: \
                     {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        }
    });

    let client =
        reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
    let bot = Bot::with_client("123:test", client).set_api_url(api_url.parse().unwrap());
    for (_, expected) in CASES {
        expected.check(bot.get_me().await);
        expected.check(bot.get_updates().await);
    }
    worker.join().unwrap();
}
