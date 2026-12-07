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

    let (a, b) = tokio::join!(
        dialogue.insert_if_absent("first".to_owned()),
        dialogue.insert_if_absent("second".to_owned()),
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a, b, "exactly one conditional insertion must succeed");
    let winner = if a { "first" } else { "second" };
    assert_eq!(dialogue.get_or_default_atomic().await.unwrap(), winner);
    assert!(!dialogue.insert_if_absent("third".to_owned()).await.unwrap());
    assert_eq!(dialogue.get().await.unwrap().as_deref(), Some(winner));

    dialogue.exit().await.unwrap();
    assert_eq!(dialogue.get_or_default_atomic().await.unwrap(), "");
    assert_eq!(dialogue.get().await.unwrap().as_deref(), Some(""));
    dialogue.exit().await.unwrap();
    assert_eq!(dialogue.get().await.unwrap(), None);
}
