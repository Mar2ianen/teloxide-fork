#![cfg(not(target_arch = "wasm32"))]

use std::time::Duration;

use futures::StreamExt;
use teloxide_core::{
    net::{default_reqwest_settings, Download as _},
    Bot,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

#[tokio::test]
async fn body_timeout_terminates_the_download_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let client =
        default_reqwest_settings().no_proxy().timeout(Duration::from_secs(2)).build().unwrap();
    let bot = Bot::with_client("123:offline", client)
        .set_api_url(format!("http://{addr}").parse().unwrap());
    // Send the beginning of a valid response, keeping the body incomplete
    // until the consumer has seen the timeout and polled again.
    let serve = async {
        let (socket, _) = listener.accept().await.unwrap();
        let mut reader = BufReader::new(socket);
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).await.unwrap() > 0);
            if line == "\r\n" {
                break;
            }
        }
        let mut socket = reader.into_inner();
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\na")
            .await
            .unwrap();
        socket
    };
    tokio::time::timeout(Duration::from_secs(6), async {
        let mut chunks = bot.download_file_stream("fixture.bin");
        let (_socket, first) = tokio::join!(serve, chunks.next());
        assert_eq!(&first.unwrap().unwrap()[..], b"a");
        assert!(chunks.next().await.unwrap().unwrap_err().is_timeout());
        // Keep this test bounded even if the body keeps yielding the same error.
        let mut extra = 0;
        for _ in 0..32 {
            let Some(item) = chunks.next().await else { break };
            assert!(item.unwrap_err().is_timeout());
            extra += 1;
        }
        assert_eq!(extra, 0, "a terminal timeout should be emitted once");
    })
    .await
    .expect("loopback stream did not finish");
}

#[tokio::test]
async fn complete_eof_and_incomplete_body_terminate() {
    // Successful EOF delivers the entire response; a closed short response
    // emits one non-timeout body error and then also stays at EOF.
    for (response, expected, want_error) in [
        (
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nab".as_slice(),
            b"ab".as_slice(),
            false,
        ),
        (
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\na".as_slice(),
            b"a".as_slice(),
            true,
        ),
        (
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice(),
            b"".as_slice(),
            false,
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client =
            default_reqwest_settings().no_proxy().timeout(Duration::from_secs(2)).build().unwrap();
        let bot = Bot::with_client("123:offline", client)
            .set_api_url(format!("http://{addr}").parse().unwrap());
        let serve = async {
            let (socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            reader.get_mut().write_all(response).await.unwrap();
            reader.get_mut().shutdown().await.unwrap();
        };
        let consume = async {
            let mut stream = bot.download_file_stream("fixture.bin");
            let mut received = Vec::new();
            let mut errors = 0;
            for _ in 0..8 {
                match stream.next().await {
                    Some(Ok(chunk)) => received.extend_from_slice(&chunk),
                    Some(Err(error)) => {
                        assert!(!error.is_timeout());
                        errors += 1;
                    }
                    None => break,
                }
            }
            assert_eq!(received, expected);
            assert_eq!(errors, usize::from(want_error));
            for _ in 0..3 {
                assert!(stream.next().await.is_none());
            }
        };
        let _ =
            tokio::time::timeout(Duration::from_secs(6), async { tokio::join!(serve, consume) })
                .await
                .expect("loopback stream did not finish");
    }
}
