use std::{
    fmt::{self, Debug},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        Arc, Mutex,
    },
};

use futures::{channel::oneshot, future::BoxFuture};
use log::{Level, LevelFilter, Log, Metadata, Record};
use teloxide::{
    dispatching::dialogue::{Storage, TraceStorage},
    types::ChatId,
};

struct Capture {
    enabled: AtomicBool,
    records: Mutex<Vec<String>>,
}

impl Log for Capture {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() == Level::Trace
            && (!metadata.target().ends_with("::trace_storage") || self.enabled.load(Relaxed))
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            self.records.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

static LOGGER: Capture =
    Capture { enabled: AtomicBool::new(false), records: Mutex::new(Vec::new()) };

struct Dialogue(Arc<AtomicUsize>);

impl Debug for Dialogue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fetch_add(1, Relaxed);
        f.write_str("state\n  detail")
    }
}

#[derive(Default)]
struct Backend {
    writes: AtomicUsize,
    reads: AtomicUsize,
    removes: AtomicUsize,
    #[allow(dead_code, reason = "only read by the atomic-dialogue-storage block")]
    inserts: AtomicUsize,
    wait: Mutex<Option<oneshot::Receiver<()>>>,
}

impl Storage<Dialogue> for Backend {
    type Error = &'static str;

    fn remove_dialogue(self: Arc<Self>, _: ChatId) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            self.removes.fetch_add(1, Relaxed);
            Ok(())
        })
    }

    fn update_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
        _: Dialogue,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            self.writes.fetch_add(1, Relaxed);
            let wait = self.wait.lock().unwrap().take();
            if let Some(wait) = wait {
                wait.await.unwrap();
            }
            if chat_id == ChatId(2) {
                Err("write failed")
            } else {
                Ok(())
            }
        })
    }

    fn get_dialogue(
        self: Arc<Self>,
        _: ChatId,
    ) -> BoxFuture<'static, Result<Option<Dialogue>, Self::Error>> {
        Box::pin(async move {
            self.reads.fetch_add(1, Relaxed);
            Ok(None)
        })
    }
}

#[cfg(feature = "atomic-dialogue-storage")]
impl teloxide::dispatching::dialogue::AtomicStorage<Dialogue> for Backend {
    fn insert_dialogue_if_absent(
        self: Arc<Self>,
        _: ChatId,
        _: Dialogue,
    ) -> BoxFuture<'static, Result<bool, Self::Error>> {
        Box::pin(async move {
            self.inserts.fetch_add(1, Relaxed);
            Ok(true)
        })
    }
}

// This is the only test in its integration-test binary, so toggling the
// process-wide logger cannot race with another test.
#[tokio::test]
async fn updates_format_only_with_trace_and_log_only_success() {
    log::set_logger(&LOGGER).unwrap();
    log::set_max_level(LevelFilter::Trace);
    let formats = Arc::new(AtomicUsize::new(0));
    let backend = Arc::new(Backend::default());
    let storage = TraceStorage::new(backend.clone());

    storage.clone().update_dialogue(ChatId(1), Dialogue(formats.clone())).await.unwrap();
    assert_eq!(formats.load(Relaxed), 0);
    assert_eq!(backend.writes.load(Relaxed), 1);
    assert!(LOGGER.records.lock().unwrap().is_empty());

    let (release, wait) = oneshot::channel();
    *backend.wait.lock().unwrap() = Some(wait);
    let mut pending = storage.clone().update_dialogue(ChatId(3), Dialogue(formats.clone()));
    assert!(futures::poll!(&mut pending).is_pending());
    assert_eq!(backend.writes.load(Relaxed), 2);
    assert_eq!(formats.load(Relaxed), 0);
    LOGGER.enabled.store(true, Relaxed);
    release.send(()).unwrap();
    pending.await.unwrap();
    assert_eq!(formats.load(Relaxed), 0);
    assert!(LOGGER.records.lock().unwrap().is_empty());

    // Now reverse the transition: Teloxide prepares the record before the
    // write, but the filtering logger discards it when the write completes.
    let (release, wait) = oneshot::channel();
    *backend.wait.lock().unwrap() = Some(wait);
    let mut pending = storage.clone().update_dialogue(ChatId(4), Dialogue(formats.clone()));
    assert!(futures::poll!(&mut pending).is_pending());
    assert_eq!(backend.writes.load(Relaxed), 3);
    assert_eq!(formats.load(Relaxed), 1);
    LOGGER.enabled.store(false, Relaxed);
    release.send(()).unwrap();
    pending.await.unwrap();
    assert_eq!(formats.load(Relaxed), 1);
    assert!(LOGGER.records.lock().unwrap().is_empty());

    LOGGER.enabled.store(true, Relaxed);
    storage.clone().update_dialogue(ChatId(1), Dialogue(formats.clone())).await.unwrap();
    assert_eq!(formats.load(Relaxed), 2);
    assert_eq!(
        storage.clone().update_dialogue(ChatId(2), Dialogue(formats.clone())).await,
        Err("write failed"),
    );
    assert_eq!(formats.load(Relaxed), 3);
    assert_eq!(backend.writes.load(Relaxed), 5);

    // An accepting target cannot override the facade's global maximum level.
    log::set_max_level(LevelFilter::Info);
    storage.clone().update_dialogue(ChatId(5), Dialogue(formats.clone())).await.unwrap();
    assert_eq!(formats.load(Relaxed), 3);
    assert_eq!(backend.writes.load(Relaxed), 6);
    assert_eq!(*LOGGER.records.lock().unwrap(), ["Updated a dialogue #1: state\n  detail"]);

    // Execution-based logging semantics (see `TraceStorage` docs):
    // unpolled futures neither call the backend nor log.
    log::set_max_level(LevelFilter::Trace);
    LOGGER.records.lock().unwrap().clear();
    let writes_before = backend.writes.load(Relaxed);
    drop(storage.clone().get_dialogue(ChatId(910_001)));
    drop(storage.clone().remove_dialogue(ChatId(910_001)));
    drop(storage.clone().update_dialogue(ChatId(910_001), Dialogue(formats.clone())));
    assert_eq!(backend.writes.load(Relaxed), writes_before);
    assert_eq!(backend.reads.load(Relaxed), 0);
    assert_eq!(backend.removes.load(Relaxed), 0);
    assert!(LOGGER.records.lock().unwrap().is_empty());

    // Polled get/remove log their attempt exactly once.
    storage.clone().get_dialogue(ChatId(910_002)).await.unwrap();
    storage.clone().remove_dialogue(ChatId(910_002)).await.unwrap();
    assert_eq!(backend.reads.load(Relaxed), 1);
    assert_eq!(backend.removes.load(Relaxed), 1);
    assert_eq!(
        *LOGGER.records.lock().unwrap(),
        ["Requested a dialogue #910002", "Removing dialogue #910002"]
    );

    // A cancelled (dropped mid-flight) update does not claim success.
    let (release, wait) = oneshot::channel();
    *backend.wait.lock().unwrap() = Some(wait);
    let mut pending = storage.clone().update_dialogue(ChatId(910_005), Dialogue(formats.clone()));
    assert!(futures::poll!(&mut pending).is_pending());
    drop(pending);
    drop(release);
    assert!(
        !LOGGER.records.lock().unwrap().iter().any(|line| line.contains("910005")),
        "{:?}",
        LOGGER.records.lock().unwrap()
    );

    #[cfg(feature = "atomic-dialogue-storage")]
    {
        use teloxide::dispatching::dialogue::AtomicStorage as _;
        drop(storage.clone().insert_dialogue_if_absent(ChatId(910_006), Dialogue(formats.clone())));
        assert_eq!(backend.inserts.load(Relaxed), 0);
        assert!(storage
            .clone()
            .insert_dialogue_if_absent(ChatId(910_007), Dialogue(formats.clone()))
            .await
            .unwrap());
        assert_eq!(backend.inserts.load(Relaxed), 1);
        assert!(
            LOGGER.records.lock().unwrap().iter().any(|line| line.contains("inserted=true")),
            "{:?}",
            LOGGER.records.lock().unwrap()
        );
    }
}
