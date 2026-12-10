pub mod serializer;

mod in_mem_storage;
mod trace_storage;

#[cfg(feature = "redis-storage")]
mod redis_storage;

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
mod sqlite_storage;

#[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
mod postgres_storage;

use futures::future::BoxFuture;
use teloxide_core::types::ChatId;

pub use self::{
    in_mem_storage::{InMemStorage, InMemStorageError},
    trace_storage::TraceStorage,
};

#[cfg(feature = "redis-storage")]
pub use redis_storage::{RedisStorage, RedisStorageError};
pub use serializer::Serializer;
use std::sync::Arc;

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
pub use sqlite_storage::{SqliteStorage, SqliteStorageError};

#[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
pub use postgres_storage::{PostgresStorage, PostgresStorageError};

/// A storage with an erased error type.
pub type ErasedStorage<D> =
    dyn Storage<D, Error = Box<dyn std::error::Error + Send + Sync>> + Send + Sync;

/// A storage of dialogues.
///
/// You can implement this trait for a structure that communicates with a DB and
/// be sure that after you restart your bot, all the dialogues won't be lost.
///
/// `Storage` is used only to store dialogue states, i.e. it can't be used as a
/// generic database.
///
/// Currently we support the following storages out of the box:
///
/// - [`InMemStorage`] -- a storage based on [`std::collections::HashMap`].
/// - [`RedisStorage`] -- a Redis-based storage.
/// - [`SqliteStorage`] -- an SQLite-based persistent storage.
///
/// [`InMemStorage`]: crate::dispatching::dialogue::InMemStorage
/// [`RedisStorage`]: crate::dispatching::dialogue::RedisStorage
/// [`SqliteStorage`]: crate::dispatching::dialogue::SqliteStorage
pub trait Storage<D> {
    type Error;

    /// Removes a dialogue indexed by `chat_id`.
    ///
    /// If the dialogue indexed by `chat_id` does not exist, this function
    /// results in an error.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn remove_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static;

    /// Updates a dialogue indexed by `chat_id` with `dialogue`.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn update_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
        dialogue: D,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static;

    /// Returns the dialogue indexed by `chat_id`.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn get_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<Option<D>, Self::Error>>;

    /// Attempts safe recovery of the dialogue at `chat_id` as one
    /// backend action (#188 follow-up to the staged `enter` slice):
    ///
    /// - row absent → conditionally insert `fresh`
    ///   ([`DialogueRecovery::Recovered`]);
    /// - row present and decodable → [`DialogueRecovery::Existing`] with the
    ///   current value (a concurrent repair or winner);
    /// - row present but undecodable → conditionally replace exactly the
    ///   observed row version with `fresh` ([`DialogueRecovery::Recovered`]),
    ///   or report the now-current value if it changed underneath
    ///   ([`DialogueRecovery::Existing`]).
    ///
    /// The default implementation returns
    /// [`DialogueRecovery::Unsupported`]: plain `Storage` has no
    /// conditional-write primitive, and callers must not fall back to
    /// a blind upsert on that outcome. Implementations must make the
    /// absence check / version comparison and the write one indivisible
    /// operation on the key (including across connections); a
    /// read-then-write implementation violates this contract. An error
    /// or cancellation can leave the outcome unknown; callers must not
    /// blindly retry.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn recover_dialogue(
        self: Arc<Self>,
        _chat_id: ChatId,
        _fresh: D,
    ) -> BoxFuture<'static, Result<DialogueRecovery<D>, Self::Error>>
    where
        D: Clone + Send + 'static,
    {
        Box::pin(async move { Ok(DialogueRecovery::Unsupported) })
    }

    /// Erases [`Self::Error`] to [`std::error::Error`].
    #[must_use]
    fn erase(self: Arc<Self>) -> Arc<ErasedStorage<D>>
    where
        Self: Sized + Send + Sync + 'static,
        Self::Error: std::error::Error + Send + Sync + 'static,
    {
        Arc::new(Eraser(self))
    }
}

/// Outcome of [`Storage::recover_dialogue`].
#[derive(Debug, Clone, PartialEq)]
pub enum DialogueRecovery<D> {
    /// A decodable value is currently stored (a concurrent winner or
    /// repair); it was not overwritten.
    Existing(D),
    /// `fresh` was stored by this call (inserted on miss, or replaced a
    /// conditionally observed undecodable row).
    Recovered(D),
    /// The backend does not support conditional recovery.
    Unsupported,
}

/// An optional storage capability for atomic conditional insertion.
///
/// Implementations must perform the absence check and insertion as one
/// indivisible operation on the storage key, including across independent
/// connections to the same backend. A default read-then-write implementation
/// would violate this contract and is deliberately not provided.
#[cfg(feature = "atomic-dialogue-storage")]
pub trait AtomicStorage<D>: Storage<D> {
    /// Inserts `dialogue` only if no value is stored for `chat_id`.
    ///
    /// Returns true if inserted, false if a value already existed. Existing
    /// values are never replaced, even if they cannot be decoded. A candidate
    /// may be serialized before checking existence. An error or cancellation
    /// can leave the outcome unknown for a remote backend; no automatic retry
    /// is performed. A later update or removal may supersede a successful
    /// insertion.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn insert_dialogue_if_absent(
        self: Arc<Self>,
        chat_id: ChatId,
        dialogue: D,
    ) -> BoxFuture<'static, Result<bool, Self::Error>>
    where
        D: Send + 'static;

    /// Erases the error type while retaining the atomic capability.
    #[must_use]
    fn erase_atomic(self: Arc<Self>) -> Arc<ErasedAtomicStorage<D>>
    where
        Self: Sized + Send + Sync + 'static,
        Self::Error: std::error::Error + Send + Sync + 'static,
    {
        Arc::new(Eraser(self))
    }
}

/// A storage with an erased error type and atomic conditional insertion.
#[cfg(feature = "atomic-dialogue-storage")]
pub type ErasedAtomicStorage<D> =
    dyn AtomicStorage<D, Error = Box<dyn std::error::Error + Send + Sync>> + Send + Sync;

struct Eraser<S>(Arc<S>);

impl<D, S> Storage<D> for Eraser<S>
where
    S: Storage<D> + Send + Sync + 'static,
    S::Error: std::error::Error + Send + Sync + 'static,
{
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn remove_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(
            async move { Arc::clone(&self.0).remove_dialogue(chat_id).await.map_err(|e| e.into()) },
        )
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
            Arc::clone(&self.0).update_dialogue(chat_id, dialogue).await.map_err(|e| e.into())
        })
    }

    fn get_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<Option<D>, Self::Error>> {
        Box::pin(
            async move { Arc::clone(&self.0).get_dialogue(chat_id).await.map_err(|e| e.into()) },
        )
    }
}

#[cfg(feature = "atomic-dialogue-storage")]
impl<D, S> AtomicStorage<D> for Eraser<S>
where
    S: AtomicStorage<D> + Send + Sync + 'static,
    S::Error: std::error::Error + Send + Sync + 'static,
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
            Arc::clone(&self.0)
                .insert_dialogue_if_absent(chat_id, dialogue)
                .await
                .map_err(|e| e.into())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_erased() {
        let chat_id = ChatId(123);

        let erased = InMemStorage::new().erase();
        Arc::clone(&erased).update_dialogue(chat_id, 1).await.unwrap();
        assert_eq!(Arc::clone(&erased).get_dialogue(chat_id).await.unwrap().unwrap(), 1);
        Arc::clone(&erased).remove_dialogue(chat_id).await.unwrap();
        assert_eq!(Arc::clone(&erased).get_dialogue(chat_id).await.unwrap(), None);
    }
}
