#![cfg(feature = "atomic-dialogue-storage")]

mod atomic_dialogue;

use std::sync::{
    atomic::{AtomicUsize, Ordering},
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

#[tokio::test]
async fn competing_initializers_agree_and_reads_are_lazy() {
    let storage = InMemStorage::new();
    atomic_dialogue::assert_competing_initializers(storage.clone(), storage, ChatId(7)).await;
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
