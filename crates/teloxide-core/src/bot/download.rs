use std::path::Path;

use bytes::Bytes;
use futures::{future::BoxFuture, stream::BoxStream, FutureExt, StreamExt};

use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncWrite, AsyncWriteExt},
};

use crate::{
    bot::Bot,
    net::{self, Download},
    DownloadError,
};

impl Download for Bot {
    type Err<'dst> = DownloadError;

    // I would like to unbox this, but my coworkers will kill me if they'll see yet
    // another hand written `Future`. (waffle)
    type Fut<'dst> = BoxFuture<'dst, Result<(), Self::Err<'dst>>>;

    fn download_file<'dst>(
        &self,
        path: &'dst str,
        destination: &'dst mut (dyn AsyncWrite + Unpin + Send),
    ) -> Self::Fut<'dst> {
        let is_localhost = is_local_api_url(&self.api_url);
        // If path is absolute and api_url contains localhost, it is pretty clear there
        // is a local TBA server with --local option, we can just copy the file
        if is_localhost && Path::new(&path).is_absolute() {
            return copy_file(path, destination).boxed();
        }

        net::download_file(
            &self.client,
            reqwest::Url::clone(&*self.api_url),
            &self.token,
            path,
            destination,
        )
        .boxed()
    }

    // Stream errors used to be `reqwest::Error`, which cannot represent a
    // local-filesystem failure (reqwest exposes no public constructor for
    // it). `DownloadError` already models both transports: network errors
    // wrap the reqwest error, local reads wrap the io error.
    type StreamErr = DownloadError;

    type Stream = BoxStream<'static, Result<Bytes, Self::StreamErr>>;

    fn download_file_stream(&self, path: &str) -> Self::Stream {
        if is_local_api_url(&self.api_url) && Path::new(path).is_absolute() {
            return local_file_stream(path.to_owned());
        }

        net::download_file_stream(
            &self.client,
            reqwest::Url::clone(&*self.api_url),
            &self.token,
            path,
        )
        .map(|res| res.map_err(DownloadError::from))
        .boxed()
    }
}

async fn copy_file<'o, D>(path: &'o str, dst: &'o mut D) -> Result<(), DownloadError>
where
    D: ?Sized + AsyncWrite + Unpin,
{
    let mut src_file = File::open(path).await?;

    let mut buffer = [0; 128 * 1024];
    loop {
        let n = src_file.read(&mut buffer).await?;
        if n == 0 {
            break;
        }

        dst.write_all(&buffer[..n]).await?;
    }

    dst.flush().await?;
    Ok(())
}

/// Whether the API URL points at a loopback host (typed matching, so the
/// bracketed IPv6 form `[::1]` is recognized exactly like `127.0.0.1`).
fn is_local_api_url(url: &reqwest::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip == std::net::Ipv4Addr::LOCALHOST,
        Some(url::Host::Ipv6(ip)) => ip == std::net::Ipv6Addr::LOCALHOST,
        None => false,
    }
}

/// Streams a local file in chunks, mirroring `copy_file`'s buffer size.
fn local_file_stream(path: String) -> BoxStream<'static, Result<Bytes, DownloadError>> {
    futures::stream::unfold(LocalFileState::Open(path), |state| async move {
        match state {
            LocalFileState::Done => None,
            LocalFileState::Open(path) => match File::open(&path).await {
                Ok(file) => read_chunk(file).await,
                Err(error) => Some((Err(error.into()), LocalFileState::Done)),
            },
            LocalFileState::Reading(mut file) => read_chunk(file).await,
        }
    })
    .boxed()
}

enum LocalFileState {
    Open(String),
    Reading(File),
    Done,
}

async fn read_chunk(mut file: File) -> Option<(Result<Bytes, DownloadError>, LocalFileState)> {
    let mut buffer = vec![0_u8; 128 * 1024];
    match file.read(&mut buffer).await {
        Ok(0) => None,
        Ok(n) => {
            buffer.truncate(n);
            Some((Ok(Bytes::from(buffer)), LocalFileState::Reading(file)))
        }
        Err(error) => Some((Err(error.into()), LocalFileState::Done)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn download_with_api_url(api_url: &str, path: &str) -> Result<Vec<u8>, DownloadError> {
        let bot = Bot::new("123:test").set_api_url(api_url.parse().unwrap());
        let mut out: Vec<u8> = Vec::new();
        bot.download_file(path, &mut out).await?;
        Ok(out)
    }

    async fn stream_with_api_url(api_url: &str, path: &str) -> Result<Vec<u8>, DownloadError> {
        let bot = Bot::new("123:test").set_api_url(api_url.parse().unwrap());
        let mut out = Vec::new();
        let mut stream = bot.download_file_stream(path);
        while let Some(chunk) = stream.next().await {
            out.extend_from_slice(&chunk?);
        }
        Ok(out)
    }

    #[tokio::test]
    async fn loopback_hosts_copy_local_files() {
        use std::io::Write as _;

        let path = std::env::temp_dir()
            .join(format!("teloxide-download-test-{}-loopback.bin", std::process::id()));
        std::fs::File::create(&path).unwrap().write_all(b"local-bytes").unwrap();
        let path_str = path.to_str().unwrap().to_owned();

        for api_url in ["http://127.0.0.1:9/", "http://[::1]:9/", "http://localhost:9/"] {
            assert_eq!(
                download_with_api_url(api_url, &path_str).await.unwrap(),
                b"local-bytes",
                "{api_url}"
            );
            assert_eq!(
                stream_with_api_url(api_url, &path_str).await.unwrap(),
                b"local-bytes",
                "{api_url}"
            );
        }

        // Non-loopback hosts never take the local branch.
        for api_url in ["http://127.0.0.2:9/", "http://[::2]:9/", "http://example.com:9/"] {
            assert!(download_with_api_url(api_url, &path_str).await.is_err(), "{api_url}");
            assert!(stream_with_api_url(api_url, &path_str).await.is_err(), "{api_url}");
        }

        // Relative paths keep HTTP semantics even on loopback.
        assert!(download_with_api_url("http://127.0.0.1:9/", "relative/path.bin").await.is_err());
        assert!(stream_with_api_url("http://127.0.0.1:9/", "relative/path.bin").await.is_err());

        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn local_stream_reports_io_errors_as_io_download_errors() {
        let missing = std::env::temp_dir()
            .join(format!("teloxide-download-test-{}-missing.bin", std::process::id()));
        let missing = missing.to_str().unwrap();

        let mut stream = Bot::new("123:test")
            .set_api_url("http://[::1]:9/".parse().unwrap())
            .download_file_stream(missing);
        match stream.next().await {
            Some(Err(DownloadError::Io(_))) => {}
            other => panic!("expected an Io stream error, got {other:?}"),
        }

        // The non-streaming interface surfaces the same io failure.
        assert!(matches!(
            download_with_api_url("http://127.0.0.1:9/", missing).await,
            Err(DownloadError::Io(_))
        ));
    }
}
