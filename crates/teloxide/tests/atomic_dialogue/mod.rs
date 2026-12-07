use std::{fmt::Debug, sync::Arc};

use teloxide::{
    dispatching::dialogue::{AtomicStorage, Dialogue},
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
