use super::{serializer::Serializer, Storage};
use deadpool_redis::{redis, CreatePoolError, PoolError, Runtime};
use futures::future::BoxFuture;
use redis::AsyncCommands;
use serde::{de::DeserializeOwned, Serialize};
use std::{
    convert::Infallible,
    fmt::{Debug, Display},
    sync::Arc,
};
use teloxide_core::types::ChatId;
use thiserror::Error;

/// An error returned from [`RedisStorage`].
#[derive(Debug, Error)]
pub enum RedisStorageError<SE>
where
    SE: Debug + Display,
{
    #[error("parsing/serializing error: {0}")]
    SerdeError(SE),

    #[error("error from Redis: {0}")]
    RedisError(#[from] redis::RedisError),

    #[error("error creating redis pool: {0}")]
    CreatePoolError(#[from] CreatePoolError),

    #[error("redis pool error: {0}")]
    PoolError(#[from] PoolError),

    /// Returned from [`RedisStorage::remove_dialogue`].
    #[error("row not found")]
    DialogueNotFound,
}

/// A dialogue storage based on [Redis](https://redis.io/).
pub struct RedisStorage<S> {
    pool: deadpool_redis::Pool,
    serializer: S,
}

impl<S> RedisStorage<S> {
    pub async fn open(
        url: &str,
        serializer: S,
    ) -> Result<Arc<Self>, RedisStorageError<Infallible>> {
        let config = deadpool_redis::Config::from_url(url);
        let pool = config.create_pool(Some(Runtime::Tokio1))?;

        Ok(Arc::new(Self { pool, serializer }))
    }
}

impl<S, D> Storage<D> for RedisStorage<S>
where
    S: Send + Sync + Serializer<D> + 'static,
    D: Send + Serialize + DeserializeOwned + 'static,
    <S as Serializer<D>>::Error: Debug + Display,
{
    type Error = RedisStorageError<<S as Serializer<D>>::Error>;

    fn remove_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            // DEL is a single atomic command returning the number of keys
            // removed: no MULTI/EXEC pipeline or raw reply decoding.
            let mut conn = self.pool.get().await?;
            let deleted: usize = conn.del(chat_id).await?;
            if deleted == 0 {
                return Err(RedisStorageError::DialogueNotFound);
            }
            Ok(())
        })
    }

    fn update_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
        dialogue: D,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            let dialogue =
                self.serializer.serialize(&dialogue).map_err(RedisStorageError::SerdeError)?;
            () = self.pool.get().await?.set::<_, Vec<u8>, _>(chat_id, dialogue).await?;
            Ok(())
        })
    }

    fn get_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
    ) -> BoxFuture<'static, Result<Option<D>, Self::Error>> {
        Box::pin(async move {
            // Fetch in a separate statement so the pooled connection is
            // dropped before the (synchronous, user-supplied) serializer
            // deserializes: a slow decoder must not occupy a pool slot
            // after the Redis request has completed (#186).
            let bytes: Option<Vec<u8>> =
                self.pool.get().await?.get::<_, Option<Vec<u8>>>(chat_id).await?;
            match bytes {
                None => Ok(None),
                Some(data) => Ok(Some(
                    self.serializer.deserialize(&data).map_err(RedisStorageError::SerdeError)?,
                )),
            }
        })
    }

    fn recover_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
        fresh: D,
        observed: super::ObservedDialogue<D>,
    ) -> BoxFuture<'static, Result<super::DialogueRecovery<D>, Self::Error>>
    where
        D: Clone + Send + 'static,
    {
        Box::pin(async move {
            use super::{DialogueRecovery, ObservedDialogue};
            match observed {
                ObservedDialogue::Present(existing) => {
                    return Ok(DialogueRecovery::Existing(existing));
                }
                // A missing value can be initialized with SETNX; an
                // undecodable value still needs a durable version token.
                ObservedDialogue::Undecodable(_) => return Ok(DialogueRecovery::Unsupported),
                ObservedDialogue::Absent(_) => {}
            }
            let bytes = self.serializer.serialize(&fresh).map_err(RedisStorageError::SerdeError)?;
            if self.pool.get().await?.set_nx::<_, _, bool>(chat_id, bytes).await? {
                return Ok(DialogueRecovery::Recovered(fresh));
            }
            // Never upsert after contention, even if the winner was removed.
            let existing = self
                .get_dialogue(ChatId(chat_id))
                .await?
                .ok_or(RedisStorageError::DialogueNotFound)?;
            Ok(DialogueRecovery::Existing(existing))
        })
    }

    fn is_decode_error(&self, error: &Self::Error) -> bool {
        matches!(error, RedisStorageError::SerdeError(_))
    }
}

#[cfg(feature = "atomic-dialogue-storage")]
impl<S, D> super::AtomicStorage<D> for RedisStorage<S>
where
    S: Send + Sync + Serializer<D> + 'static,
    D: Send + Serialize + DeserializeOwned + 'static,
    <S as Serializer<D>>::Error: Debug + Display,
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
            let bytes =
                self.serializer.serialize(&dialogue).map_err(RedisStorageError::SerdeError)?;
            let mut conn = self.pool.get().await?;
            let inserted = conn.set_nx::<_, _, bool>(chat_id.0, bytes).await?;
            Ok(inserted)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{mpsc, Arc, Mutex};

    use super::{super::serializer::Json, *};

    /// Serializer whose `deserialize` signals entry and then blocks until
    /// released, so tests can observe pool occupancy during decoding.
    struct SlowSerializer {
        entered: Arc<Mutex<Option<mpsc::Sender<()>>>>,
        release: Arc<Mutex<Option<mpsc::Receiver<()>>>>,
    }

    impl SlowSerializer {
        fn new(
            entered: Arc<Mutex<Option<mpsc::Sender<()>>>>,
            release: Arc<Mutex<Option<mpsc::Receiver<()>>>>,
        ) -> Self {
            Self { entered, release }
        }
    }

    impl Serializer<String> for SlowSerializer {
        type Error = serde_json::Error;

        fn serialize(&self, val: &String) -> Result<Vec<u8>, Self::Error> {
            Json.serialize(val)
        }

        fn deserialize(&self, data: &[u8]) -> Result<String, Self::Error> {
            if let Some(tx) = self.entered.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = self.release.lock().unwrap().take() {
                let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
            }
            Json.deserialize(data)
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[cfg_attr(not(CI_REDIS), ignore)]
    async fn get_dialogue_releases_pool_connection_before_deserializing() {
        let mut config = deadpool_redis::Config::from_url("redis://127.0.0.1:7777");
        config.pool = Some(deadpool_redis::PoolConfig::new(1));
        let pool = config.create_pool(Some(deadpool_redis::Runtime::Tokio1)).unwrap();

        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let storage = Arc::new(RedisStorage {
            pool,
            serializer: SlowSerializer::new(
                Arc::new(Mutex::new(Some(entered_tx))),
                Arc::new(Mutex::new(Some(release_rx))),
            ),
        });
        let chat = ChatId(910_186);

        storage.clone().update_dialogue(chat, "state".to_owned()).await.unwrap();

        let get_task = {
            let storage = Arc::clone(&storage);
            tokio::spawn(async move { storage.get_dialogue(chat).await })
        };
        entered_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("deserialize entered");

        // Decoding is blocked, but the single pool connection must
        // already be back: a second checkout succeeds promptly.
        let checkout =
            tokio::time::timeout(std::time::Duration::from_secs(2), storage.pool.get()).await;
        assert!(
            checkout.is_ok_and(|r| r.is_ok()),
            "pool connection was not released before deserialize"
        );

        release_tx.send(()).unwrap();
        assert_eq!(get_task.await.unwrap().unwrap().as_deref(), Some("state"));

        // Missing key: no deserialize call, clean None.
        assert_eq!(storage.clone().get_dialogue(ChatId(910_187)).await.unwrap(), None);

        // Decode error on garbage bytes propagates as SerdeError.
        {
            let mut conn = storage.pool.get().await.unwrap();
            redis::AsyncCommands::set::<_, _, ()>(&mut conn, 910_188_i64, b"not json".as_slice())
                .await
                .unwrap();
        }
        assert!(matches!(
            storage.clone().get_dialogue(ChatId(910_188)).await,
            Err(RedisStorageError::SerdeError(_))
        ));
    }
}
