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
//! behavior).

use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

use teloxide::{
    dispatching::{MessageFilterExt, UpdateFilterExt},
    dptree,
    prelude::DependencyMap,
    types::{Message, PhotoSize, Update},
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

#[tokio::test]
#[ignore = "measurement harness for #405; run explicitly"]
async fn filter_projection_allocations() {
    let update = fixture_update();
    let photo_update = fixture_photo_update();
    let photo_only = fixture_photo_only_update();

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
        for _ in 0..20 {
            let deps = dptree::deps![source.clone()];
            // Constructing the future (and its handler) happens before
            // counting starts; only dispatch execution is counted.
            let future = dispatch(deps);
            ALLOCATIONS.store(0, Ordering::Relaxed);
            BYTES.store(0, Ordering::Relaxed);
            COUNTING.store(true, Ordering::SeqCst);
            future.await;
            COUNTING.store(false, Ordering::SeqCst);
            samples.push((ALLOCATIONS.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed)));
        }
        samples.sort_unstable();
        let (allocs, bytes) = samples[samples.len() / 2];
        eprintln!(
            "filter_projection_allocs,chain={label},median_allocs={allocs},median_bytes={bytes}"
        );
    }
}
