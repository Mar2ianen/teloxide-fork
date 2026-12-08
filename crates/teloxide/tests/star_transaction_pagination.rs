use std::{future::Future, time::Duration};

use futures::{Stream, StreamExt};
use serde_json::{json, Value};
use teloxide::{sugar::bot::BotMessagesExt, types::StarTransaction, Bot};
#[cfg(feature = "star-transaction-stream")]
use teloxide::{sugar::bot::StarTransactionStreamError, RequestError};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

async fn with_star_api<F, Fut>(pages: Vec<(u32, Value)>, test: F)
where
    F: FnOnce(Bot) -> Fut,
    Fut: Future<Output = ()>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let token = "fixture-token";
    let bot = Bot::new(token)
        .set_api_url(format!("http://{}", listener.local_addr().unwrap()).parse().unwrap());

    let server = async {
        for (offset, response) in pages {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = BufReader::new(socket);
            let mut line = String::new();
            socket.read_line(&mut line).await.unwrap();
            assert_eq!(line, "POST /botfixture-token/GetStarTransactions HTTP/1.1\r\n");

            let mut content_length = None;
            loop {
                line.clear();
                assert_ne!(socket.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        content_length = Some(value.trim().parse::<usize>().unwrap());
                    }
                }
            }

            let mut body = vec![0; content_length.unwrap()];
            socket.read_exact(&mut body).await.unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(request["offset"], offset);

            let response = response.to_string();
            let wire = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            );
            socket.get_mut().write_all(wire.as_bytes()).await.unwrap();
            socket.get_mut().shutdown().await.unwrap();
        }
    };

    // The listener remains open after the last scripted response. An unexpected
    // fetch hangs instead of being mistaken for completion on connection error.
    tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(server, test(bot)) })
        .await
        .expect("pagination did not finish within the scripted requests");
}

fn page(ids: &[&str]) -> Value {
    let transactions =
        ids.iter().map(|id| json!({"id": id, "amount": 7, "date": 1})).collect::<Vec<_>>();
    json!({"ok": true, "result": {"transactions": transactions}})
}

fn failed_page() -> Value {
    json!({"ok": false, "error_code": 400, "description": "Bad Request: fixture error"})
}

#[tokio::test]
async fn star_transactions_follow_short_pages_until_empty() {
    with_star_api(
        vec![(0, page(&["a", "b"])), (2, page(&["c"])), (3, page(&[]))],
        |bot| async move {
            let values =
                bot.iter_star_transactions().map(|item| item.id.0).collect::<Vec<_>>().await;
            assert_eq!(values, ["a", "b", "c"]);
        },
    )
    .await;
}

#[cfg(feature = "star-transaction-stream")]
#[tokio::test]
async fn fallible_star_transactions_report_request_error_once() {
    with_star_api(vec![(0, page(&["a"])), (1, failed_page())], |bot| async move {
        let stream = bot.try_iter_star_transactions();
        futures::pin_mut!(stream);
        assert_eq!(stream.next().await.unwrap().unwrap().id.0, "a");
        let err = stream.next().await.unwrap().unwrap_err();
        let StarTransactionStreamError::Request(RequestError::Api(error)) = err else {
            panic!("expected API error, got {err:?}");
        };
        assert!(error.to_string().contains("fixture error"));
        assert!(stream.next().await.is_none());
        assert!(stream.next().await.is_none());
    })
    .await;
}

#[tokio::test]
async fn legacy_star_transactions_keep_the_item_type_and_stop_on_error() {
    async fn collect_items(stream: impl Stream<Item = StarTransaction>) -> Vec<String> {
        stream.map(|tx| tx.id.0).collect().await
    }

    with_star_api(vec![(0, page(&["a"])), (1, failed_page())], |bot| async move {
        assert_eq!(collect_items(bot.iter_star_transactions()).await, ["a"]);
    })
    .await;
}
