#![cfg(feature = "atomic-dialogue-storage")]

mod atomic_dialogue;

use std::sync::{atomic::{AtomicU64, Ordering}, Arc};

use teloxide::{
    dispatching::dialogue::{AtomicStorage, Dialogue, InMemStorage, TraceStorage},
    types::ChatId,
};

#[tokio::test]
async fn in_memory_and_wrapped_erased_storage() {
    atomic_dialogue::assert_atomic_contract(InMemStorage::new()).await;
    atomic_dialogue::assert_atomic_contract(TraceStorage::new(InMemStorage::new()).erase_atomic()).await;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct State(u64);

static NEXT: AtomicU64 = AtomicU64::new(0);

impl Default for State {
    fn default() -> Self {
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[tokio::test]
async fn competing_initializers_agree_and_reads_are_lazy() {
    let storage = InMemStorage::new();
    let dialogue = Dialogue::<State, _>::new(storage, ChatId(7));
    let (a, b) = tokio::join!(
        dialogue.get_or_default_atomic(),
        dialogue.get_or_default_atomic(),
    );
    let a = a.unwrap();
    assert_eq!(a, b.unwrap());
    assert_eq!(dialogue.get().await.unwrap(), Some(a.clone()));
    let before = NEXT.load(Ordering::Relaxed);
    assert_eq!(dialogue.get_or_default_atomic().await.unwrap(), a);
    assert_eq!(NEXT.load(Ordering::Relaxed), before);
}
