use std::{future::Future, sync::Arc};

use bytes::Bytes;
#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
use futures::stream::unfold;
use futures::{
    future::{ready, Either},
    stream::once,
    FutureExt, Stream, StreamExt,
};
use reqwest::{Client, Response, Url};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::{errors::DownloadError, net::file_url};

/// A native download is Send. A Workers Fetch download is tied to its Worker.
#[doc(hidden)]
#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
pub trait DownloadSend: Send {}
#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
impl<T: Send + ?Sized> DownloadSend for T {}
#[doc(hidden)]
#[cfg(all(target_os = "emscripten", feature = "workers"))]
pub trait DownloadSend {}
#[cfg(all(target_os = "emscripten", feature = "workers"))]
impl<T: ?Sized> DownloadSend for T {}

/// A trait for downloading files from Telegram.
pub trait Download {
    /// An error returned from [`download_file`](Self::download_file).
    type Err<'dst>;

    /// A future returned from [`download_file`](Self::download_file).
    type Fut<'dst>: Future<Output = Result<(), Self::Err<'dst>>> + DownloadSend;

    // NOTE: We currently only allow borrowing `dst` in the future,
    //       however we could also allow borrowing `self` or `path`.
    //       This doesn't seem useful for our current implementers of
    //       `Download`, but we could.

    /// Download a file from Telegram into `destination`.
    ///
    /// `path` can be obtained from [`GetFile`].
    ///
    /// If the bot uses a [local bot api](https://github.com/tdlib/telegram-bot-api), this function
    /// just copies the file into `destination`.
    ///
    /// To download as a stream of chunks, see [`download_file_stream`].
    ///
    /// ## Examples
    ///
    /// ```no_run
    /// use teloxide_core::{
    ///     net::Download,
    ///     requests::{Request, Requester},
    ///     types::{File, FileId},
    ///     Bot,
    /// };
    /// use tokio::fs;
    ///
    /// # async fn run() -> Result<(), Box<dyn std::error::Error>> {
    /// let bot = Bot::new("TOKEN");
    ///
    /// let file = bot.get_file(FileId("*file_id*".to_string())).await?;
    /// let mut dst = fs::File::create("/tmp/test.png").await?;
    /// bot.download_file(file.download_path()?, &mut dst).await?;
    /// # Ok(()) }
    /// ```
    ///
    /// [`GetFile`]: crate::payloads::GetFile
    /// [`download_file_stream`]: Self::download_file_stream
    fn download_file<'dst>(
        &self,
        path: &'dst str,
        destination: &'dst mut (dyn AsyncWrite + Unpin + Send),
    ) -> Self::Fut<'dst>;

    /// An error returned from
    /// [`download_file_stream`](Self::download_file_stream).
    type StreamErr;

    /// A stream returned from [`download_file_stream`].
    ///
    ///[`download_file_stream`]: (Self::download_file_stream)
    type Stream: Stream<Item = Result<Bytes, Self::StreamErr>> + DownloadSend;

    /// Download a file from Telegram as [`Stream`].
    ///
    /// `path` can be obtained from the [`GetFile`].
    ///
    /// To download into an [`AsyncWrite`] (e.g. [`tokio::fs::File`]), see
    /// [`download_file`].
    ///
    /// [`GetFile`]: crate::payloads::GetFile
    /// [`AsyncWrite`]: tokio::io::AsyncWrite
    /// [`tokio::fs::File`]: tokio::fs::File
    /// [`download_file`]: Self::download_file
    fn download_file_stream(&self, path: &str) -> Self::Stream;
}

/// Download a file from Telegram into `dst`.
///
/// Note: if you don't need to use a different (from you're bot) client and
/// don't need to get *all* performance (and you don't, c'mon it's very io-bound
/// job), then it's recommended to use [`Download::download_file`].
pub fn download_file<'o, D>(
    client: &Client,
    api_url: Url,
    token: &str,
    path: &str,
    dst: &'o mut D,
) -> impl Future<Output = Result<(), DownloadError>> + 'o
where
    D: ?Sized + AsyncWrite + Unpin,
{
    #[cfg(all(target_os = "emscripten", feature = "workers"))]
    {
        let chunks = download_file_stream(client, api_url, token, path);
        return async move {
            let mut chunks = std::pin::pin!(chunks);
            while let Some(chunk) = chunks.next().await {
                dst.write_all(&chunk?).await.map_err(Arc::new)?;
            }
            Ok(())
        };
    }

    #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
    client.get(file_url(api_url, token, path)).send().then(move |r| async move {
        let mut res = r?.error_for_status()?;

        while let Some(chunk) = res.chunk().await? {
            dst.write_all(&chunk).await.map_err(Arc::new)?;
        }

        Ok(())
    })
}

/// Download a file from Telegram as [`Stream`].
///
/// Note: if you don't need to use a different (from you're bot) client and
/// don't need to get *all* performance (and you don't, c'mon it's very io-bound
/// job), then it's recommended to use [`Download::download_file_stream`].
pub fn download_file_stream(
    client: &Client,
    api_url: Url,
    token: &str,
    path: &str,
) -> impl Stream<Item = reqwest::Result<Bytes>> + 'static {
    let request = super::with_default_timeout(client.get(file_url(api_url, token, path)));
    request
        .send()
        .into_stream()
        .flat_map(|res| match res.and_then(Response::error_for_status) {
            #[cfg(all(target_os = "emscripten", feature = "workers"))]
            Ok(res) => Either::Left(res.bytes_stream()),
            #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
            Ok(res) => Either::Left(unfold(res, |mut res| async {
                match res.chunk().await {
                    Err(err) => Some((Err(err), res)),
                    Ok(Some(c)) => Some((Ok(c), res)),
                    Ok(None) => None,
                }
            })),
            Err(err) => Either::Right(once(ready(Err(err)))),
        })
        // Audit B3-D11: no stream item may carry the token URL (send,
        // status and chunk errors alike).
        .map(|res| res.map_err(crate::errors::hide_token))
}

#[cfg(test)]
mod tests {
    use futures::StreamExt;

    /// Audit B3-D11: the free `download_file_stream` must not surface
    /// raw reqwest errors carrying the bot token in the URL.
    #[tokio::test]
    async fn download_file_stream_errors_redact_token() {
        let client = reqwest::Client::new();
        let api_url = reqwest::Url::parse("http://127.0.0.1:1/").unwrap();
        let stream = super::download_file_stream(
            &client,
            api_url,
            "535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao",
            "photos/x.jpg",
        );
        let mut stream = std::pin::pin!(stream);
        let first = stream.next().await.expect("stream yields the send error");
        let err = first.unwrap_err();
        assert!(!format!("{err}").contains("AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao"), "{err}");
        assert!(!format!("{err:?}").contains("AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao"), "{err:?}");
    }
}
