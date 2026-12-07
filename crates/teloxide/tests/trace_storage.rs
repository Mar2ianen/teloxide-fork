use std::{
    fmt::{self, Debug},
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Arc, Mutex,
    },
};

use futures::future::BoxFuture;
use log::{Level, LevelFilter, Log, Metadata, Record};
use teloxide::{
    dispatching::dialogue::{Storage, TraceStorage},
    types::ChatId,
};

struct Capture(Mutex<Vec<String>>);

impl Log for Capture {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() == Level::Trace
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            self.0.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

static LOGGER: Capture = Capture(Mutex::new(Vec::new()));

struct Dialogue(Arc<AtomicUsize>);

impl Debug for Dialogue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fetch_add(1, Relaxed);
        f.write_str("state\n  detail")
    }
}

#[derive(Default)]
struct Backend(AtomicUsize);

impl Storage<Dialogue> for Backend {
    type Error = &'static str;

    fn remove_dialogue(self: Arc<Self>, _: ChatId) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async { Ok(()) })
    }

    fn update_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
        _: Dialogue,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            self.0.fetch_add(1, Relaxed);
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
        Box::pin(async { Ok(None) })
    }
}

// This is the only test in its integration-test binary, so toggling the
// process-wide logger cannot race with another test.
#[tokio::test]
async fn updates_format_only_with_trace_and_log_only_success() {
    log::set_logger(&LOGGER).unwrap();
    log::set_max_level(LevelFilter::Off);
    let formats = Arc::new(AtomicUsize::new(0));
    let backend = Arc::new(Backend::default());
    let storage = TraceStorage::new(backend.clone());

    storage.clone().update_dialogue(ChatId(1), Dialogue(formats.clone())).await.unwrap();
    assert_eq!(formats.load(Relaxed), 0);
    assert_eq!(backend.0.load(Relaxed), 1);
    assert!(LOGGER.0.lock().unwrap().is_empty());

    log::set_max_level(LevelFilter::Trace);
    storage.clone().update_dialogue(ChatId(1), Dialogue(formats.clone())).await.unwrap();
    assert_eq!(formats.load(Relaxed), 1);
    assert_eq!(storage.update_dialogue(ChatId(2), Dialogue(formats)).await, Err("write failed"),);
    assert_eq!(backend.0.load(Relaxed), 3);
    assert_eq!(*LOGGER.0.lock().unwrap(), ["Updated a dialogue #1: state\n  detail"]);
}
