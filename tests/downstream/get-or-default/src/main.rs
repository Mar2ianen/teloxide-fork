//! Downstream fixture for the legacy `Dialogue::get_or_default` contract.
//!
//! This crate stands outside the workspace and consumes `teloxide` through
//! path dependencies the way an external application would. It checks both
//! that a non-`Clone` state still compiles and that `get_or_default`
//! returns the value it stored (audit B5-D10 intentional semantic change:
//! one `Default` construction, returned == stored), even when the opt-in
//! atomic API is enabled.

use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
};

use teloxide::{
    dispatching::dialogue::{self, Dialogue, InMemStorage, Storage},
    types::ChatId,
};

type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

#[derive(Default)]
struct LegacyState;

struct EmptyStorage;

impl Storage<LegacyState> for EmptyStorage {
    type Error = Infallible;

    fn remove_dialogue(self: Arc<Self>, _chat_id: ChatId) -> BoxFut<Result<(), Self::Error>>
    where
        LegacyState: Send + 'static,
    {
        Box::pin(async { Ok(()) })
    }

    fn update_dialogue(
        self: Arc<Self>,
        _chat_id: ChatId,
        _dialogue: LegacyState,
    ) -> BoxFut<Result<(), Self::Error>>
    where
        LegacyState: Send + 'static,
    {
        Box::pin(async { Ok(()) })
    }

    fn get_dialogue(
        self: Arc<Self>,
        _chat_id: ChatId,
    ) -> BoxFut<Result<Option<LegacyState>, Self::Error>> {
        Box::pin(async { Ok(None) })
    }
}

/// Counts `Visits::default()` calls and makes each returned value distinct.
static DEFAULT_CALLS: AtomicU32 = AtomicU32::new(0);

/// A state for checking the observable behavior of the released method.
#[derive(Clone, Debug, PartialEq)]
struct Visits {
    count: u32,
}

impl Default for Visits {
    fn default() -> Self {
        Self { count: DEFAULT_CALLS.fetch_add(1, Ordering::SeqCst) + 1 }
    }
}

#[tokio::main]
async fn main() {
    // This call is the positive downstream compile check: LegacyState does
    // not implement Clone, and the released public bound is only `Default`.
    let dialogue = Dialogue::new(Arc::new(EmptyStorage), ChatId(1));
    dialogue.get_or_default().await.expect("the fixture storage cannot fail");

    let storage: Arc<InMemStorage<Visits>> = InMemStorage::new();
    let dialogue = dialogue::Dialogue::new(storage, ChatId(2));

    // Audit B5-D10 behavior change (accepted breaking semantics): the
    // stored default is read back and returned, so exactly one Default
    // is constructed and returned == stored even when Default is
    // nondeterministic. The D: Default bound is unchanged (the
    // non-Clone LegacyState compile check above still applies).
    let returned = dialogue.get_or_default().await.expect("in-memory storage cannot fail");
    assert_eq!(DEFAULT_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(returned, Visits { count: 1 });
    assert_eq!(
        dialogue.get().await.expect("in-memory storage cannot fail"),
        Some(Visits { count: 1 }),
    );

    // Existing states are returned unchanged without constructing a default.
    dialogue.update(Visits { count: 7 }).await.expect("in-memory storage cannot fail");
    let existing = dialogue.get_or_default().await.expect("in-memory storage cannot fail");
    assert_eq!(existing, Visits { count: 7 });
    assert_eq!(DEFAULT_CALLS.load(Ordering::SeqCst), 1);

    #[cfg(feature = "atomic-contract")]
    check_atomic_contract().await;
}

#[cfg(feature = "atomic-contract")]
async fn check_atomic_contract() {
    use teloxide::dispatching::dialogue::{AtomicStorage, ErasedAtomicStorage, TraceStorage};

    let storage: Arc<ErasedAtomicStorage<Visits>> =
        TraceStorage::new(InMemStorage::new()).erase_atomic();
    let dialogue = Dialogue::new(storage, ChatId(3));
    let before = DEFAULT_CALLS.load(Ordering::SeqCst);

    let initialized = dialogue.get_or_default_atomic().await.unwrap();
    assert_eq!(initialized, Visits { count: before + 1 });
    assert_eq!(dialogue.get().await.unwrap(), Some(initialized.clone()));
    assert_eq!(DEFAULT_CALLS.load(Ordering::SeqCst), before + 1);

    assert!(!dialogue.insert_if_absent(Visits { count: 99 }).await.unwrap());
    assert_eq!(dialogue.get_or_default_atomic().await.unwrap(), initialized);
    assert_eq!(DEFAULT_CALLS.load(Ordering::SeqCst), before + 1);
}
