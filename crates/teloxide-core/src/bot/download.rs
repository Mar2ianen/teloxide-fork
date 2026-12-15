use std::path::Path;

use bytes::Bytes;
use futures::StreamExt;
#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
use futures::{future::BoxFuture, stream::BoxStream};
#[cfg(all(target_os = "emscripten", feature = "workers"))]
use futures::{future::LocalBoxFuture as BoxFuture, stream::LocalBoxStream as BoxStream};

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
fn is_local_download(api_url: &reqwest::Url, path: &Path) -> bool {
    path.is_absolute()
        && match api_url.host() {
            Some(url::Host::Domain(host)) => host == "localhost",
            Some(url::Host::Ipv4(ip)) => ip == std::net::Ipv4Addr::LOCALHOST,
            Some(url::Host::Ipv6(ip)) => ip == std::net::Ipv6Addr::LOCALHOST,
            None => false,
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

    /// #342 measurement harness (not a correctness gate): pinned future
    /// size and copy times through the loopback production path.
    /// Run explicitly:
    /// `cargo test -p teloxide-core --lib local_copy_measurement -- --ignored
    /// --nocapture`
    ///
    /// Measured 2026-12-15 (release, Ryzen AI 9 H 365, pre-sized sink,
    /// median/p95 after warm-up; payload is page-cache-resident, so
    /// this compares buffer sizes, not cold-disk throughput;
    /// concurrency 1 only — the loopback path is assumed
    /// low-concurrency): 128 KiB buffer -> future 131,424 B, empty
    /// 19.0 µs, 16 MiB 2.11 ms (p95 3.43 ms). 32 KiB buffer -> future
    /// 33,120 B, empty 15.3 µs, 16 MiB 3.07 ms (p95 4.10 ms). The
    /// smaller buffer is slower on throughput for a 4x smaller pinned
    /// allocation; a heap `Vec` buffer would keep throughput but not
    /// reduce peak live heap (128 KiB vec + small future), and
    /// `tokio::io::copy` defaults to an 8 KiB buffer. Since `copy_file`
    /// only runs on the loopback Bot API path and is already
    /// `Box::pin`ned, the production buffer is intentionally unchanged.
    /// The `Vec<u8>` future-size probe differs from production's
    /// `&mut dyn AsyncWrite` by at most the fat-pointer delta (≤8 B).
    #[tokio::test]
    #[ignore = "measurement harness for #342; run explicitly"]
    async fn local_copy_measurement() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp-342");
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("payload-16m.bin");
        let empty = dir.join("payload-0.bin");
        std::fs::write(&big, vec![7_u8; 16 * 1024 * 1024]).unwrap();
        std::fs::write(&empty, b"").unwrap();

        let bot = Bot::new("123:test").set_api_url("http://localhost:9/".parse().unwrap());

        let mut sink: Vec<u8> = Vec::new();
        let future = copy_file(big.to_str().unwrap(), &mut sink);
        eprintln!("local_copy_measurement,future_size_bytes={}", size_of_val(&future));
        drop(future);

        for (label, path, reps) in [("empty", &empty, 50_usize), ("16mib", &big, 9)] {
            // One discarded warm-up rep per case.
            {
                let mut downloaded =
                    Vec::with_capacity(std::fs::metadata(path).unwrap().len() as usize);
                bot.download_file(path.to_str().unwrap(), &mut downloaded).await.unwrap();
            }
            let mut samples = Vec::new();
            for _ in 0..reps {
                // Pre-sized sink: isolates copy throughput from Vec growth.
                let mut downloaded =
                    Vec::with_capacity(std::fs::metadata(path).unwrap().len() as usize);
                let started = std::time::Instant::now();
                bot.download_file(path.to_str().unwrap(), &mut downloaded).await.unwrap();
                samples.push(started.elapsed().as_nanos());
                assert_eq!(downloaded.len(), std::fs::metadata(path).unwrap().len() as usize);
            }
            samples.sort_unstable();
            eprintln!(
                "local_copy_measurement,case={label},median_ns={},p95_ns={}",
                samples[samples.len() / 2],
                samples[((samples.len() as f64 * 0.95) as usize).min(samples.len() - 1)]
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
