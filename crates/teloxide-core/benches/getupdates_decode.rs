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
//! inserted into the live tracker (the runtime is
//! `new_current_thread`, so the client future runs on the main
//! thread; the loopback server thread is a separate thread and is
//! excluded). Allocations the client stack makes on other threads,
//! if any, are not inserted; tokio/hyper work that runs on the main
//! thread is included. `bytes_per_call` is GROSS allocated bytes
//! (realloc counted at the new size, main thread only);
//! `peak_live_bytes` is a distinct metric with exact window-ownership
//! semantics: the tracker is a pointer set (`ptr -> tracked size`)
//! of storage allocated during the counting window, reset at window
//! open, and `live_bytes`/`peak_live_bytes` are derived from set
//! membership (insert on alloc, remove subtracting the tracked size
//! on dealloc). Frees of pre-window allocations never affect the
//! counters (their pointers are not in the set). Removal (dealloc,
//! and the old-pointer side of realloc) applies regardless of the
//! freeing/reallocating thread while counting is on, so cross-thread
//! ownership transfers out of the window are handled; insertions
//! remain main-thread only. A successful realloc of a pre-window
//! (untracked) object inserts the new pointer tracked at the new
//! size — the definition is "storage (re)allocated in window" — so a
//! later free of that pointer subtracts the full new size. The
//! tracker is regression-checked deterministically by the
//! `BENCH_SELFCHECK=1` mode of this binary (synthetic pointers
//! through the tracker API only; prints PASS/FAIL per scenario and
//! exits non-zero on failure).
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
//! Phase-attributed corrected-accounting rerun, 2026-12-15, release,
//! median of 30, two runs back to back (loadavg ~6.6 on 20 cores;
//! absolute times load-dependent). Window-owned pointer-set
//! counting (above). Floor (empty result): 50.2/74.1 µs median,
//! 83/81 allocs, gross 58,026/57,994 B, peak live 42,551 B both runs.
//! - text100: HTTP 556/525 µs; floor-subtracted 5061/4505 ns/update; pure full
//!   4279/4268 ns/update, of which envelope split alone 764/763 ns/update
//!   (MEASURED ~18% of pure; per-element est. 3514/3504). 4301 allocs both
//!   runs, gross 3,190,883 B, peak live 1,281,452 B both runs — byte-identical
//!   to the superseded saturating-counter heavy-load run (loadavg ~27), whose
//!   peaks these reruns reproduce exactly (the old bias did not bite before the
//!   peak on these workloads; the conclusions below are unchanged).
//! - service100: HTTP 1082/1010 µs; floor-subtracted 10320/9356 ns/update; pure
//!   6836/6076, envelope 942/819 ns/update (~14% of pure, measured); 7501
//!   allocs, gross 4,545,883 B, peak live 2,271,981 B both runs.
//! - nested depth8 (batch1): pure 70141/57298 ns, envelope 4348/3557 ns (~6% of
//!   pure, measured); 1048 allocs, gross 254,543 B, peak live 98,465 B both
//!   runs.
//! - nested depth32 (batch1): pure 552616/502172 ns, envelope 11662/11341 ns
//!   (~2% of pure, measured); 9588/9589 allocs, gross 1,508,035/1,499,883 B,
//!   peak live 456,166 B both runs.
//! - malformed-mix100 (10% quarantined, asserted): floor-subtracted 3264/2984
//!   ns/update; pure 2954/2923 — cheaper than all-valid text100 pure. The
//!   malformed_mix delta does not isolate quarantine construction cost: it
//!   conflates skipped `MessageKind` dispatch for failed elements, the partial
//!   parse error, the `strict_update_id` scan inside `QuarantinedUpdate::new`,
//!   and the raw clone. 4131 allocs, gross 3,149,315 B, peak live 1,282,112 B
//!   both runs.
//!
//! Envelope share of the full HTTP call is only INFERRED (pure
//! envelope-split time divided by the HTTP median, a cross-phase
//! ratio under load); the envelope share of pure decode above is
//! measured. Batch1 floor-subtracted timing figures are noisy under
//! load (differences of two similar medians).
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
//! for this bench target; corrected-accounting rerun loadavg ~6.5):
//! an earlier pure-phase reading of 10419 ns/update (+~60% vs
//! then-default 6550/6470) did NOT reproduce on re-review
//! interleaved A/B (AP 4724 vs default 4736 ns/update; the default
//! itself swung 6518 -> 4736 between runs), and the sequential
//! corrected rerun (AP pure text100 4614/4730 vs default 4268/4279
//! ns/update) is likewise not isolable given run-to-run pure-time
//! swings of that size, so the AP pure-time effect remains
//! inconclusive, as does the HTTP-level effect (AP text100 median
//! 571/563 µs vs default 556/525 µs in the sequential reruns). The
//! reliable AP findings are allocation-side, re-verified with the
//! fixed pointer-set accounting (identical in both AP runs):
//! +800 allocs (5101 vs 4301), peak live +16 B (1,281,468 vs
//! 1,281,452 B), gross bytes +7,892 B (3,198,775 vs 3,190,883 B,
//! +0.25%); envelope split AP 764/766 ns/update, matching default
//! 764/763.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    collections::HashMap,
    hint::black_box,
    io::{Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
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
static MAIN_THREAD_ID: OnceLock<thread::ThreadId> = OnceLock::new();

/// Window-owned live-allocation tracker: a pointer set of storage
/// allocated during the counting window, mapping each tracked
/// pointer to its tracked size. `live_bytes`/`peak_live_bytes` are
/// derived purely from set membership, so frees of pre-window
/// pointers are no-ops and can never corrupt the peak (the defect
/// this replaces: a saturating global counter subtracted pre-window
/// frees from window live bytes). Factored as a plain struct so the
/// `BENCH_SELFCHECK=1` mode can exercise it directly, without the
/// global allocator or timing.
struct LiveTracker {
    sizes: HashMap<usize, usize>,
    live_bytes: usize,
    peak_live_bytes: usize,
}

impl LiveTracker {
    fn new() -> Self {
        Self { sizes: HashMap::new(), live_bytes: 0, peak_live_bytes: 0 }
    }

    fn reset(&mut self) {
        self.sizes.clear();
        self.live_bytes = 0;
        self.peak_live_bytes = 0;
    }

    fn live_bytes(&self) -> usize {
        self.live_bytes
    }

    fn peak_live_bytes(&self) -> usize {
        self.peak_live_bytes
    }

    fn is_tracked(&self, ptr: usize) -> bool {
        self.sizes.contains_key(&ptr)
    }

    fn tracked_size(&self, ptr: usize) -> Option<usize> {
        self.sizes.get(&ptr).copied()
    }

    fn insert_tracked(&mut self, ptr: usize, size: usize) {
        if ptr == 0 {
            return;
        }
        if let Some(previous) = self.sizes.insert(ptr, size) {
            self.live_bytes = self.live_bytes.saturating_sub(previous);
        }
        self.live_bytes = self.live_bytes.saturating_add(size);
        self.peak_live_bytes = self.peak_live_bytes.max(self.live_bytes);
    }

    /// Record a successful allocation made during the window.
    fn handle_alloc(&mut self, ptr: usize, size: usize) {
        self.insert_tracked(ptr, size);
    }

    /// Record a deallocation: only a tracked pointer affects the
    /// counters, subtracting its tracked size (not the layout size
    /// passed to `dealloc`, so accounting stays exact even if the
    /// caller presents a different layout). Untracked pointers
    /// (pre-window or other-thread allocations) are no-ops.
    fn handle_dealloc(&mut self, ptr: usize) {
        if let Some(size) = self.sizes.remove(&ptr) {
            self.live_bytes = self.live_bytes.saturating_sub(size);
        }
    }

    /// Record a realloc outcome. `new_ptr` is `Some` on success and
    /// `None` on failure; a null `old_ptr` is treated as an alloc.
    /// - Tracked old pointer, success: remove the old pointer and insert the
    ///   new pointer at `new_size` (live adjusts by the delta; the old tracked
    ///   size is authoritative).
    /// - Untracked (pre-window) old pointer, success: insert the new pointer
    ///   tracked at `new_size` — the definition is "storage (re)allocated in
    ///   window" — so a later free of the new pointer subtracts the full new
    ///   size.
    /// - Failure (`None`): tracking is unchanged; a tracked old allocation is
    ///   still valid and stays tracked at its old size.
    fn handle_realloc(&mut self, old_ptr: usize, new_ptr: Option<usize>, new_size: usize) {
        let Some(new_ptr) = new_ptr.filter(|ptr| *ptr != 0) else {
            return;
        };
        if old_ptr != 0 {
            self.handle_dealloc(old_ptr);
        }
        self.insert_tracked(new_ptr, new_size);
    }
}

static LIVE_TRACKER: std::sync::LazyLock<Mutex<LiveTracker>> =
    std::sync::LazyLock::new(|| Mutex::new(LiveTracker::new()));

thread_local! {
    /// Reentrancy guard: while a thread holds/walks the tracker,
    /// allocations the tracker's own `HashMap` makes must neither be
    /// counted nor re-lock the (non-reentrant) mutex.
    static IN_LIVE_TRACKER: Cell<bool> = const { Cell::new(false) };
}

fn in_live_tracker() -> bool {
    // If TLS is already destroyed (thread teardown), treat as
    // active so we skip tracking instead of panicking in the
    // allocator.
    IN_LIVE_TRACKER.try_with(|cell| cell.get()).unwrap_or(true)
}

fn with_live_tracker<R>(f: impl FnOnce(&mut LiveTracker) -> R) -> Option<R> {
    if in_live_tracker() {
        return None;
    }
    let _ = IN_LIVE_TRACKER.try_with(|cell| cell.set(true));
    let result = {
        let mut tracker = LIVE_TRACKER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut tracker)
    };
    let _ = IN_LIVE_TRACKER.try_with(|cell| cell.set(false));
    Some(result)
}

fn reset_live_tracker() {
    let _ = with_live_tracker(LiveTracker::reset);
}

fn live_snapshot() -> (usize, usize) {
    with_live_tracker(|tracker| (tracker.live_bytes(), tracker.peak_live_bytes())).unwrap_or((0, 0))
}

struct CountingAllocator;

/// True only inside a counting window on the captured main thread.
/// The `current_thread` runtime runs the client future on the main
/// thread, so loopback-server-thread allocations are excluded while
/// main-thread tokio/hyper client allocations are included.
fn counting_here() -> bool {
    COUNTING.load(Ordering::Relaxed)
        && MAIN_THREAD_ID.get().is_some_and(|id| *id == thread::current().id())
}

/// Gross counters (alloc count, gross bytes) keep their existing
/// semantics: main thread only, realloc counted at the new size on
/// success. Live tracking additionally inserts the pointer.
fn record_alloc(ptr: usize, size: usize) {
    if ptr != 0 && counting_here() && !in_live_tracker() {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(size, Ordering::Relaxed);
        let _ = with_live_tracker(|tracker| tracker.handle_alloc(ptr, size));
    }
}

/// Removal applies regardless of the freeing thread while counting
/// is on (cross-thread ownership); untracked pointers are no-ops
/// inside the tracker.
fn record_dealloc(ptr: usize) {
    if ptr != 0 && COUNTING.load(Ordering::Relaxed) && !in_live_tracker() {
        let _ = with_live_tracker(|tracker| tracker.handle_dealloc(ptr));
    }
}

fn record_realloc(old_ptr: usize, new_ptr: Option<usize>, new_size: usize) {
    if !COUNTING.load(Ordering::Relaxed) || in_live_tracker() {
        return;
    }
    if counting_here() {
        // Main thread: gross semantics unchanged (count the new
        // size on success, including null-old treated as alloc),
        // plus the full tracker realloc semantics. On failure the
        // tracker call is a documented no-op.
        if new_ptr.is_some() {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(new_size, Ordering::Relaxed);
        }
        let _ = with_live_tracker(|tracker| tracker.handle_realloc(old_ptr, new_ptr, new_size));
    } else if new_ptr.is_some() {
        // Other thread: realloc-removal by set membership regardless
        // of thread, but no insertion (insertions are main-thread
        // only) and no gross counting. Failure leaves the tracked
        // old allocation untouched.
        let _ = with_live_tracker(|tracker| {
            if tracker.is_tracked(old_ptr) {
                tracker.handle_dealloc(old_ptr);
            }
        });
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            record_alloc(pointer as usize, layout.size());
        }
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if !pointer.is_null() {
            record_alloc(pointer as usize, layout.size());
        }
        pointer
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let result = unsafe { System.realloc(pointer, layout, new_size) };
        let new_ptr = if result.is_null() { None } else { Some(result as usize) };
        // A null old pointer is treated as an alloc by the tracker;
        // a null result is failure and leaves tracking unchanged.
        record_realloc(pointer as usize, new_ptr, new_size);
        result
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        record_dealloc(pointer as usize);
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

/// Synthetic self-checks for the window-owned live tracker
/// (`BENCH_SELFCHECK=1` mode). These exercise `LiveTracker`
/// directly with synthetic pointers — never the global allocator or
/// timing — so the results are deterministic.
fn run_selfchecks() -> i32 {
    // Reviewer example with exact numbers: 100 B live before the
    // window (untracked), +80 B alloc in window, free of the
    // pre-window 100 B allocation must be a no-op (the old
    // saturating counter dropped live to 0 here), then +40 B alloc
    // brings window live bytes to exactly 120.
    fn reviewer_example() -> bool {
        let mut tracker = LiveTracker::new();
        let (pre_window, first, second) = (0x1000_usize, 0x2000_usize, 0x3000_usize);
        tracker.handle_alloc(first, 80);
        let after_alloc = tracker.live_bytes() == 80 && tracker.peak_live_bytes() == 80;
        tracker.handle_dealloc(pre_window);
        let after_pre_window_free = tracker.live_bytes() == 80 && tracker.peak_live_bytes() == 80;
        tracker.handle_alloc(second, 40);
        after_alloc
            && after_pre_window_free
            && tracker.live_bytes() == 120
            && tracker.peak_live_bytes() == 120
            && tracker.is_tracked(first)
            && tracker.is_tracked(second)
            && !tracker.is_tracked(pre_window)
    }

    // Realloc of a tracked pointer: grow in place, then shrink to a
    // new pointer; live follows the tracked sizes, peak retains the
    // high-water mark, and the old pointer is no longer tracked.
    fn realloc_tracked_grow_shrink() -> bool {
        let mut tracker = LiveTracker::new();
        let (first, second) = (0x1000_usize, 0x2000_usize);
        tracker.handle_alloc(first, 100);
        tracker.handle_realloc(first, Some(first), 150);
        let grown = tracker.live_bytes() == 150
            && tracker.peak_live_bytes() == 150
            && tracker.tracked_size(first) == Some(150);
        tracker.handle_realloc(first, Some(second), 60);
        let shrunk = tracker.live_bytes() == 60
            && tracker.peak_live_bytes() == 150
            && tracker.tracked_size(second) == Some(60)
            && !tracker.is_tracked(first);
        tracker.handle_dealloc(second);
        grown && shrunk && tracker.live_bytes() == 0 && tracker.peak_live_bytes() == 150
    }

    // Realloc of a pre-window (untracked) object: on success the new
    // storage is tracked at the full new size (storage
    // (re)allocated in window), a later free subtracts that full
    // size, and freeing a never-tracked pointer is a no-op.
    fn realloc_pre_window_object() -> bool {
        let mut tracker = LiveTracker::new();
        let (pre_window, new_ptr, never_tracked) = (0x1000_usize, 0x2000_usize, 0xdead_usize);
        tracker.handle_realloc(pre_window, Some(new_ptr), 70);
        let tracked_at_new_size = tracker.live_bytes() == 70
            && tracker.peak_live_bytes() == 70
            && tracker.tracked_size(new_ptr) == Some(70)
            && !tracker.is_tracked(pre_window);
        tracker.handle_dealloc(new_ptr);
        let freed_full_new_size = tracker.live_bytes() == 0;
        tracker.handle_dealloc(never_tracked);
        tracked_at_new_size
            && freed_full_new_size
            && tracker.live_bytes() == 0
            && tracker.peak_live_bytes() == 70
            && !tracker.is_tracked(never_tracked)
    }

    // Cross-thread free of a main-thread-tracked pointer: a `Box`
    // allocated on the main thread is sent to a spawned thread,
    // which drops it; the tracker removal is performed via the
    // tracker API directly on that thread against the shared
    // tracker, for determinism (the global allocator's counting is
    // off here). Removal must work regardless of freeing thread.
    fn cross_thread_free() -> bool {
        let boxed = Box::new([0_u8; 50]);
        let ptr = boxed.as_ptr() as usize;
        let shared = Arc::new(Mutex::new(LiveTracker::new()));
        shared.lock().unwrap().handle_alloc(ptr, 50);
        let registered = shared.lock().unwrap().live_bytes() == 50;
        let thread_shared = Arc::clone(&shared);
        let handle = thread::spawn(move || {
            drop(boxed);
            thread_shared.lock().unwrap().handle_dealloc(ptr);
        });
        handle.join().is_ok() && registered && {
            let tracker = shared.lock().unwrap();
            tracker.live_bytes() == 0 && tracker.peak_live_bytes() == 50 && !tracker.is_tracked(ptr)
        }
    }

    // Realloc failure at tracker level (`new_ptr == None`): tracked
    // and untracked state is left completely unchanged, including
    // for a null old pointer treated as a failed alloc.
    fn realloc_failure_leaves_state_unchanged() -> bool {
        let mut tracker = LiveTracker::new();
        let (tracked_ptr, untracked_ptr) = (0x1000_usize, 0x2000_usize);
        tracker.handle_alloc(tracked_ptr, 100);
        tracker.handle_realloc(tracked_ptr, None, 999);
        tracker.handle_realloc(untracked_ptr, None, 999);
        tracker.handle_realloc(0, None, 999);
        let unchanged = tracker.live_bytes() == 100
            && tracker.peak_live_bytes() == 100
            && tracker.tracked_size(tracked_ptr) == Some(100)
            && !tracker.is_tracked(untracked_ptr);
        tracker.handle_dealloc(tracked_ptr);
        unchanged && tracker.live_bytes() == 0 && tracker.peak_live_bytes() == 100
    }

    type CheckFn = fn() -> bool;
    let scenarios: [(&str, CheckFn); 5] = [
        ("reviewer_example_pre_window_free", reviewer_example),
        ("realloc_tracked_grow_shrink", realloc_tracked_grow_shrink),
        ("realloc_pre_window_object", realloc_pre_window_object),
        ("cross_thread_free", cross_thread_free),
        ("realloc_failure_unchanged", realloc_failure_leaves_state_unchanged),
    ];
    let mut failures = 0;
    for (name, check) in scenarios {
        let ok = check();
        println!("SELFCHECK {name}: {}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            failures += 1;
        }
    }
    if failures > 0 {
        eprintln!("SELFCHECK: {failures} scenario(s) FAILED");
        1
    } else {
        println!("SELFCHECK: all scenarios PASS");
        0
    }
}

fn main() {
    // Synthetic tracker self-check mode: deterministic, no bench run.
    if std::env::var_os("BENCH_SELFCHECK").is_some_and(|value| value == "1") {
        std::process::exit(run_selfchecks());
    }
    // Initialize the TLS reentrancy guard before any counting
    // window opens on this thread.
    let _ = IN_LIVE_TRACKER.try_with(|cell| cell.set(false));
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
        reset_live_tracker();
        COUNTING.store(true, Ordering::SeqCst);
        let counted = run_once(&bot);
        COUNTING.store(false, Ordering::SeqCst);
        black_box(&counted);
        let allocs = ALLOCATIONS.load(Ordering::Relaxed);
        let bytes_gross = BYTES.load(Ordering::Relaxed);
        let (_live_bytes_at_close, peak_live_bytes) = live_snapshot();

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
