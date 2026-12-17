#![cfg(not(all(target_os = "emscripten", feature = "workers")))]

use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use teloxide_core::{net::Download as _, Bot, DownloadError};
use tokio::{
    io::{AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
};

const BODY: &[u8] = b"ordinary file bytes";

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    flush_count: usize,
    shutdown_count: usize,
    fail_flush: bool,
}

impl AsyncWrite for Writer {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.bytes.extend_from_slice(bytes);
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.flush_count += 1;
        Poll::Ready(if self.fail_flush {
            Err(io::Error::other("fixture flush failed"))
        } else {
            Ok(())
        })
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.shutdown_count += 1;
        Poll::Ready(Ok(()))
    }
}

async fn download(writer: &mut Writer, content_length: usize) -> Result<(), DownloadError> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let bot = Bot::new("fixture").set_api_url(url.parse().unwrap());
    let serve = async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        loop {
            let mut chunk = [0; 512];
            let length = stream.read(&mut chunk).await.unwrap();
            assert!(length > 0);
            request.extend_from_slice(&chunk[..length]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        assert!(request.starts_with(b"GET /file/botfixture/document.txt HTTP/1.1\r\n"));
        let headers = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {content_length}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(headers.as_bytes()).await.unwrap();
        stream.write_all(BODY).await.unwrap();
        stream.shutdown().await.unwrap();
    };

    let (result, ()) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(bot.download_file("document.txt", writer), serve)
    })
    .await
    .expect("local fetch should finish");
    result
}

#[tokio::test]
async fn successful_download_flushes_once_without_shutting_down_the_writer() {
    let mut writer = Writer::default();
    download(&mut writer, BODY.len()).await.unwrap();
    assert_eq!(writer.bytes, BODY);
    assert_eq!(writer.flush_count, 1);
    assert_eq!(writer.shutdown_count, 0);
}

#[tokio::test]
async fn successful_body_reports_destination_flush_failure() {
    let mut writer = Writer { fail_flush: true, ..Default::default() };
    let err = download(&mut writer, BODY.len()).await.unwrap_err();
    assert!(matches!(err, DownloadError::Io(err) if err.to_string() == "fixture flush failed"));
    assert_eq!(writer.bytes, BODY);
    assert_eq!(writer.flush_count, 1);
    assert_eq!(writer.shutdown_count, 0);
}

#[tokio::test]
async fn truncated_body_does_not_flush_or_shut_down_the_writer() {
    let mut writer = Writer { fail_flush: true, ..Default::default() };
    let err = download(&mut writer, BODY.len() + 3).await.unwrap_err();
    assert!(matches!(err, DownloadError::Network(_)));
    assert_eq!(writer.flush_count, 0);
    assert_eq!(writer.shutdown_count, 0);
}
