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
/// Each chat id has its own entry lock: the global map lock is only held
/// to look up or insert the entry itself, never while running
/// user-defined `Clone`/`Drop` code for a dialogue. A slow or blocking
/// `Clone` therefore stalls only its own chat id, not unrelated keys
/// (#187). Snapshot semantics are unchanged: a read clones the value
/// that was current under that entry's lock, and updates replace the
/// entry value atomically under the same lock. Note that a `Clone`
/// implementation must still not re-enter the *same* chat id's dialogue
/// operation from within `clone()`.
#[derive(Debug)]
pub struct InMemStorage<D> {
    map: Mutex<HashMap<ChatId, Arc<Mutex<Option<D>>>>>,
}

impl<S> InMemStorage<S> {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { map: Mutex::new(HashMap::new()) })
    }

    async fn entry(&self, chat_id: ChatId) -> Arc<Mutex<Option<S>>> {
        use std::collections::hash_map::Entry;
        let mut map = self.map.lock().await;
        match map.entry(chat_id) {
            Entry::Occupied(entry) => entry.get().clone(),
            Entry::Vacant(entry) => entry.insert(Arc::new(Mutex::new(None))).clone(),
        }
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
            // Look up (never create) the entry, then take its value
            // under the entry lock. An empty slot means no dialogue was
            // ever stored (e.g. an update/insert future cancelled after
            // creating the entry but before filling it): that is
            // NotFound, not a successful removal.
            let entry = { self.map.lock().await.get(&chat_id).cloned() };
            let Some(entry) = entry else {
                return Err(InMemStorageError::DialogueNotFound);
            };
            let taken = entry.lock().await.take();
            // Evict the map entry only if it is still ours: a concurrent
            // update may have been handed a fresh entry for this chat id
            // meanwhile, and removing that one would orphan its value.
            {
                let mut map = self.map.lock().await;
                if let Some(current) = map.get(&chat_id) {
                    if Arc::ptr_eq(current, &entry) {
                        map.remove(&chat_id);
                    }
                }
            }
            match taken {
                // User-defined Drop runs at the end of this scope, after
                // both locks have been released.
                Some(_) => Ok(()),
                None => Err(InMemStorageError::DialogueNotFound),
            }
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
            let entry = self.entry(chat_id).await;
            let replaced = {
                let mut slot = entry.lock().await;
                slot.replace(dialogue)
            };
            // User-defined Drop runs after the entry lock is released.
            drop(replaced);
            Ok(())
        })
    }

    fn get_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<Option<D>, Self::Error>> {
        Box::pin(async move {
            let entry = { self.map.lock().await.get(&chat_id).cloned() };
            let Some(entry) = entry else {
                return Ok(None);
            };
            // Clone under only this entry's lock: unrelated chat ids
            // keep making progress while a slow user `Clone` runs.
            let cloned = entry.lock().await.clone();
            Ok(cloned)
        })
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
            let entry = self.entry(chat_id).await;
            let inserted = {
                let mut slot = entry.lock().await;
                if slot.is_none() {
                    *slot = Some(dialogue);
                    true
                } else {
                    false
                }
            };
            // On rejection the candidate drops here, after the entry
            // lock has been released.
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
                        Some(entry) => match entry.try_lock() {
                            Ok(slot) => match &*slot {
                                Some(current) => Observation::Present(current.revision),
                                None => Observation::Removed,
                            },
                            Err(_) => Observation::Locked,
                        },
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
        assert!(Arc::ptr_eq(
            &storage.map.lock().await[&chat].lock().await.as_ref().unwrap().observed,
            &new_drop
        ));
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

    #[tokio::test]
    async fn remove_from_empty_entry_is_not_found() {
        // An entry can exist without a stored dialogue when an
        // update/insert future was cancelled after creating the entry
        // slot but before filling it. Removing such a chat must report
        // DialogueNotFound (not Ok), evict the empty entry, and leave
        // later updates fully functional.
        let storage = InMemStorage::new();
        let chat = ChatId(7);
        let _entry = storage.entry(chat).await;
        assert!(storage.map.lock().await.contains_key(&chat));

        assert!(matches!(
            Arc::clone(&storage).remove_dialogue(chat).await,
            Err(InMemStorageError::DialogueNotFound)
        ));
        assert!(!storage.map.lock().await.contains_key(&chat));

        Arc::clone(&storage).update_dialogue(chat, 42).await.unwrap();
        assert_eq!(Arc::clone(&storage).get_dialogue(chat).await.unwrap(), Some(42));
        Arc::clone(&storage).remove_dialogue(chat).await.unwrap();
        assert!(matches!(
            Arc::clone(&storage).remove_dialogue(chat).await,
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
        assert!(Arc::ptr_eq(
            &storage.map.lock().await[&chat].lock().await.as_ref().unwrap().observed,
            &stored_drop
        ));
    }
    /// A dialogue whose `Clone` blocks until released, so tests can
    /// observe whether an unrelated chat id can progress meanwhile.
    type CloneGate =
        Arc<(ProbeMutex<Option<std::sync::mpsc::Receiver<()>>>, std::sync::mpsc::Sender<()>)>;

    #[derive(Debug)]
    struct BlockingClone {
        value: u8,
        gate: CloneGate,
    }

    impl Clone for BlockingClone {
        fn clone(&self) -> Self {
            if let Some(tx) = self.gate.0.lock().unwrap().as_ref().map(|_| self.gate.1.clone()) {
                let _ = tx.send(());
            }
            if let Some(rx) = self.gate.0.lock().unwrap().as_ref() {
                let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
            }
            Self { value: self.value, gate: Arc::clone(&self.gate) }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn slow_clone_blocks_only_its_own_chat_id() {
        let storage = InMemStorage::<BlockingClone>::new();
        let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let gate = Arc::new((ProbeMutex::new(Some(release_rx)), entered_tx.clone()));
        let slow = BlockingClone { value: 1, gate: Arc::clone(&gate) };
        let fast =
            BlockingClone { value: 2, gate: Arc::new((ProbeMutex::new(None), entered_tx.clone())) };

        storage.clone().update_dialogue(ChatId(1), slow).await.unwrap();
        storage.clone().update_dialogue(ChatId(2), fast).await.unwrap();

        let blocked_get = {
            let storage = Arc::clone(&storage);
            tokio::spawn(async move { storage.get_dialogue(ChatId(1)).await })
        };
        // Wait until the clone of chat 1's dialogue is actually running.
        entered_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("clone entered");

        // An unrelated chat id progresses despite the blocked clone.
        let other = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            storage.clone().get_dialogue(ChatId(2)),
        )
        .await
        .expect("unrelated chat id must not block behind another key's clone");
        assert_eq!(other.unwrap().unwrap().value, 2);

        release_tx.send(()).unwrap();
        assert_eq!(blocked_get.await.unwrap().unwrap().unwrap().value, 1);
    }
}
