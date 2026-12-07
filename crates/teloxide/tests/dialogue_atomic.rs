#![cfg(feature = "atomic-dialogue-storage")]

mod atomic_dialogue;

use std::sync::{
    atomic::{AtomicU64, AtomicUsize, Ordering},
    Arc,
};

use futures::future::BoxFuture;

use teloxide::{
    dispatching::dialogue::{
        AtomicInitError, AtomicStorage, Dialogue, InMemStorage, Storage, TraceStorage,
    },
    types::ChatId,
};

#[tokio::test]
async fn in_memory_and_wrapped_erased_storage() {
    atomic_dialogue::assert_atomic_contract(InMemStorage::new()).await;
    atomic_dialogue::assert_atomic_contract(TraceStorage::new(InMemStorage::new()).erase_atomic())
        .await;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct State(u64);

static NEXT: AtomicU64 = AtomicU64::new(0);

impl Default for State {
    fn default() -> Self {
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

struct FirstReadsMeet {
    inner: Arc<InMemStorage<State>>,
    reads: AtomicUsize,
    barrier: tokio::sync::Barrier,
}

impl Storage<State> for FirstReadsMeet {
    type Error = <InMemStorage<State> as Storage<State>>::Error;

    fn remove_dialogue(
        self: Arc<Self>,
        chat: ChatId,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        self.inner.clone().remove_dialogue(chat)
    }

    fn update_dialogue(
        self: Arc<Self>,
        chat: ChatId,
        value: State,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        self.inner.clone().update_dialogue(chat, value)
    }

    fn get_dialogue(
        self: Arc<Self>,
        chat: ChatId,
    ) -> BoxFuture<'static, Result<Option<State>, Self::Error>> {
        Box::pin(async move {
            let value = self.inner.clone().get_dialogue(chat).await?;
            if self.reads.fetch_add(1, Ordering::Relaxed) < 2 {
                assert!(value.is_none(), "both initializers must observe an empty slot");
                self.barrier.wait().await;
            }
            Ok(value)
        })
    }
}

impl AtomicStorage<State> for FirstReadsMeet {
    fn insert_dialogue_if_absent(
        self: Arc<Self>,
        chat: ChatId,
        value: State,
    ) -> BoxFuture<'static, Result<bool, Self::Error>> {
        self.inner.clone().insert_dialogue_if_absent(chat, value)
    }
}

#[tokio::test]
async fn competing_initializers_agree_and_reads_are_lazy() {
    let storage = Arc::new(FirstReadsMeet {
        inner: InMemStorage::new(),
        reads: AtomicUsize::new(0),
        barrier: tokio::sync::Barrier::new(2),
    });
    let dialogue = Dialogue::<State, _>::new(storage, ChatId(7));
    let (a, b) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(dialogue.get_or_default_atomic(), dialogue.get_or_default_atomic())
    })
    .await
    .expect("both initializers must complete");
    let a = a.unwrap();
    assert_eq!(a, b.unwrap());
    assert_eq!(dialogue.get().await.unwrap(), Some(a.clone()));
    let before = NEXT.load(Ordering::Relaxed);
    assert_eq!(dialogue.get_or_default_atomic().await.unwrap(), a);
    assert_eq!(NEXT.load(Ordering::Relaxed), before);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Scenario {
    ReadError,
    ReadErrorAfterConflict,
    InsertError,
    LostToWinner,
    RemovedAfterConflict,
}

struct ControlledStorage {
    scenario: Scenario,
    reads: AtomicUsize,
    inserts: AtomicUsize,
}

impl ControlledStorage {
    fn new(scenario: Scenario) -> Arc<Self> {
        Arc::new(Self { scenario, reads: AtomicUsize::new(0), inserts: AtomicUsize::new(0) })
    }
}

impl Storage<u32> for ControlledStorage {
    type Error = Scenario;

    fn remove_dialogue(self: Arc<Self>, _: ChatId) -> BoxFuture<'static, Result<(), Self::Error>> {
        panic!("initialization must not remove state")
    }

    fn update_dialogue(
        self: Arc<Self>,
        _: ChatId,
        _: u32,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        panic!("initialization must not perform an unconditional update")
    }

    fn get_dialogue(
        self: Arc<Self>,
        _: ChatId,
    ) -> BoxFuture<'static, Result<Option<u32>, Self::Error>> {
        Box::pin(async move {
            let call = self.reads.fetch_add(1, Ordering::Relaxed);
            match (self.scenario, call) {
                (Scenario::ReadError, _) => Err(Scenario::ReadError),
                (Scenario::ReadErrorAfterConflict, 1) => Err(Scenario::ReadErrorAfterConflict),
                (Scenario::LostToWinner, 1) => Ok(Some(99)),
                _ => Ok(None),
            }
        })
    }
}

impl AtomicStorage<u32> for ControlledStorage {
    fn insert_dialogue_if_absent(
        self: Arc<Self>,
        _: ChatId,
        _: u32,
    ) -> BoxFuture<'static, Result<bool, Self::Error>> {
        Box::pin(async move {
            self.inserts.fetch_add(1, Ordering::Relaxed);
            match self.scenario {
                Scenario::InsertError => Err(Scenario::InsertError),
                _ => Ok(false),
            }
        })
    }
}

#[tokio::test]
async fn errors_and_conflict_do_not_retry_or_overwrite() {
    for scenario in [
        Scenario::ReadError,
        Scenario::ReadErrorAfterConflict,
        Scenario::InsertError,
        Scenario::LostToWinner,
        Scenario::RemovedAfterConflict,
    ] {
        let storage = ControlledStorage::new(scenario);
        let dialogue = Dialogue::new(storage.clone(), ChatId(1));
        let result = dialogue.get_or_default_atomic().await;
        let (reads, inserts) = match scenario {
            Scenario::ReadError => {
                assert!(matches!(result, Err(AtomicInitError::Storage(Scenario::ReadError))));
                (1, 0)
            }
            Scenario::ReadErrorAfterConflict => {
                assert!(matches!(
                    result,
                    Err(AtomicInitError::Storage(Scenario::ReadErrorAfterConflict))
                ));
                (2, 1)
            }
            Scenario::InsertError => {
                assert!(matches!(result, Err(AtomicInitError::Storage(Scenario::InsertError))));
                (1, 1)
            }
            Scenario::LostToWinner => {
                assert_eq!(result.unwrap(), 99);
                (2, 1)
            }
            Scenario::RemovedAfterConflict => {
                assert!(matches!(result, Err(AtomicInitError::ConcurrentRemoval)));
                (2, 1)
            }
        };
        assert_eq!(storage.reads.load(Ordering::Relaxed), reads);
        assert_eq!(storage.inserts.load(Ordering::Relaxed), inserts);
    }
}
