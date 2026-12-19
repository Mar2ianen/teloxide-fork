//! Storage backends and contracts for teloxide dialogues and applications.
//!
//! With the `dialogue` feature this crate owns the dialogue
//! `Storage`/`AtomicStorage` traits and
//! their InMem/SQLite/PostgreSQL/Redis implementations, extracted
//! mechanically from `teloxide::dispatching::dialogue` — the `teloxide`
//! crate re-exports these types so existing paths and persisted formats
//! are unchanged. Storage V2 contracts (scoped keys, versioned CAS,
//! leases/fencing, capability reporting) are being added in the `v2`
//! module; backends implement only the guarantees they can prove.
pub mod serializer;
pub mod v2;

mod version_admission_policy;

#[cfg(any(test, all(feature = "cloudflare-sqlite-storage", target_os = "emscripten")))]
mod cloudflare_sqlite_cas_policy;

#[cfg(all(feature = "cloudflare-sqlite-storage", target_os = "emscripten"))]
mod cloudflare_sqlite_v2;
#[cfg(all(feature = "cloudflare-sqlite-storage", target_os = "emscripten"))]
pub use cloudflare_sqlite_v2::DurableObjectSqliteStorage;

#[cfg(feature = "dialogue")]
mod in_mem_storage;
#[cfg(feature = "dialogue")]
mod trace_storage;

#[cfg(all(feature = "redis-storage", feature = "dialogue"))]
mod redis_storage;

#[cfg(all(
    any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"),
    feature = "dialogue"
))]
mod sqlite_storage;

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
mod sqlite_path_policy;

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
mod sqlite_v2;

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
pub use sqlite_v2::SqliteKvStorage;

#[cfg(feature = "turso-storage")]
mod turso_v2;

#[cfg(feature = "turso-storage")]
pub use turso_v2::TursoKvStorage;

#[cfg(feature = "redis-storage")]
mod redis_v2;

#[cfg(feature = "redis-storage")]
pub use redis_v2::RedisKvStorage;

#[cfg(all(
    any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"),
    feature = "dialogue"
))]
mod postgres_storage;

#[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
mod postgres_v2;

#[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
pub use postgres_v2::PostgresKvStorage;

#[cfg(feature = "dialogue")]
use futures::future::BoxFuture;
#[cfg(feature = "dialogue")]
use teloxide_core::types::ChatId;

#[cfg(feature = "dialogue")]
pub use self::{
    in_mem_storage::{InMemStorage, InMemStorageError},
    trace_storage::TraceStorage,
};

#[cfg(all(feature = "redis-storage", feature = "dialogue"))]
pub use redis_storage::{RedisStorage, RedisStorageError};
pub use serializer::Serializer;
#[cfg(feature = "dialogue")]
use std::sync::Arc;

#[cfg(all(
    any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"),
    feature = "dialogue"
))]
pub use sqlite_storage::{SqliteStorage, SqliteStorageError};

#[cfg(all(
    any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"),
    feature = "dialogue"
))]
pub use postgres_storage::{PostgresStorage, PostgresStorageError};

/// A storage with an erased error type.
#[cfg(feature = "dialogue")]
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
/// - `RedisStorage` -- a Redis-based storage (feature `redis-storage`).
/// - `SqliteStorage` -- an SQLite-based persistent storage (feature
///   `sqlite-storage-rustls` or `sqlite-storage-nativetls`).
///
/// [`InMemStorage`]: crate::InMemStorage
#[cfg(feature = "dialogue")]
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

    /// Whether `error` represents stored bytes that could not be decoded
    /// into `D` (corrupt or outdated serialization), as opposed to a
    /// transport/storage failure.
    ///
    /// The default is conservative: `false`. Serializing backends
    /// override this for their decode-error variants. Used by the
    /// default [`Storage::observe_dialogue`] to separate decode
    /// failures from transport/unknown errors (#188): only decode
    /// failures may reach conditional recovery; transport errors must
    /// never be treated as decode failures.
    fn is_decode_error(&self, _error: &Self::Error) -> bool {
        false
    }

    /// Observes the dialogue at `chat_id` together with a backend
    /// version token for the observed row (#188).
    ///
    /// `Err` is reserved for transport/unknown failures. A decode
    /// failure is reported as [`ObservedDialogue::Undecodable`] carrying
    /// the version token of the row that was read, so a later
    /// [`Storage::recover_dialogue`] can bind its conditional replace
    /// to exactly that version. The default implementation wraps
    /// [`Storage::get_dialogue`] with a unit token and the
    /// [`Storage::is_decode_error`] classification.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn observe_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<ObservedDialogue<D>, Self::Error>>
    where
        Self: Send + Sync + 'static,
        D: Send + 'static,
    {
        Box::pin(async move {
            match self.clone().get_dialogue(chat_id).await {
                Ok(Some(value)) => Ok(ObservedDialogue::Present(value)),
                Ok(None) => Ok(ObservedDialogue::Absent(ObservedVersion::unit())),
                Err(e) if self.is_decode_error(&e) => {
                    Ok(ObservedDialogue::Undecodable(ObservedVersion::unit()))
                }
                Err(e) => Err(e),
            }
        })
    }

    /// Attempts safe recovery of the dialogue at `chat_id` for the
    /// previously observed state `observed` (#188):
    ///
    /// - [`ObservedDialogue::Absent`] → conditionally insert `fresh`
    ///   ([`DialogueRecovery::Recovered`]); on conflict, report the winner via
    ///   [`DialogueRecovery::Existing`];
    /// - [`ObservedDialogue::Undecodable`] → conditionally replace exactly the
    ///   observed row version with `fresh` ([`DialogueRecovery::Recovered`]),
    ///   or report the now-current value if it changed underneath
    ///   ([`DialogueRecovery::Existing`]);
    /// - [`ObservedDialogue::Present`] is not a recovery input.
    ///
    /// The default implementation returns
    /// [`DialogueRecovery::Unsupported`]: plain `Storage` has no
    /// conditional-write primitive, and callers must not fall back to
    /// a blind upsert on that outcome. Implementations must make the
    /// version comparison and the write one indivisible operation on
    /// the key (including across connections); a read-then-write
    /// implementation violates this contract. The version token must
    /// distinguish delete→recreate even when the stored bytes are
    /// identical, or the backend must not claim support. An error or
    /// cancellation can leave the outcome unknown; callers must not
    /// blindly retry.
    #[must_use = "Futures are lazy and do nothing unless polled with .await"]
    fn recover_dialogue(
        self: Arc<Self>,
        _chat_id: ChatId,
        _fresh: D,
        _observed: ObservedDialogue<D>,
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

/// The result of `Storage::observe_dialogue`: the dialogue state as
/// observed at one backend read, with a version token for the absent /
/// undecodable cases that conditional recovery binds to.
#[derive(Clone, Debug)]
pub enum ObservedDialogue<D> {
    /// A decodable value is stored.
    Present(D),
    /// No dialogue is stored; the token captures the observed absence
    /// version (backends that version deletions may distinguish a later
    /// delete→recreate, but insertion stays conditional regardless).
    Absent(ObservedVersion),
    /// A row is stored but could not be decoded into `D`; the token
    /// identifies exactly the row version that was read.
    Undecodable(ObservedVersion),
}

/// Opaque backend-defined version token carried by
/// [`ObservedDialogue::Absent`] / [`ObservedDialogue::Undecodable`].
///
/// Constructed only by supported storage implementations and passed back to
/// `Storage::recover_dialogue` unchanged. The token must distinguish
/// delete→recreate of the same key even when the stored bytes are
/// identical, or the backend must not claim conditional recovery.
pub struct ObservedVersion(std::sync::Arc<dyn std::any::Any + Send + Sync>);

impl Clone for ObservedVersion {
    fn clone(&self) -> Self {
        Self(std::sync::Arc::clone(&self.0))
    }
}

impl std::fmt::Debug for ObservedVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ObservedVersion(..)")
    }
}

// All constructors/consumers of the opaque token live behind the
// `dialogue` feature (trait default impls, erasure wrappers, legacy
// backends); without it these associated items are dead code (#633).
#[cfg(feature = "dialogue")]
impl ObservedVersion {
    pub(crate) fn new<T: Send + Sync + 'static>(version: T) -> Self {
        Self(std::sync::Arc::new(version))
    }

    fn unit() -> Self {
        Self::new(())
    }

    pub(crate) fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        (*self.0).downcast_ref::<T>()
    }

    /// Shares this token's payload under a fresh wrapper (used by
    /// erasure wrappers to forward tokens opaquely).
    pub(crate) fn clone_token(&self) -> Self {
        Self(std::sync::Arc::clone(&self.0))
    }
}

/// Outcome of `Storage::recover_dialogue`.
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
#[cfg(all(feature = "dialogue", feature = "atomic-dialogue-storage"))]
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
#[cfg(all(feature = "dialogue", feature = "atomic-dialogue-storage"))]
pub type ErasedAtomicStorage<D> =
    dyn AtomicStorage<D, Error = Box<dyn std::error::Error + Send + Sync>> + Send + Sync;

#[cfg(feature = "dialogue")]
struct Eraser<S>(Arc<S>);

#[cfg(feature = "dialogue")]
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

    fn is_decode_error(&self, error: &Self::Error) -> bool {
        // The boxed error downcasts to the inner storage's concrete
        // error type (the erase() bound requires 'static), so the
        // classification survives erasure (#188).
        error.downcast_ref::<S::Error>().is_some_and(|inner| self.0.is_decode_error(inner))
    }

    fn observe_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<ObservedDialogue<D>, Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            let inner = Arc::clone(&self.0);
            match inner.observe_dialogue(chat_id).await {
                Ok(ObservedDialogue::Present(value)) => Ok(ObservedDialogue::Present(value)),
                Ok(ObservedDialogue::Absent(token)) => {
                    Ok(ObservedDialogue::Absent(ObservedVersion::new(token)))
                }
                Ok(ObservedDialogue::Undecodable(token)) => {
                    Ok(ObservedDialogue::Undecodable(ObservedVersion::new(token)))
                }
                Err(e) => Err(e.into()),
            }
        })
    }

    fn recover_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
        fresh: D,
        observed: ObservedDialogue<D>,
    ) -> BoxFuture<'static, Result<DialogueRecovery<D>, Self::Error>>
    where
        D: Clone + Send + 'static,
    {
        // Rebuild the inner observation with the inner token type.
        let inner_observed = match observed {
            ObservedDialogue::Present(value) => ObservedDialogue::Present(value.clone()),
            ObservedDialogue::Absent(token) => match token.downcast_ref::<ObservedVersion>() {
                // Unwrap exactly the eraser layer added by observe: the
                // inner token payload is the backend's version type.
                Some(inner) => ObservedDialogue::Absent(inner.clone_token()),
                None => ObservedDialogue::Absent(ObservedVersion::unit()),
            },
            ObservedDialogue::Undecodable(token) => match token.downcast_ref::<ObservedVersion>() {
                Some(inner) => ObservedDialogue::Undecodable(inner.clone_token()),
                None => ObservedDialogue::Undecodable(ObservedVersion::unit()),
            },
        };
        Box::pin(async move {
            Arc::clone(&self.0)
                .recover_dialogue(chat_id, fresh, inner_observed)
                .await
                .map_err(|e| e.into())
        })
    }
}

#[cfg(all(feature = "dialogue", feature = "atomic-dialogue-storage"))]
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

#[cfg(all(test, feature = "dialogue"))]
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
