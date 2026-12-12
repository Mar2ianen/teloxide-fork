//! Dialogue storage types, owned by the `teloxide-storage` crate.
//!
//! Re-exported here so the historical
//! `teloxide::dispatching::dialogue::*` paths (and every persisted format
//! behind them) are unchanged. The list is explicit on purpose: the V2
//! surface (`teloxide_storage::v2`) is not re-exported through teloxide.

pub use teloxide_storage::{
    serializer, DialogueRecovery, ErasedStorage, InMemStorage, InMemStorageError, ObservedDialogue,
    ObservedVersion, Serializer, Storage, TraceStorage,
};

#[cfg(feature = "atomic-dialogue-storage")]
pub use teloxide_storage::{AtomicStorage, ErasedAtomicStorage};

#[cfg(feature = "redis-storage")]
pub use teloxide_storage::{RedisStorage, RedisStorageError};

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
pub use teloxide_storage::{SqliteStorage, SqliteStorageError};

#[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
pub use teloxide_storage::{PostgresStorage, PostgresStorageError};
