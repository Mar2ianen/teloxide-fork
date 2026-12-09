use std::{
    error::Error,
    future::{poll_fn, Future},
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use teloxide_core::{prelude::*, types::InputFile, RequestError};
use tokio::{
    io::{AsyncRead, ReadBuf},
    sync::oneshot,
    time::timeout,
};

const TEST_TIMEOUT: Duration = Duration::from_secs(5);

struct PendingReader(Option<oneshot::Sender<()>>);

impl AsyncRead for PendingReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Some(started) = self.0.take() {
            started.send(()).expect("reader owner must still be observed");
        }
        Poll::Pending
    }
}

fn assert_interrupted_upload(error: RequestError) {
    let RequestError::Network(error) = error else {
        panic!("expected multipart body error, got {error:?}");
    };
    let mut cause: Option<&(dyn Error + 'static)> = Some(error.as_ref());
    while let Some(error) = cause {
        let io_error = error
            .downcast_ref::<io::Error>()
            .or_else(|| error.downcast_ref::<Arc<io::Error>>().map(Arc::as_ref));
        if io_error.is_some_and(|error| error.kind() == io::ErrorKind::Interrupted) {
            return;
        }
        cause = error.source();
    }
    panic!("expected cancellation as the underlying I/O error, got {error:?}");
}

#[tokio::test]
async fn aborting_shared_reader_interrupts_waiting_and_late_uploads() {
    // Listen only on loopback. Keep the port open, but do not send an HTTP
    // response: the observed error must originate from the multipart stream.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let bot = Bot::with_client("123456:test", client)
        .set_api_url(format!("http://{}", listener.local_addr().unwrap()).parse().unwrap());

    let (started_tx, started_rx) = oneshot::channel();
    let file = InputFile::read(PendingReader(Some(started_tx)));
    let owner = tokio::spawn(bot.send_document(file.clone()).chat_id(ChatId(1)).send());
    timeout(TEST_TIMEOUT, started_rx).await.expect("owner must poll the reader").unwrap();

    let mut waiting = Box::pin(bot.send_document(file.clone()).chat_id(ChatId(1)).send());
    poll_fn(|cx| {
        // Form assembly waits for the shared read before creating an HTTP request.
        assert!(waiting.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;

    owner.abort();
    assert!(timeout(TEST_TIMEOUT, owner).await.unwrap().unwrap_err().is_cancelled());

    let (waiting, late) = timeout(TEST_TIMEOUT, async {
        tokio::join!(waiting, bot.send_document(file).chat_id(ChatId(1)).send())
    })
    .await
    .expect("neither upload should wait indefinitely for the aborted reader");

    assert_interrupted_upload(waiting.unwrap_err());
    assert_interrupted_upload(late.unwrap_err());
}
