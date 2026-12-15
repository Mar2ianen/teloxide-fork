use std::path::Path;

use bytes::Bytes;
use futures::StreamExt;
#[cfg(not(target_arch = "wasm32"))]
use futures::{future::BoxFuture, stream::BoxStream};
#[cfg(target_arch = "wasm32")]
use futures::{future::LocalBoxFuture as BoxFuture, stream::LocalBoxStream as BoxStream};

#[cfg(not(target_family = "wasm"))]
use tokio::fs::File;
use tokio::io::AsyncWrite;
#[cfg(not(target_family = "wasm"))]
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
        // Local filesystem copies exist only on native targets; on wasm
        // there is no virtual FS to copy from (path uploads are rejected
        // as Unsupported by the Fetch multipart adapter).
        #[cfg(not(target_family = "wasm"))]
        if is_local_download(&self.api_url, Path::new(path)) {
            return Box::pin(copy_file(path, destination));
        }

        Box::pin(net::download_file(
            &self.client,
            reqwest::Url::clone(&*self.api_url),
            &self.token,
            path,
            destination,
        ))
    }

    type StreamErr = reqwest::Error;

    type Stream = BoxStream<'static, Result<Bytes, Self::StreamErr>>;

    fn download_file_stream(&self, path: &str) -> Self::Stream {
        Box::pin(
            net::download_file_stream(
                &self.client,
                reqwest::Url::clone(&*self.api_url),
                &self.token,
                path,
            )
            .map(|res| res.map_err(crate::errors::hide_token)),
        )
    }
}

// An absolute path from a loopback Bot API may refer to a local file.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
fn is_local_download(api_url: &reqwest::Url, path: &Path) -> bool {
    path.is_absolute()
        && match api_url.host() {
            Some(url::Host::Domain(host)) => host == "localhost",
            Some(url::Host::Ipv4(ip)) => ip == std::net::Ipv4Addr::LOCALHOST,
            Some(url::Host::Ipv6(ip)) => ip == std::net::Ipv6Addr::LOCALHOST,
            None => false,
        }
}

#[cfg(not(target_family = "wasm"))]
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

    #[test]
    fn only_absolute_paths_on_exact_loopback_hosts_use_local_files() {
        let path = std::env::temp_dir().join("teloxide-download-fixture");
        assert!(path.is_absolute());

        for url in ["http://localhost/", "http://127.0.0.1/", "http://[::1]/"] {
            let url = url.parse().unwrap();
            assert!(is_local_download(&url, &path), "{url}");
            assert!(!is_local_download(&url, Path::new("documents/test.bin")), "{url}");
        }

        let nonlocal =
            ["http://127.0.0.2/", "http://[::2]/", "http://example.invalid/", "file:///test"];
        for url in nonlocal {
            let url = url.parse().unwrap();
            assert!(!is_local_download(&url, &path), "{url}");
        }
    }

    #[tokio::test]
    async fn loopback_download_copies_exact_file_bytes() {
        struct RemoveFile(std::path::PathBuf);

        impl Drop for RemoveFile {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }

        let path = std::env::temp_dir().join(format!("teloxide-download-{}", uuid::Uuid::new_v4()));
        let mut file = File::options().write(true).create_new(true).open(&path).await.unwrap();
        let cleanup = RemoveFile(path);
        let contents = b"local file\0\xff";
        file.write_all(contents).await.unwrap();
        file.flush().await.unwrap();
        drop(file);

        for url in ["http://localhost:9/", "http://127.0.0.1:9/", "http://[::1]:9/"] {
            let url = url.parse().unwrap();
            assert!(is_local_download(&url, &cleanup.0));

            let bot = Bot::new("123:test").set_api_url(url);
            let mut downloaded = Vec::new();
            bot.download_file(cleanup.0.to_str().unwrap(), &mut downloaded).await.unwrap();
            assert_eq!(downloaded, contents);
        }
    }
}
