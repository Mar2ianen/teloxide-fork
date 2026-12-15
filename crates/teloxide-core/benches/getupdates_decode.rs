//! GOAL #399 baseline measurements: `getUpdates` decoding cost through
//! the public `Bot::get_updates` path against a loopback server.
//!
//! This bench deliberately does NOT bypass production: every batch goes
//! through HTTP -> envelope split (`RawUpdateResponse`/`Vec<&RawValue>`)
//! -> per-update decode (`UniqueJsonValue` + `MessageKind` dispatch) ->
//! quarantine on malformed elements. Workload comparisons therefore
//! include the constant loopback/reqwest overhead, equal on both sides.
//!
//! Run: `cargo bench -p teloxide-core --bench getupdates_decode`
//! Timing and allocation counting are separate phases (counting
//! allocator disabled while timing; same pattern as
//! `rich_input_decode.rs`). No optimization is justified by this file
//! alone; see the #399 report for the baseline/candidate decision rule.
//!
//! Baseline measured 2026-12-15 (release, Ryzen AI 9 H 365, loopback
//! HTTP included, median of 30, load-dependent ranges over 3 runs):
//! text batch100 388-755 µs/call (4303 allocs, 3.19 MB/call incl.
//! reqwest); service batch100 591-1328 µs (7503 allocs); nested reply
//! depth8 98-153 µs (1050 allocs), depth32 544-887 µs (9590 allocs);
//! malformed-mix 100 (10% quarantined) 363-557 µs (4133 allocs).
//! Absolute times vary with machine load; allocation counts were
//! identical across runs for the quoted workloads. The counting
//! window is process-global: it also captures the loopback server
//! thread's allocations (small vs batch100, material at batch1), and
//! `bytes_per_call` is gross allocated bytes (realloc counted at the
//! new size), not peak live bytes. The dominant costs are the per-update
//! `UniqueJsonValue` tree and `MessageKind` re-dispatch copies, plus
//! fixed reqwest/hyper overhead per call — not the borrowed
//! `Vec<&RawValue>` split, which copies only pointers.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

use teloxide_core::{prelude::Requester, types::UpdateKind, Bot};

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

fn record(bytes: usize, succeeded: bool) {
    if succeeded && COUNTING.load(Ordering::Relaxed) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        record(layout.size(), !pointer.is_null());
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        record(layout.size(), !pointer.is_null());
        pointer
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let result = unsafe { System.realloc(pointer, layout, new_size) };
        record(new_size, !result.is_null());
        result
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// Minimal loopback HTTP responder: reads one full request (headers +
/// Content-Length body), replies with `body` verbatim, `reps` times.
fn serve(body: String, reps: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    thread::spawn(move || {
        let _ = ready_tx.send(());
        for _ in 0..reps {
            let (mut stream, _) = listener.accept().expect("accept");
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let mut request = Vec::new();
            let mut chunk = [0_u8; 4096];
            let header_end = loop {
                if let Some(pos) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
                let n = stream.read(&mut chunk).expect("read headers");
                assert!(n > 0);
                request.extend_from_slice(&chunk[..n]);
            };
            let headers = String::from_utf8_lossy(&request[..header_end]).to_lowercase();
            let content_length: usize = headers
                .lines()
                .filter_map(|l| l.strip_prefix("content-length:"))
                .next()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            while request.len() < header_end + content_length {
                let n = stream.read(&mut chunk).expect("read body");
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..n]);
            }
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.flush();
        }
    });
    // Wait until the server thread is actually entering its accept loop.
    let _ = ready_rx.recv();
    url
}

fn message_update(id: i64, text: &str) -> String {
    format!(
        r#"{{"update_id":{id},"message":{{"message_id":{id},"date":1700000000,"chat":{{"id":42,"type":"private","first_name":"Fixture"}},"from":{{"id":7,"is_bot":false,"first_name":"Fixture"}},"text":"{text}"}}}}"#
    )
}

fn service_update(id: i64) -> String {
    // Pinned-message service message.
    format!(
        r#"{{"update_id":{id},"message":{{"message_id":{id},"date":1700000000,"chat":{{"id":42,"type":"supergroup","title":"Fixture"}},"pinned_message":{{"message_id":1,"date":1700000000,"chat":{{"id":42,"type":"supergroup","title":"Fixture"}},"text":"pinned"}}}}}}"#
    )
}

fn nested_update(depth: usize) -> String {
    let mut inner =
        r#"{"message_id":0,"date":1700000000,"chat":{"id":42,"type":"private","first_name":"F"},"text":"leaf"}"#
            .to_string();
    for level in 1..=depth {
        inner = format!(
            r#"{{"message_id":{level},"date":1700000000,"chat":{{"id":42,"type":"private","first_name":"F"}},"reply_to_message":{inner},"text":"level {level}"}}"#
        );
    }
    format!(r#"{{"update_id":1,"message":{inner}}}"#)
}

fn malformed_update(id: i64) -> String {
    // Duplicate `text` key inside one update: valid update_id, malformed
    // payload -> quarantined element, siblings survive.
    format!(
        r#"{{"update_id":{id},"message":{{"message_id":{id},"date":1700000000,"chat":{{"id":42,"type":"private","first_name":"Fixture"}},"text":"first","text":"second"}}}}"#
    )
}

fn envelope(updates: &[String]) -> String {
    format!(r#"{{"ok":true,"result":[{}]}}"#, updates.join(","))
}

fn batch_text(n: usize) -> String {
    envelope(&(0..n).map(|i| message_update(i as i64 + 1, "hello bench")).collect::<Vec<_>>())
}

fn batch_service(n: usize) -> String {
    envelope(&(0..n).map(|i| service_update(i as i64 + 1)).collect::<Vec<_>>())
}

fn batch_malformed_mix(n: usize) -> String {
    let mut parts = Vec::new();
    for i in 0..n {
        let id = i as i64 + 1;
        if i % 10 == 9 {
            parts.push(malformed_update(id));
        } else {
            parts.push(message_update(id, "hello bench"));
        }
    }
    envelope(&parts)
}

fn median(mut samples: Vec<u128>) -> u128 {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn main() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    println!("workload,batch,reps,median_ns_per_call,ns_per_update,allocs_per_call,bytes_per_call");

    let workloads: Vec<(&str, String, usize)> = vec![
        ("text", batch_text(1), 30),
        ("text", batch_text(10), 30),
        ("text", batch_text(100), 30),
        ("service", batch_service(10), 30),
        ("service", batch_service(100), 30),
        ("nested_reply_depth8", envelope(&[nested_update(8)]), 30),
        ("nested_reply_depth32", envelope(&[nested_update(32)]), 30),
        ("malformed_mix_10pct", batch_malformed_mix(100), 30),
    ];

    for (name, body, reps) in workloads {
        let batch = body.matches("\"update_id\"").count();
        let url = serve(body.clone(), reps + 50);
        let client =
            reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(30)).build().unwrap();
        let bot = Bot::with_client("123:test", client).set_api_url(url.parse().unwrap());

        let run_once = |bot: &Bot| {
            runtime.block_on(async {
                let updates = bot.get_updates().await.unwrap();
                assert_eq!(updates.len(), batch, "{name}");
                updates
            })
        };

        // Semantic spot-checks (also the warm-up call). Bounded retry
        // only here: the very first hyper connect can race server-thread
        // startup on this machine (observed ConnectionRefused with a
        // listening socket); timed reps afterwards are not retried.
        let warm = {
            let mut attempt = 0;
            loop {
                attempt += 1;
                match runtime.block_on(async { bot.get_updates().await }) {
                    Ok(updates) => break updates,
                    Err(e) if attempt <= 100 => {
                        eprintln!("warm-up attempt {attempt} failed: {e}; retrying");
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(e) => panic!("warm-up failed after retries: {e}"),
                }
            }
        };
        assert_eq!(warm.len(), batch, "{name}");
        // Kind assertions: lengths alone would pass even if dispatch
        // silently degraded service/nested workloads into text ones.
        if name == "service" {
            for update in &warm {
                let UpdateKind::Message(message) = &update.kind else {
                    panic!("service workload must decode as messages");
                };
                assert!(message.pinned_message().is_some(), "service fixture must be Pinned");
                assert_eq!(message.text(), None);
            }
        }
        if let Some(depth_str) = name.strip_prefix("nested_reply_depth") {
            let expected_depth: usize = depth_str.parse().unwrap();
            let UpdateKind::Message(message) = &warm[0].kind else {
                panic!("nested workload must decode as a message");
            };
            let mut depth = 0_usize;
            let mut current = message.reply_to_message();
            while let Some(reply) = current {
                depth += 1;
                current = reply.reply_to_message();
            }
            assert_eq!(depth, expected_depth, "reply chain depth");
        }
        if name == "malformed_mix_10pct" {
            let malformed =
                warm.iter().filter(|u| matches!(u.kind, UpdateKind::Malformed(_))).count();
            assert_eq!(malformed, batch / 10, "quarantined elements");
        }
        black_box(warm);

        let mut samples = Vec::with_capacity(reps);
        for _ in 0..reps {
            let started = Instant::now();
            let updates = run_once(&bot);
            samples.push(started.elapsed().as_nanos());
            black_box(updates);
        }
        let median_ns = median(samples);

        // Allocation phase: one counted call.
        ALLOCATIONS.store(0, Ordering::Relaxed);
        BYTES.store(0, Ordering::Relaxed);
        COUNTING.store(true, Ordering::SeqCst);
        let counted = run_once(&bot);
        COUNTING.store(false, Ordering::SeqCst);
        black_box(&counted);
        let allocs = ALLOCATIONS.load(Ordering::Relaxed);
        let bytes = BYTES.load(Ordering::Relaxed);

        println!(
            "{name},{batch},{reps},{median_ns},{},{allocs},{bytes}",
            median_ns / batch.max(1) as u128
        );
    }
}
