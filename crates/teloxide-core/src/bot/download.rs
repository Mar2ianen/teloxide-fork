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

    #[tokio::test]
    async fn local_download_reports_destination_write_and_flush_errors() {
        struct Destination {
            bytes: Vec<u8>,
            limit: usize,
            flush_attempted: bool,
        }

        impl AsyncWrite for Destination {
            fn poll_write(
                mut self: std::pin::Pin<&mut Self>,
                _: &mut std::task::Context<'_>,
                data: &[u8],
            ) -> std::task::Poll<std::io::Result<usize>> {
                let count = data.len().min(self.limit - self.bytes.len());
                if count == 0 {
                    return std::task::Poll::Ready(Err(std::io::ErrorKind::StorageFull.into()));
                }
                self.bytes.extend_from_slice(&data[..count]);
                std::task::Poll::Ready(Ok(count))
            }

            fn poll_flush(
                mut self: std::pin::Pin<&mut Self>,
                _: &mut std::task::Context<'_>,
            ) -> std::task::Poll<std::io::Result<()>> {
                self.flush_attempted = true;
                std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
            }

            fn poll_shutdown(
                self: std::pin::Pin<&mut Self>,
                _: &mut std::task::Context<'_>,
            ) -> std::task::Poll<std::io::Result<()>> {
                std::task::Poll::Ready(Ok(()))
            }
        }

        struct RemoveFile(std::path::PathBuf);
        impl Drop for RemoveFile {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }

        let contents = b"example document";
        let path = std::env::temp_dir().join(format!("teloxide-download-{}", uuid::Uuid::new_v4()));
        let mut file = File::options().write(true).create_new(true).open(&path).await.unwrap();
        let cleanup = RemoveFile(path);
        file.write_all(contents).await.unwrap();
        file.flush().await.unwrap();
        drop(file);

        let bot = Bot::new("123:test").set_api_url("http://127.0.0.1:9/".parse().unwrap());
        for (limit, expected, flushed) in [
            (3, std::io::ErrorKind::StorageFull, false),
            (contents.len(), std::io::ErrorKind::BrokenPipe, true),
        ] {
            let mut destination = Destination { bytes: Vec::new(), limit, flush_attempted: false };
            let result = bot.download_file(cleanup.0.to_str().unwrap(), &mut destination).await;
            assert!(matches!(result, Err(DownloadError::Io(err)) if err.kind() == expected));
            assert_eq!(destination.bytes, contents[..limit]);
            assert_eq!(destination.flush_attempted, flushed);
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
    /// `&mut dyn AsyncWrite` by the fat-pointer delta (16 B measured, see table
    /// below). Concurrency/peak results (2026-12-15, release, this tree;
    /// 1000 unpolled `Bot::download_file` loopback futures, distinct
    /// empty sinks, `/proc/self/status` VmHWM/VmRSS):
    ///
    /// | buffer | one pinned future (`dyn AsyncWrite`) | sum ×1000 | VmHWM delta | VmRSS delta | VmRSS after drop |
    /// |---|---|---|---|---|---|
    /// | 128 KiB (production) | 131,440 B | 131,440,000 B | 132,336 KiB | 132,272 KiB | 15,404 KiB (baseline 15,068) |
    /// | 32 KiB (temporary, reverted) | 33,136 B | 33,136,000 B | 32,552 KiB | 32,488 KiB | 15,248 KiB (baseline 14,968) |
    ///
    /// Peak scales linearly with in-flight count at ~buffer size per
    /// future (+~4 KiB/future realized vs the sum, from allocator/page
    /// rounding and the future Vecs), and returns to baseline on drop.
    /// At N=1000 the 128 KiB buffer costs ~97 MiB more peak than 32 KiB,
    /// but the earlier 16 MiB page-cache runs were ~45% slower at
    /// 32 KiB (3.07 ms vs 2.11 ms median) and the loopback path is
    /// assumed low-concurrency, so this does not decisively support a
    /// production change: 128 KiB is retained. Not measured:
    /// throughput at concurrency >1 or from cold disk cache.
    ///
    /// Dispatcher/Drafter future sizes (release, this tree; ignored
    /// size-report tests `dispatch_future_size_measurement` in
    /// `crates/teloxide/src/dispatching/dispatcher.rs` and
    /// `drafter_finish_future_size_measurement` in
    /// `crates/teloxide/src/drafter/machine.rs`):
    ///
    /// | future | size (unpolled, `Box::pin` pointee same) | held |
    /// |---|---|---|
    /// | `Dispatcher::dispatch()` (dummy Bot, noop handler) | 99,192 B | once, by the caller, for the whole dispatch loop |
    /// | `Drafter::finish(String)` (FakeBackend, NoopLimiter) | 336 B | once per draft, by value (owns the Drafter) |
    /// | `copy_file` via `Bot::download_file` | 131,424 B @128 KiB | per download; already `Box::pin`ned in production |
    ///
    /// Reasoning: `dispatch()` at 99,192 B is on the stack only if the
    /// caller awaits it inline (the normal `dp.dispatch().await` root
    /// call); boxing moves the same ~99 KiB to the heap once at startup
    /// — peak bytes are unchanged and there is no per-operation saving,
    /// so size alone does not justify boxing it. `finish()` at 336 B is
    /// held once per draft and its heavy state lives in the spawned
    /// worker/source, not the future; boxing would add a heap
    /// allocation per finish to save 336 B of stack — also not justified.
    /// (Drafter figure depends on the backend's `Final` type; a `String`
    /// payload was used. Dispatcher figure is with default features.)
    #[tokio::test]
    #[ignore = "measurement harness for #342; run explicitly"]
    async fn local_copy_measurement() {
        fn vm_kib(key: &str) -> u64 {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            status
                .lines()
                .find(|line| line.starts_with(key))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|value| value.parse().ok())
                .unwrap_or(0)
        }

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp-342");
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("payload-16m.bin");
        let empty = dir.join("payload-0.bin");
        std::fs::write(&empty, b"").unwrap();

        let bot = Bot::new("123:test").set_api_url("http://localhost:9/".parse().unwrap());

        // Concurrency/peak phase first, before the 16 MiB payload exists,
        // so the baseline HWM is not inflated by earlier harness work.
        // 1000 unpolled loopback futures, each borrowing a distinct empty
        // sink: the only heap in play is the pinned future itself.
        // VmHWM is a high-water mark (never falls after drop); VmRSS
        // shows the release.
        {
            const N: usize = 1000;
            let path = empty.to_str().unwrap();
            let (hwm_before, rss_before) = (vm_kib("VmHWM:"), vm_kib("VmRSS:"));
            let mut sinks: Vec<Vec<u8>> = (0..N).map(|_| Vec::new()).collect();
            let futures: Vec<_> = sinks
                .iter_mut()
                .map(|sink| {
                    let dst: &mut (dyn AsyncWrite + Unpin + Send) = sink;
                    bot.download_file(path, dst)
                })
                .collect();
            let one = size_of_val(&*futures[0]);
            let (hwm_during, rss_during) = (vm_kib("VmHWM:"), vm_kib("VmRSS:"));
            eprintln!(
                "local_copy_concurrency,n={N},one_future_bytes={one},sum_future_bytes={},\
                 hwm_before_kib={hwm_before},hwm_during_kib={hwm_during},hwm_delta_kib={},\
                 rss_before_kib={rss_before},rss_during_kib={rss_during},rss_delta_kib={}",
                one * N,
                hwm_during.saturating_sub(hwm_before),
                rss_during.saturating_sub(rss_before),
            );
            drop(futures);
            drop(sinks);
            let (hwm_after, rss_after) = (vm_kib("VmHWM:"), vm_kib("VmRSS:"));
            eprintln!(
                "local_copy_concurrency_after_drop,hwm_kib={hwm_after},hwm_delta_kib={},\
                 rss_kib={rss_after}",
                hwm_after.saturating_sub(hwm_before),
            );
        }

        std::fs::write(&big, vec![7_u8; 16 * 1024 * 1024]).unwrap();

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
