use std::{
    fmt::Debug,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, OnceLock,
    },
    time::Duration,
};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use tokio::sync::Barrier;

use teloxide::{
    dispatching::dialogue::{AtomicStorage, Dialogue, Storage},
    types::ChatId,
};

pub async fn assert_atomic_contract<S>(storage: Arc<S>)
where
    S: AtomicStorage<String> + ?Sized,
    S::Error: Debug,
{
    let chat = ChatId(1);
    let dialogue = Dialogue::new(storage.clone(), chat);
    assert_eq!(dialogue.get().await.unwrap(), None);

    // Construction and cancellation before polling must not write state.
    let unpolled = storage.clone().insert_dialogue_if_absent(chat, "cancelled".to_owned());
    drop(unpolled);
    assert_eq!(dialogue.get().await.unwrap(), None);

    let winner = assert_competing_insert(&dialogue, &dialogue).await;
    assert_eq!(dialogue.get_or_default_atomic().await.unwrap(), winner);
    assert!(!dialogue.insert_if_absent("third".to_owned()).await.unwrap());
    assert_eq!(dialogue.get().await.unwrap().as_deref(), Some(winner));

    dialogue.exit().await.unwrap();
    assert_eq!(dialogue.get_or_default_atomic().await.unwrap(), "");
    assert_eq!(dialogue.get().await.unwrap().as_deref(), Some(""));
    dialogue.exit().await.unwrap();
    assert_eq!(dialogue.get().await.unwrap(), None);
}

pub async fn assert_competing_insert<S>(
    first: &Dialogue<String, S>,
    second: &Dialogue<String, S>,
) -> &'static str
where
    S: AtomicStorage<String> + ?Sized,
    S::Error: Debug,
{
    assert_eq!(first.get().await.unwrap(), None);
    assert_eq!(second.get().await.unwrap(), None);

    let barrier = tokio::sync::Barrier::new(2);
    let (a, b) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(
            async {
                barrier.wait().await;
                first.insert_if_absent("first".to_owned()).await
            },
            async {
                barrier.wait().await;
                second.insert_if_absent("second".to_owned()).await
            },
        )
    })
    .await
    .expect("both conditional inserts must complete");
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a, b, "exactly one conditional insertion must succeed");
    let winner = if a { "first" } else { "second" };
    assert_eq!(first.get().await.unwrap().as_deref(), Some(winner));
    assert_eq!(second.get().await.unwrap().as_deref(), Some(winner));
    winner
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceState(u8);

tokio::task_local! {
    static DEFAULT_STATE: u8;
}

impl Default for RaceState {
    fn default() -> Self {
        Self(DEFAULT_STATE.get())
    }
}

// One wrapper per backend handle. Only the first successful GET is gated;
// any post-conflict GET is free to observe the real winning write.
struct FirstReadGate<S> {
    inner: Arc<S>,
    both_read: Arc<Barrier>,
    reads: AtomicUsize,
    inserted: OnceLock<bool>,
}

impl<S> FirstReadGate<S> {
    fn new(inner: Arc<S>, both_read: Arc<Barrier>) -> Arc<Self> {
        Arc::new(Self { inner, both_read, reads: AtomicUsize::new(0), inserted: OnceLock::new() })
    }
}

impl<S: Storage<RaceState> + Send + Sync + 'static> Storage<RaceState> for FirstReadGate<S> {
    type Error = S::Error;

    fn remove_dialogue(self: Arc<Self>, _: ChatId) -> BoxFuture<'static, Result<(), Self::Error>> {
        panic!("initialization must not remove state")
    }

    fn update_dialogue(
        self: Arc<Self>,
        _: ChatId,
        _: RaceState,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        panic!("initialization must not overwrite state")
    }

    fn get_dialogue(
        self: Arc<Self>,
        chat: ChatId,
    ) -> BoxFuture<'static, Result<Option<RaceState>, Self::Error>> {
        Box::pin(async move {
            let value = self.inner.clone().get_dialogue(chat).await?;
            if self.reads.fetch_add(1, Ordering::Relaxed) == 0 {
                assert!(value.is_none(), "both initializers must observe an empty slot");
                self.both_read.wait().await;
            }
            Ok(value)
        })
    }
}

impl<S: AtomicStorage<RaceState> + Send + Sync + 'static> AtomicStorage<RaceState>
    for FirstReadGate<S>
{
    fn insert_dialogue_if_absent(
        self: Arc<Self>,
        chat: ChatId,
        candidate: RaceState,
    ) -> BoxFuture<'static, Result<bool, Self::Error>> {
        Box::pin(async move {
            let inserted = self.inner.clone().insert_dialogue_if_absent(chat, candidate).await?;
            assert!(self.inserted.set(inserted).is_ok(), "an initializer must not retry");
            Ok(inserted)
        })
    }
}

pub async fn assert_competing_initializers<S>(first: Arc<S>, second: Arc<S>, chat: ChatId)
where
    S: AtomicStorage<RaceState> + Send + Sync + 'static,
    S::Error: Debug,
{
    let both_read = Arc::new(Barrier::new(2));
    let first_gate = FirstReadGate::new(first.clone(), both_read.clone());
    let second_gate = FirstReadGate::new(second.clone(), both_read);
    let a = Dialogue::new(first_gate.clone(), chat);
    let b = Dialogue::new(second_gate.clone(), chat);

    // Every contender has a different default, including when both futures
    // are polled on the same thread.
    let (a, b) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            DEFAULT_STATE.scope(1, a.get_or_default_atomic()),
            DEFAULT_STATE.scope(2, b.get_or_default_atomic()),
        )
    })
    .await
    .expect("both initializers must complete");
    let (a, b) = (a.unwrap(), b.unwrap());

    let a_inserted = *first_gate.inserted.get().expect("first insert");
    let b_inserted = *second_gate.inserted.get().expect("second insert");
    assert_ne!(a_inserted, b_inserted, "only one initializer may insert");
    assert_eq!(first_gate.reads.load(Ordering::Relaxed), if a_inserted { 1 } else { 2 });
    assert_eq!(second_gate.reads.load(Ordering::Relaxed), if b_inserted { 1 } else { 2 });

    let winner = RaceState(if a_inserted { 1 } else { 2 });
    assert_eq!(a, winner);
    assert_eq!(b, winner);
    let persisted = Dialogue::new(first, chat);
    assert_eq!(Dialogue::new(second, chat).get().await.unwrap(), Some(winner.clone()));
    // Outside DEFAULT_STATE.scope, constructing a default would panic.
    assert_eq!(persisted.get_or_default_atomic().await.unwrap(), winner);
    persisted.exit().await.unwrap();
}
