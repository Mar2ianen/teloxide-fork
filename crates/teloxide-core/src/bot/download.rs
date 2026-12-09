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
        let is_localhost = match self.api_url.host() {
            Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip == std::net::Ipv4Addr::LOCALHOST,
            Some(url::Host::Ipv6(ip)) => ip == std::net::Ipv6Addr::LOCALHOST,
            None => false,
        };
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

    type StreamErr = reqwest::Error;

    type Stream = BoxStream<'static, Result<Bytes, Self::StreamErr>>;

    fn download_file_stream(&self, path: &str) -> Self::Stream {
        net::download_file_stream(
            &self.client,
            reqwest::Url::clone(&*self.api_url),
            &self.token,
            path,
        )
        .map(|res| res.map_err(crate::errors::hide_token))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Download as _;

    async fn download_with_api_url(api_url: &str, path: &str) -> Result<Vec<u8>, DownloadError> {
        let bot = Bot::new("123:test").set_api_url(api_url.parse().unwrap());
        let mut out: Vec<u8> = Vec::new();
        bot.download_file(path, &mut out).await?;
        Ok(out)
    }

    #[tokio::test]
    async fn loopback_hosts_copy_local_files() {
        use std::io::Write as _;

        let path = std::env::temp_dir().join(format!(
            "teloxide-download-test-{}-{}.bin",
            std::process::id(),
            "loopback"
        ));
        std::fs::File::create(&path).unwrap().write_all(b"local-bytes").unwrap();
        let path_str = path.to_str().unwrap().to_owned();

        for api_url in ["http://127.0.0.1:9/", "http://[::1]:9/", "http://localhost:9/"] {
            let downloaded = download_with_api_url(api_url, &path_str).await;
            assert_eq!(downloaded.unwrap(), b"local-bytes", "{api_url}");
        }

        // Non-loopback hosts never take the local branch.
        for api_url in ["http://127.0.0.2:9/", "http://[::2]:9/", "http://example.com:9/"] {
            assert!(download_with_api_url(api_url, &path_str).await.is_err(), "{api_url}");
        }

        // Relative paths keep HTTP semantics even on loopback.
        assert!(download_with_api_url("http://127.0.0.1:9/", "relative/path.bin").await.is_err());

        let _ = std::fs::remove_file(&path);
    }
}
