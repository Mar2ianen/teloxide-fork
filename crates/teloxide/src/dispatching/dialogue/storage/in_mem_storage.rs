use super::Storage;
use futures::future::BoxFuture;
use std::{collections::HashMap, sync::Arc};
use teloxide_core::types::ChatId;
use thiserror::Error;
use tokio::sync::Mutex;

/// An error returned from [`InMemStorage`].
#[derive(Debug, Error)]
pub enum InMemStorageError {
    /// Returned from [`InMemStorage::remove_dialogue`].
    #[error("row not found")]
    DialogueNotFound,
}

/// A dialogue storage based on [`std::collections::HashMap`].
///
/// ## Note
/// All your dialogues will be lost after you restart your bot. If you need to
/// store them somewhere on a drive, you should use e.g.
/// [`super::SqliteStorage`] or implement your own.
#[derive(Debug)]
pub struct InMemStorage<D> {
    map: Mutex<HashMap<ChatId, D>>,
}

impl<S> InMemStorage<S> {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { map: Mutex::new(HashMap::new()) })
    }
}

impl<D> Storage<D> for InMemStorage<D>
where
    D: Clone,
    D: Send + 'static,
{
    type Error = InMemStorageError;

    fn remove_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            let removed = self.map.lock().await.remove(&chat_id);
            removed.map_or(Err(InMemStorageError::DialogueNotFound), |_| Ok(()))
        })
    }

    fn update_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
        dialogue: D,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            // User-defined Drop should not run while holding the storage lock.
            let replaced = self.map.lock().await.insert(chat_id, dialogue);
            drop(replaced);
            Ok(())
        })
    }

    fn get_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<Option<D>, Self::Error>> {
        Box::pin(async move { Ok(self.map.lock().await.get(&chat_id).map(ToOwned::to_owned)) })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicU8, Ordering},
        Weak,
    };

    use super::*;

    const NOT_DROPPED: u8 = 0;
    const DROPPED_UNDER_LOCK: u8 = 1;
    const DROPPED_AFTER_UNLOCK: u8 = 2;

    #[derive(Clone)]
    struct DropProbe {
        storage: Weak<InMemStorage<Self>>,
        observed: Arc<AtomicU8>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            if let Some(storage) = self.storage.upgrade() {
                let state = if storage.map.try_lock().is_ok() {
                    DROPPED_AFTER_UNLOCK
                } else {
                    DROPPED_UNDER_LOCK
                };
                self.observed.store(state, Ordering::Relaxed);
            }
        }
    }

    fn probe(storage: &Arc<InMemStorage<DropProbe>>) -> (DropProbe, Arc<AtomicU8>) {
        let observed = Arc::new(AtomicU8::new(NOT_DROPPED));
        (DropProbe { storage: Arc::downgrade(storage), observed: Arc::clone(&observed) }, observed)
    }

    #[tokio::test]
    async fn replacement_drops_old_dialogue_after_unlock() {
        let storage = InMemStorage::new();
        let chat = ChatId(1);
        let (old, old_drop) = probe(&storage);
        let (new, new_drop) = probe(&storage);
        Arc::clone(&storage).update_dialogue(chat, old).await.unwrap();
        Arc::clone(&storage).update_dialogue(chat, new).await.unwrap();

        assert_eq!(old_drop.load(Ordering::Relaxed), DROPPED_AFTER_UNLOCK);
        assert_eq!(new_drop.load(Ordering::Relaxed), NOT_DROPPED);
        assert!(Arc::ptr_eq(&storage.map.lock().await[&chat].observed, &new_drop));
    }

    #[tokio::test]
    async fn removal_drops_dialogue_after_unlock() {
        let storage = InMemStorage::new();
        let chat = ChatId(1);
        let (value, dropped) = probe(&storage);
        Arc::clone(&storage).update_dialogue(chat, value).await.unwrap();
        Arc::clone(&storage).remove_dialogue(chat).await.unwrap();

        assert_eq!(dropped.load(Ordering::Relaxed), DROPPED_AFTER_UNLOCK);
        assert!(!storage.map.lock().await.contains_key(&chat));
        assert!(matches!(
            storage.remove_dialogue(chat).await,
            Err(InMemStorageError::DialogueNotFound)
        ));
    }
}
