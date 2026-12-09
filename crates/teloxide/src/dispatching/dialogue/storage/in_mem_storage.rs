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

#[cfg(feature = "atomic-dialogue-storage")]
impl<D> super::AtomicStorage<D> for InMemStorage<D>
where
    D: Clone + Send + 'static,
{
    fn insert_dialogue_if_absent(
        self: Arc<Self>,
        chat_id: ChatId,
        dialogue: D,
    ) -> BoxFuture<'static, Result<bool, Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            let inserted = {
                use std::collections::hash_map::Entry;
                let mut map = self.map.lock().await;
                match map.entry(chat_id) {
                    Entry::Vacant(entry) => {
                        entry.insert(dialogue);
                        true
                    }
                    Entry::Occupied(_) => false,
                }
            };
            Ok(inserted)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex as ProbeMutex, Weak};

    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    enum Observation {
        NotDropped,
        Locked,
        Present(u8),
        Removed,
    }

    #[derive(Clone)]
    struct DropProbe {
        storage: Weak<InMemStorage<Self>>,
        chat: ChatId,
        revision: u8,
        observed: Arc<ProbeMutex<Observation>>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            if let Some(storage) = self.storage.upgrade() {
                let state = match storage.map.try_lock() {
                    Ok(map) => match map.get(&self.chat) {
                        Some(current) => Observation::Present(current.revision),
                        None => Observation::Removed,
                    },
                    Err(_) => Observation::Locked,
                };
                *self.observed.lock().unwrap() = state;
            }
        }
    }

    fn probe(
        storage: &Arc<InMemStorage<DropProbe>>,
        chat: ChatId,
        revision: u8,
    ) -> (DropProbe, Arc<ProbeMutex<Observation>>) {
        let observed = Arc::new(ProbeMutex::new(Observation::NotDropped));
        (
            DropProbe {
                storage: Arc::downgrade(storage),
                chat,
                revision,
                observed: Arc::clone(&observed),
            },
            observed,
        )
    }

    #[tokio::test]
    async fn replacement_drops_old_dialogue_after_unlock() {
        let storage = InMemStorage::new();
        let chat = ChatId(1);
        let (old, old_drop) = probe(&storage, chat, 1);
        let (new, new_drop) = probe(&storage, chat, 2);
        Arc::clone(&storage).update_dialogue(chat, old).await.unwrap();
        Arc::clone(&storage).update_dialogue(chat, new).await.unwrap();

        assert_eq!(*old_drop.lock().unwrap(), Observation::Present(2));
        assert_eq!(*new_drop.lock().unwrap(), Observation::NotDropped);
        assert!(Arc::ptr_eq(&storage.map.lock().await[&chat].observed, &new_drop));
    }

    #[tokio::test]
    async fn removal_drops_dialogue_after_unlock() {
        let storage = InMemStorage::new();
        let chat = ChatId(1);
        let (value, dropped) = probe(&storage, chat, 1);
        Arc::clone(&storage).update_dialogue(chat, value).await.unwrap();
        Arc::clone(&storage).remove_dialogue(chat).await.unwrap();

        assert_eq!(*dropped.lock().unwrap(), Observation::Removed);
        assert!(!storage.map.lock().await.contains_key(&chat));
        assert!(matches!(
            storage.remove_dialogue(chat).await,
            Err(InMemStorageError::DialogueNotFound)
        ));
    }

    #[cfg(feature = "atomic-dialogue-storage")]
    #[tokio::test]
    async fn rejected_insert_drops_candidate_after_unlock() {
        use crate::dispatching::dialogue::AtomicStorage;

        let storage = InMemStorage::new();
        let chat = ChatId(1);
        let (stored, stored_drop) = probe(&storage, chat, 1);
        let (rejected, rejected_drop) = probe(&storage, chat, 2);

        assert!(Arc::clone(&storage).insert_dialogue_if_absent(chat, stored).await.unwrap());
        assert!(!Arc::clone(&storage).insert_dialogue_if_absent(chat, rejected).await.unwrap());

        assert_eq!(*rejected_drop.lock().unwrap(), Observation::Present(1));
        assert_eq!(*stored_drop.lock().unwrap(), Observation::NotDropped);
        assert!(Arc::ptr_eq(&storage.map.lock().await[&chat].observed, &stored_drop));
    }
}
