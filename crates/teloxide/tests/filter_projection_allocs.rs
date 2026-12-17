//! GOAL #405 measurement harness (ignored; run explicitly):
//! allocation counts for real `dptree` handler chains through
//! `Update::filter_message` + `Message` filters.
//!
//! Chains compared (separate text+reply and photo fixtures — a
//! message carrying both `text` and `photo` does not classify as a
//! known MessageKind):
//! - `message_only`: endpoint takes `Message` (DI extraction clone baseline)
//! - `filter_text`: endpoint takes `String` (baseline + text projection)
//! - `filter_photo`: endpoint takes `Vec<PhotoSize>` (baseline + vec
//!   projection)
//! - `filter_reply`: endpoint takes `Message` after the reply filter (legacy
//!   overwrite semantics: baseline + nested message projection)
//! - `filter_text_decline`: text filter on a photo-only message (endpoint not
//!   reached; baseline clone still paid)
//! - `filter_reply_deep`: reply filter on a depth-8 reply chain fixture
//!   (endpoint receives the first replied message)
//!
//! Allocation counting is process-global for this test binary and
//! includes tokio/dptree dispatch overhead equally on every chain.
//! Chain deltas include the extra filter layer (DI extraction of the
//! owned `Message`, projection, endpoint extraction of the projected
//! type), not the projection clone alone.
//!
//! Measured (2026-12-15, debug and release counts identical):
//! message_only 32 allocs/50,302 B; filter_text 44/51,406;
//! message_only_photo 32/31,000; filter_photo 52/32,376;
//! filter_reply 48/80,620 before the consuming projection and
//! 45/80,601 after; filter_text_decline 30/31,064. Conclusions:
//! the DI extraction clone (paid even on decline) dominates; the
//! text chain delta (+12) is mostly filter-layer overhead beyond the
//! single String projection clone; photo chain delta is ~+20 allocs
//! over its baseline; reply projection via move saves only
//! ~3 allocs in this harness because endpoint `Message` extraction
//! clones the replied message again — eliminating that last clone
//! needs dptree-side `Arc` injection, out of scope here. The
//! consuming reply projection is kept because it removes the
//! filter-side deep clone structurally at no semantic cost
//! (di_reply_collision pins legacy + typed + Unknown-metadata
//! behavior; Message::into_reply_to_message equivalence is pinned
//! directly in teloxide-core message tests).
//!
//! Throughput: the harness also records wall-clock median ns per
//! dispatch per chain (`median_ns_per_dispatch` in its output). Those
//! numbers are CANDIDATE-ONLY (post-change, release run): no base
//! throughput is claimed here. The before/after comparison recorded
//! above is the allocation delta (filter_reply 48 -> 45 allocs);
//! throughput before the change was not re-measured (no base checkout
//! was taken for this follow-up).

use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

use telorite::{
    dispatching::{MessageFilterExt, UpdateFilterExt},
    dptree,
    prelude::DependencyMap,
    types::{Message, PhotoSize, Update, UpdateKind},
};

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

const DATE: i64 = 1_569_518_829;

fn fixture_update() -> Update {
    // Text message with a reply (a message carrying both `text` and
    // `photo` does not classify as a known MessageKind).
    serde_json::from_value(serde_json::json!({
        "update_id": 1,
        "message": {
            "message_id": 100,
            "date": DATE,
            "chat": { "id": 1, "type": "private", "first_name": "Tester" },
            "from": { "id": 2, "is_bot": false, "first_name": "Tester" },
            "text": "hello projection",
            "reply_to_message": {
                "message_id": 50,
                "date": DATE,
                "chat": { "id": 1, "type": "private", "first_name": "Tester" },
                "from": { "id": 2, "is_bot": false, "first_name": "Tester" },
                "text": "replied",
            },
        },
    }))
    .expect("fixture must deserialize")
}

fn fixture_photo_update() -> Update {
    let photo = |id: &str| {
        serde_json::json!({
            "file_id": id, "file_unique_id": id, "width": 10, "height": 20,
            "file_size": 123,
        })
    };
    serde_json::from_value(serde_json::json!({
        "update_id": 1,
        "message": {
            "message_id": 100,
            "date": DATE,
            "chat": { "id": 1, "type": "private", "first_name": "Tester" },
            "from": { "id": 2, "is_bot": false, "first_name": "Tester" },
            "photo": [photo("p0"), photo("p1")],
        },
    }))
    .expect("fixture must deserialize")
}

fn fixture_photo_only_update() -> Update {
    serde_json::from_value(serde_json::json!({
        "update_id": 1,
        "message": {
            "message_id": 100,
            "date": DATE,
            "chat": { "id": 1, "type": "private", "first_name": "Tester" },
            "from": { "id": 2, "is_bot": false, "first_name": "Tester" },
            "photo": [{ "file_id": "p0", "file_unique_id": "p0", "width": 10, "height": 20 }],
        },
    }))
    .expect("fixture must deserialize")
}

/// Update whose message replies along a chain of the given depth:
/// outer message id = `depth`, each reply id decrements to 0.
fn fixture_deep_reply_update(depth: i32) -> Update {
    let base = |id: i32| {
        serde_json::json!({
            "message_id": id,
            "date": DATE,
            "chat": { "id": 1, "type": "private", "first_name": "Tester" },
            "from": { "id": 2, "is_bot": false, "first_name": "Tester" },
            "text": "deep",
        })
    };
    let mut message = base(0);
    for id in 1..=depth {
        let mut outer = base(id);
        outer["reply_to_message"] = message;
        message = outer;
    }
    serde_json::from_value(serde_json::json!({ "update_id": 1, "message": message }))
        .expect("deep fixture must deserialize")
}

fn fixture_no_reply_update() -> Update {
    serde_json::from_value(serde_json::json!({
        "update_id": 1,
        "message": {
            "message_id": 100,
            "date": DATE,
            "chat": { "id": 1, "type": "private", "first_name": "Tester" },
            "from": { "id": 2, "is_bot": false, "first_name": "Tester" },
            "text": "no reply",
        },
    }))
    .expect("fixture must deserialize")
}

/// Branching correctness (non-ignored): in a branching chain, a reply
/// routes to the `filter_reply_to_message` branch endpoint (receiving
/// the replied message, incl. through a depth-8 chain) and a reply-less
/// message falls through to the fallback endpoint.
#[tokio::test]
async fn filter_reply_branching_routes_reply_and_fallback() {
    use std::sync::{Arc, Mutex};

    let reply_seen: Arc<Mutex<Option<i32>>> = Arc::default();
    let fallback_seen: Arc<Mutex<Option<i32>>> = Arc::default();

    let reply_seen_branch = Arc::clone(&reply_seen);
    let reply_branch = dptree::entry()
        .chain(Update::filter_message())
        .chain(Message::filter_reply_to_message())
        .endpoint(move |msg: Message| {
            let seen = Arc::clone(&reply_seen_branch);
            async move { *seen.lock().unwrap() = Some(msg.id.0) }
        });

    let fallback_seen_branch = Arc::clone(&fallback_seen);
    // dptree 0.5.1 copies a terminal child's signature for
    // entry().branch(child); start with a message predicate so the
    // branch has a continuation (same pattern as di_reply_collision).
    let handler = dptree::filter(|update: Update| matches!(update.kind, UpdateKind::Message(_)))
        .branch(reply_branch)
        .endpoint(move |update: Update| {
            let seen = Arc::clone(&fallback_seen_branch);
            async move {
                let UpdateKind::Message(message) = update.kind else {
                    panic!("expected message fixture");
                };
                *seen.lock().unwrap() = Some(message.id.0);
            }
        });

    // Reply present: reply branch, endpoint receives the replied message.
    let _ = handler.clone().dispatch(dptree::deps![fixture_update()]).await;
    assert_eq!(*reply_seen.lock().unwrap(), Some(50));
    assert_eq!(*fallback_seen.lock().unwrap(), None);

    // No reply: fallback endpoint receives the original update.
    let _ = handler.clone().dispatch(dptree::deps![fixture_no_reply_update()]).await;
    assert_eq!(*reply_seen.lock().unwrap(), Some(50), "reply branch must be skipped");
    assert_eq!(*fallback_seen.lock().unwrap(), Some(100));

    // Deep reply chain (depth 8): reply branch receives id 7 (first reply).
    let _ = handler.dispatch(dptree::deps![fixture_deep_reply_update(8)]).await;
    assert_eq!(*reply_seen.lock().unwrap(), Some(7));
    assert_eq!(*fallback_seen.lock().unwrap(), Some(100), "deep reply must not fall back");
}

#[tokio::test]
#[ignore = "measurement harness for #405; run explicitly"]
async fn filter_projection_allocations() {
    let update = fixture_update();
    let photo_update = fixture_photo_update();
    let photo_only = fixture_photo_only_update();
    let deep_reply_update = fixture_deep_reply_update(8);

    // Each chain is boxed as an erased dispatch closure so all five
    // share one counting loop.
    type Dispatch<'a> = Box<
        dyn Fn(DependencyMap) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
            + Send
            + Sync
            + 'a,
    >;

    let seen = |label: &str| {
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        (label.to_owned(), counter)
    };
    let mut chains: Vec<(String, Dispatch, std::sync::Arc<std::sync::atomic::AtomicUsize>)> =
        Vec::new();
    {
        let (label, counter) = seen("message_only");
        let c = counter.clone();
        chains.push((
            label,
            Box::new(move |deps| {
                let c = c.clone();
                let handler = dptree::entry().chain(Update::filter_message()).endpoint(
                    move |msg: Message| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            black_box(msg.id.0);
                        }
                    },
                );
                Box::pin(async move {
                    let _ = handler.dispatch(deps).await;
                })
            }),
            counter,
        ));
    }
    {
        let (label, counter) = seen("filter_text");
        let c = counter.clone();
        chains.push((
            label,
            Box::new(move |deps| {
                let c = c.clone();
                let handler = dptree::entry()
                    .chain(Update::filter_message())
                    .chain(Message::filter_text())
                    .endpoint(move |text: String| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            black_box(text.len());
                        }
                    });
                Box::pin(async move {
                    let _ = handler.dispatch(deps).await;
                })
            }),
            counter,
        ));
    }
    {
        let (label, counter) = seen("message_only_photo");
        let c = counter.clone();
        chains.push((
            label,
            Box::new(move |deps| {
                let c = c.clone();
                let handler = dptree::entry().chain(Update::filter_message()).endpoint(
                    move |msg: Message| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            black_box(msg.id.0);
                        }
                    },
                );
                Box::pin(async move {
                    let _ = handler.dispatch(deps).await;
                })
            }),
            counter,
        ));
    }
    {
        let (label, counter) = seen("filter_photo");
        let c = counter.clone();
        chains.push((
            label,
            Box::new(move |deps| {
                let c = c.clone();
                let handler = dptree::entry()
                    .chain(Update::filter_message())
                    .chain(Message::filter_photo())
                    .endpoint(move |photo: Vec<PhotoSize>| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            black_box(photo.len());
                        }
                    });
                Box::pin(async move {
                    let _ = handler.dispatch(deps).await;
                })
            }),
            counter,
        ));
    }
    {
        let (label, counter) = seen("filter_reply");
        let c = counter.clone();
        chains.push((
            label,
            Box::new(move |deps| {
                let c = c.clone();
                let handler = dptree::entry()
                    .chain(Update::filter_message())
                    .chain(Message::filter_reply_to_message())
                    .endpoint(move |msg: Message| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            black_box(msg.id.0);
                        }
                    });
                Box::pin(async move {
                    let _ = handler.dispatch(deps).await;
                })
            }),
            counter,
        ));
    }
    {
        let (label, counter) = seen("filter_reply_deep");
        let c = counter.clone();
        chains.push((
            label,
            Box::new(move |deps| {
                let c = c.clone();
                let handler = dptree::entry()
                    .chain(Update::filter_message())
                    .chain(Message::filter_reply_to_message())
                    .endpoint(move |msg: Message| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            // Depth-8 fixture: first reply is id 7 and it in
                            // turn replies to id 6.
                            assert_eq!(msg.id.0, 7);
                            black_box(msg.reply_to_message().map(|reply| reply.id.0));
                        }
                    });
                Box::pin(async move {
                    let _ = handler.dispatch(deps).await;
                })
            }),
            counter,
        ));
    }
    {
        let (label, counter) = seen("filter_text_decline");
        let c = counter.clone();
        chains.push((
            label,
            Box::new(move |deps| {
                let c = c.clone();
                let handler = dptree::entry()
                    .chain(Update::filter_message())
                    .chain(Message::filter_text())
                    .endpoint(move |text: String| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            black_box(text.len());
                        }
                    });
                Box::pin(async move {
                    let _ = handler.dispatch(deps).await;
                })
            }),
            counter,
        ));
    }

    for (label, dispatch, counter) in &chains {
        let source = match label.as_str() {
            "filter_text_decline" => &photo_only,
            "filter_photo" | "message_only_photo" => &photo_update,
            "filter_reply_deep" => &deep_reply_update,
            _ => &update,
        };
        // Warm-up (not counted); endpoint reachability is asserted.
        dispatch(dptree::deps![source.clone()]).await;
        let reached = counter.load(Ordering::Relaxed);
        if label == "filter_text_decline" {
            assert_eq!(reached, 0, "{label}: decline must not reach endpoint");
        } else {
            assert_eq!(reached, 1, "{label}: endpoint must be reached exactly once in warm-up");
        }
        let mut samples = Vec::new();
        let mut durations_ns = Vec::new();
        for _ in 0..20 {
            let deps = dptree::deps![source.clone()];
            // Constructing the future (and its handler) happens before
            // counting starts; only dispatch execution is counted.
            let future = dispatch(deps);
            ALLOCATIONS.store(0, Ordering::Relaxed);
            BYTES.store(0, Ordering::Relaxed);
            COUNTING.store(true, Ordering::SeqCst);
            // Candidate-only throughput: wall-clock per dispatch execution
            // (see header; no base throughput claimed).
            let started = std::time::Instant::now();
            future.await;
            durations_ns.push(started.elapsed().as_nanos() as u64);
            COUNTING.store(false, Ordering::SeqCst);
            samples.push((ALLOCATIONS.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed)));
        }
        samples.sort_unstable();
        let (allocs, bytes) = samples[samples.len() / 2];
        durations_ns.sort_unstable();
        let median_ns = durations_ns[durations_ns.len() / 2];
        eprintln!(
            "filter_projection_allocs,chain={label},median_allocs={allocs},median_bytes={bytes},\
             median_ns_per_dispatch={median_ns}"
        );
    }
}
