//! GOAL #399 baseline measurements: `getUpdates` decoding cost through
//! the public `Bot::get_updates` path against a loopback server.
//!
//! Phases (all in this file, bench-only):
//! 1. HTTP acquisition baseline: an empty-result batch
//!    (`{"ok":true,"result":[]}`) through the same `Bot::get_updates` loopback
//!    call. Its median time/allocation counts are the HTTP+envelope floor; each
//!    workload also reports floor-subtracted ns/update (`median -
//!    floor_median`, saturating). The floor includes parsing the empty envelope
//!    but NOT the per-batch `Vec<&RawValue>` split cost, which grows with batch
//!    size.
//! 2. HTTP workloads: batch -> HTTP -> envelope split
//!    (`RawUpdateResponse`/`Vec<&RawValue>`) -> per-update decode
//!    (`UniqueJsonValue` + `MessageKind` dispatch) -> quarantine on malformed
//!    elements. This is the production path end to end.
//! 3. Pure decode micro-phase (client side, no HTTP): a stage-isolation
//!    measurement using the same serde entry points production uses —
//!    `serde_json::from_str::<Vec<&RawValue>>` for the result-array split and
//!    `serde_json::from_str::<Update>` per element (with the production
//!    `QuarantinedUpdate::new` fallback on error). A local envelope struct
//!    mirroring only production's `ok`/`result` borrow obtains the same
//!    `RawValue`; this is not a copy of production decode and excludes HTTP,
//!    `response.text()`, the `stacker::maybe_grow` wrapper and
//!    `TelegramResponse` wrapping. Envelope-split-alone timing is reported
//!    separately so the per-element share is `pure_full - envelope_split`.
//!
//! Timing and allocation counting are separate phases (counting
//! allocator disabled while timing; same pattern as
//! `rich_input_decode.rs`). No optimization is justified by this file
//! alone; see the #399 report for the baseline/candidate decision rule.
//!
//! Counting-allocator scope: only allocations on the main thread are
//! recorded (the runtime is `new_current_thread`, so the client future
//! runs on the main thread; the loopback server thread is a separate
//! thread and is excluded). Allocations the client stack makes on
//! other threads, if any, are not counted; tokio/hyper work that runs
//! on the main thread is included. `bytes_per_call` is GROSS allocated
//! bytes (realloc counted at the new size); `peak_live_bytes` is a
//! distinct metric: live bytes tracked (+alloc, -dealloc, realloc
//! delta) within the counting window, reset at window open. Frees of
//! allocations made before the window saturate-subtract, a small
//! known bias; peak is therefore a per-window main-thread figure.
//!
//! Baseline measured 2026-12-15 (release, Ryzen AI 9 H 365, loopback
//! HTTP included, median of 30, load-dependent ranges over 3 runs):
//! text batch100 388-755 µs/call (4303 allocs, 3.19 MB/call incl.
//! reqwest); service batch100 591-1328 µs (7503 allocs); nested reply
//! depth8 98-153 µs (1050 allocs), depth32 544-887 µs (9590 allocs);
//! malformed-mix 100 (10% quarantined) 363-557 µs (4133 allocs).
//! Absolute times vary with machine load; allocation counts were
//! identical across runs for the quoted workloads. The dominant costs
//! are the per-update `UniqueJsonValue` tree and `MessageKind`
//! re-dispatch copies, plus fixed reqwest/hyper overhead per call —
//! not the borrowed `Vec<&RawValue>` split, which copies only
//! pointers.
//!
//! Phase-attributed run, 2026-12-15, release, median of 30, two runs
//! back to back under heavy machine load (loadavg ~27.0/25.6/14.6 on
//! 20 cores; absolute HTTP times inflated vs the quieter baseline
//! above, pure-phase times comparatively stable). Main-thread-only
//! counting. Floor (empty result): 82.0/124.9 µs median, 80/81 allocs,
//! gross 41.6/58.0 KB, peak live 26.2/42.6 KB.
//! - text100: HTTP 859/1343 µs; floor-subtracted 7769/12180 ns/update; pure
//!   full 6550/6470 ns/update, of which envelope split alone 1292 ns/update
//!   (MEASURED ~20% of pure; per-element est. 5257/5177). 4301/4300 allocs (net
//!   4221/4219), gross 3.19 MB, peak live 1,281,452 B both runs.
//! - service100: floor-subtracted 16639/15815 ns/update; pure 9826/9751,
//!   envelope 1580 ns/update (~16% of pure, measured); 7501 allocs, peak live
//!   2,271,981 B.
//! - nested depth8 (batch1): pure 102122/104816 ns, envelope 7294/7494 ns;
//!   1047/1050 allocs, peak live ~97-99 KB.
//! - nested depth32 (batch1): pure 954420/971031 ns, envelope 26409/26700 ns
//!   (~3% of pure, measured); 9588/9587 allocs, peak live 456166/456600 B.
//! - malformed-mix100 (10% quarantined, asserted): floor-subtracted 7010/7356
//!   ns/update; pure 6092/6175 — cheaper than all-valid text100 pure. The
//!   malformed_mix delta does not isolate quarantine construction cost: it
//!   conflates skipped `MessageKind` dispatch for failed elements, the partial
//!   parse error, the `strict_update_id` scan inside `QuarantinedUpdate::new`,
//!   and the raw clone. 4131/4130 allocs, peak live 1,282,112 B.
//!
//! Envelope share of the full HTTP call is only INFERRED (pure
//! envelope-split time divided by the HTTP median, a cross-phase
//! ratio under load); the envelope share of pure decode above is
//! measured. Batch1 floor-subtracted and net-peak figures are noisy
//! (saturating subtraction; run2 text1 peak-net saturates to 0).
//!
//! Attribution disclosures:
//! - Pure-phase timing includes dropping the decoded `Vec<Update>` (`black_box`
//!   inside the pure body, before the elapsed reading); the HTTP phase reads
//!   elapsed before its `black_box`, so the caller's drop is excluded there.
//!   The pure denominator is therefore slightly inflated and the envelope share
//!   of pure understated; the pure-minus-envelope per-element estimate likewise
//!   includes that drop.
//! - The pure phase's quarantine fallback uses `unwrap()` on
//!   `QuarantinedUpdate::new`, whereas production propagates with `?` (failing
//!   the whole batch). Identical for the measured fixtures, whose malformed
//!   elements carry a valid strict id; the two differ only on the invalid-id
//!   failure mode.
//! - Floor-subtracted figures are not decode-only: beyond the empty-result
//!   floor they also include body-size-scaling acquisition (`response.text()`
//!   growth, socket reads) that the empty floor does not contain.
//!
//! `arbitrary_precision` variant (built with
//! `--features serde_json/arbitrary_precision`, which cargo accepts
//! for this bench target; loadavg ~28.5): an earlier pure-phase
//! reading of 10419 ns/update (+~60% vs default 6550/6470) did NOT
//! reproduce on re-review interleaved A/B (AP 4724 vs default 4736
//! ns/update; the default itself swung 6518 -> 4736 between runs),
//! so the AP pure-time effect is inconclusive, as is the
//! HTTP-level effect (AP text100 median 1000 µs sits inside the
//! default range 859-1343 µs under load). The reliable AP findings
//! are allocation-side: +800 allocs (5101 vs 4301), peak live
//! +16 B (1,281,468 vs 1,281,452 B), gross bytes identical at the
//! quoted 3.19 MB precision; envelope split in the first AP run
//! measured 1909 ns/update.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    io::{Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::value::RawValue;
use teloxide_core::{
    prelude::Requester,
    types::{QuarantinedUpdate, Update, UpdateKind},
    Bot,
};

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);
static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static MAIN_THREAD_ID: OnceLock<thread::ThreadId> = OnceLock::new();

struct CountingAllocator;

/// True only inside a counting window on the captured main thread.
/// The `current_thread` runtime runs the client future on the main
/// thread, so loopback-server-thread allocations are excluded while
/// main-thread tokio/hyper client allocations are included.
fn counting_here() -> bool {
    COUNTING.load(Ordering::Relaxed)
        && MAIN_THREAD_ID.get().is_some_and(|id| *id == thread::current().id())
}

fn add_live(bytes: usize) {
    let new = LIVE_BYTES.fetch_add(bytes, Ordering::Relaxed) + bytes;
    let mut peak = PEAK_LIVE_BYTES.load(Ordering::Relaxed);
    while new > peak {
        match PEAK_LIVE_BYTES.compare_exchange_weak(peak, new, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => break,
            Err(current) => peak = current,
        }
    }
}

fn sub_live(bytes: usize) {
    // Saturating: frees of pre-window allocations must not underflow.
    let _ = LIVE_BYTES.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
        Some(current.saturating_sub(bytes))
    });
}

fn record_alloc(bytes: usize, succeeded: bool) {
    if succeeded && counting_here() {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(bytes, Ordering::Relaxed);
        add_live(bytes);
    }
}

fn record_dealloc(bytes: usize) {
    if counting_here() {
        sub_live(bytes);
    }
}

fn record_realloc(old_size: usize, new_size: usize, succeeded: bool) {
    if succeeded && counting_here() {
        // Gross bytes count the new size (pre-existing bench semantic);
        // live bytes adjust by the delta only.
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(new_size, Ordering::Relaxed);
        if new_size >= old_size {
            add_live(new_size - old_size);
        } else {
            sub_live(old_size - new_size);
        }
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        record_alloc(layout.size(), !pointer.is_null());
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        record_alloc(layout.size(), !pointer.is_null());
        pointer
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let result = unsafe { System.realloc(pointer, layout, new_size) };
        if pointer.is_null() {
            record_alloc(new_size, !result.is_null());
        } else {
            record_realloc(layout.size(), new_size, !result.is_null());
        }
        result
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        record_dealloc(layout.size());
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

/// Local envelope borrow mirroring only production's `ok`/`result`
/// `RawValue` borrow, to obtain the same result-array slice. The
/// production `RawUpdateResponse` is private; this is a stage-isolation
/// measuring aid, not a copy of production decode logic.
#[derive(serde::Deserialize)]
struct BenchEnvelope<'a> {
    ok: bool,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
}

/// The same split production performs: envelope parse, then
/// `serde_json::from_str::<Vec<&RawValue>>` over the result array.
fn split_result(body: &str) -> Vec<&RawValue> {
    let envelope: BenchEnvelope<'_> = serde_json::from_str(body).unwrap();
    assert!(envelope.ok);
    let result = envelope.result.expect("success envelope has result");
    serde_json::from_str::<Vec<&RawValue>>(result.get()).unwrap()
}

/// Pure decode micro-phase body (no HTTP): split, then
/// `serde_json::from_str::<Update>` per element with the production
/// `QuarantinedUpdate::new` fallback on error. Returns element count.
fn pure_decode_once(body: &str) -> usize {
    let raw_updates = split_result(body);
    let updates = raw_updates
        .into_iter()
        .map(|raw| match serde_json::from_str::<Update>(raw.get()) {
            Ok(update) => update,
            Err(_) => {
                let quarantined = QuarantinedUpdate::new(raw.to_owned()).unwrap();
                Update { id: quarantined.id(), kind: UpdateKind::Malformed(quarantined) }
            }
        })
        .collect::<Vec<_>>();
    let count = updates.len();
    black_box(updates);
    count
}

/// Envelope-split-alone timing body: envelope parse + borrowed
/// `Vec<&RawValue>` split, no per-element decode.
fn pure_envelope_once(body: &str) -> usize {
    let raw_updates = split_result(body);
    let count = raw_updates.len();
    black_box(raw_updates);
    count
}

fn time_pure_reps<F: FnMut(&str) -> usize>(body: &str, reps: usize, mut f: F) -> u128 {
    assert_eq!(f(body), body.matches("\"update_id\"").count());
    let mut samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let started = Instant::now();
        let count = f(black_box(body));
        black_box(count);
        samples.push(started.elapsed().as_nanos());
    }
    median(samples)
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
    // Capture before any counting window opens; the allocator filters
    // on this thread so the loopback server thread is excluded.
    let _ = MAIN_THREAD_ID.set(thread::current().id());
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    println!(
        "workload,batch,reps,median_ns_per_call,ns_per_update,floor_subtracted_ns_per_update,\
         allocs_per_call,bytes_gross_per_call,peak_live_bytes,allocs_net_per_call,\
         bytes_gross_net_per_call,peak_live_net_bytes"
    );
    println!(
        "pure_decode,workload,batch,reps,median_ns_per_call,ns_per_update,\
         envelope_split_ns_per_call,envelope_split_ns_per_update,per_element_ns_per_call_est,\
         per_element_ns_per_update_est"
    );

    // Floor first: empty-result batch through the same HTTP path.
    let mut floor_median_ns: u128 = 0;
    let mut floor_allocs: usize = 0;
    let mut floor_bytes_gross: usize = 0;
    let mut floor_peak_live_bytes: usize = 0;

    let workloads: Vec<(&str, String, usize)> = vec![
        ("empty_floor", envelope(&[]), 30),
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

        // Allocation phase: one counted call (main thread only; see
        // header). Timing above ran with counting off.
        ALLOCATIONS.store(0, Ordering::Relaxed);
        BYTES.store(0, Ordering::Relaxed);
        LIVE_BYTES.store(0, Ordering::Relaxed);
        PEAK_LIVE_BYTES.store(0, Ordering::Relaxed);
        COUNTING.store(true, Ordering::SeqCst);
        let counted = run_once(&bot);
        COUNTING.store(false, Ordering::SeqCst);
        black_box(&counted);
        let allocs = ALLOCATIONS.load(Ordering::Relaxed);
        let bytes_gross = BYTES.load(Ordering::Relaxed);
        let peak_live_bytes = PEAK_LIVE_BYTES.load(Ordering::Relaxed);

        if name == "empty_floor" {
            floor_median_ns = median_ns;
            floor_allocs = allocs;
            floor_bytes_gross = bytes_gross;
            floor_peak_live_bytes = peak_live_bytes;
            println!(
                "# floor_median_ns={floor_median_ns},floor_allocs={floor_allocs},\
                 floor_bytes_gross={floor_bytes_gross},\
                 floor_peak_live_bytes={floor_peak_live_bytes}"
            );
        }
        // Net ns/update after subtracting the HTTP+envelope floor
        // median. The empty envelope's own parse is inside the floor;
        // the batch-size-dependent result-array split is not.
        let floor_subtracted_ns_per_update =
            median_ns.saturating_sub(floor_median_ns) / batch.max(1) as u128;
        println!(
            "{name},{batch},{reps},{median_ns},{},{floor_subtracted_ns_per_update},{allocs},\
             {bytes_gross},{peak_live_bytes},{},{},{}",
            median_ns / batch.max(1) as u128,
            allocs.saturating_sub(floor_allocs),
            bytes_gross.saturating_sub(floor_bytes_gross),
            peak_live_bytes.saturating_sub(floor_peak_live_bytes)
        );

        // Pure decode micro-phase (no HTTP; counting off). Skipped for
        // the empty floor batch (no elements to decode).
        if batch > 0 {
            let pure_ns = time_pure_reps(&body, reps, pure_decode_once);
            let envelope_ns = time_pure_reps(&body, reps, pure_envelope_once);
            let per_element_ns = pure_ns.saturating_sub(envelope_ns);
            println!(
                "pure_decode,{name},{batch},{reps},{pure_ns},{},{envelope_ns},{},{per_element_ns},\
                 {}",
                pure_ns / batch as u128,
                envelope_ns / batch as u128,
                per_element_ns / batch as u128
            );
        }
    }
}
