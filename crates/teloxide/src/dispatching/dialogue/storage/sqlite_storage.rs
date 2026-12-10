use super::{serializer::Serializer, Storage};
use futures::future::BoxFuture;
use serde::{de::DeserializeOwned, Serialize};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePool},
    Executor,
};
use std::{
    convert::Infallible,
    fmt::{Debug, Display},
    path::Path,
    str,
    sync::Arc,
};
use teloxide_core::types::ChatId;
use thiserror::Error;

#[path = "sqlite_path_policy.rs"]
mod sqlite_path_policy;
use sqlite_path_policy::{classify_sqlite_path, SqlitePathKind};

/// A persistent dialogue storage based on [SQLite](https://www.sqlite.org/).
pub struct SqliteStorage<S> {
    pool: SqlitePool,
    serializer: S,
}

/// An error returned from [`SqliteStorage`].
#[derive(Debug, Error)]
pub enum SqliteStorageError<SE>
where
    SE: Debug + Display,
{
    #[error("dialogue serialization error: {0}")]
    SerdeError(SE),

    #[error("sqlite error: {0}")]
    SqliteError(#[from] sqlx::Error),

    /// Returned from [`SqliteStorage::remove_dialogue`].
    #[error("row not found")]
    DialogueNotFound,
}

impl<S> SqliteStorage<S> {
    /// Opens or creates a database at a filesystem path, not a connection URL.
    ///
    /// The special path `":memory:"` opens a separate in-memory database.
    /// Use the actual filename, not its percent-encoded form. URI parameters
    /// are no longer interpreted: for example, `state%20backup.sqlite` names
    /// a different file from `state backup.sqlite`.
    pub async fn open(
        path: &str,
        serializer: S,
    ) -> Result<Arc<Self>, SqliteStorageError<Infallible>> {
        let options = match classify_sqlite_path(path.as_bytes()) {
            SqlitePathKind::Memory => {
                // Keep SQLx's unique, shared in-memory database for each pool.
                "sqlite::memory:?mode=rwc".parse()?
            }
            SqlitePathKind::FilePrefix => {
                // SQLite itself treats this prefix as URI syntax.
                SqliteConnectOptions::new()
                    .create_if_missing(true)
                    .filename(Path::new(".").join(path))
            }
            SqlitePathKind::Literal => {
                SqliteConnectOptions::new().create_if_missing(true).filename(path)
            }
        };
        let pool = SqlitePool::connect_with(options).await?;
        sqlx::query(
            "
CREATE TABLE IF NOT EXISTS teloxide_dialogues (
    chat_id BIGINT PRIMARY KEY,
    dialogue BLOB NOT NULL
);
        ",
        )
        .execute(&pool)
        .await?;

        Ok(Arc::new(Self { pool, serializer }))
    }
}

impl<S, D> Storage<D> for SqliteStorage<S>
where
    S: Send + Sync + Serializer<D> + 'static,
    D: Send + Serialize + DeserializeOwned + 'static,
    <S as Serializer<D>>::Error: Debug + Display,
{
    type Error = SqliteStorageError<<S as Serializer<D>>::Error>;

    /// Returns [`sqlx::Error::RowNotFound`] if a dialogue does not exist.
    fn remove_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
    ) -> BoxFuture<'static, Result<(), Self::Error>> {
        Box::pin(async move {
            let deleted_rows_count =
                sqlx::query("DELETE FROM teloxide_dialogues WHERE chat_id = ?")
                    .bind(chat_id)
                    .execute(&self.pool)
                    .await?
                    .rows_affected();

            if deleted_rows_count == 0 {
                return Err(SqliteStorageError::DialogueNotFound);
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
            let d = self.serializer.serialize(&dialogue).map_err(SqliteStorageError::SerdeError)?;

            self.pool
                .acquire()
                .await?
                .execute(
                    sqlx::query(
                        "
            INSERT INTO teloxide_dialogues VALUES (?, ?)
            ON CONFLICT(chat_id) DO UPDATE SET dialogue=excluded.dialogue
                                ",
                    )
                    .bind(chat_id)
                    .bind(d),
                )
                .await?;
            Ok(())
        })
    }

    fn get_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<Option<D>, Self::Error>> {
        Box::pin(async move {
            get_dialogue(&self.pool, chat_id)
                .await?
                .map(|d| self.serializer.deserialize(&d).map_err(SqliteStorageError::SerdeError))
                .transpose()
        })
    }

    fn is_decode_error(&self, error: &Self::Error) -> bool {
        matches!(error, SqliteStorageError::SerdeError(_))
    }
}

async fn get_dialogue(
    pool: &SqlitePool,
    ChatId(chat_id): ChatId,
) -> Result<Option<Vec<u8>>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct DialogueDbRow {
        dialogue: Vec<u8>,
    }

    let bytes = sqlx::query_as::<_, DialogueDbRow>(
        "SELECT dialogue FROM teloxide_dialogues WHERE chat_id = ?",
    )
    .bind(chat_id)
    .fetch_optional(pool)
    .await?
    .map(|r| r.dialogue);

    Ok(bytes)
}

#[cfg(feature = "atomic-dialogue-storage")]
impl<S, D> super::AtomicStorage<D> for SqliteStorage<S>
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
                self.serializer.serialize(&dialogue).map_err(SqliteStorageError::SerdeError)?;
            let result = sqlx::query(
                "INSERT INTO teloxide_dialogues (chat_id, dialogue) VALUES (?, ?) ON \
                 CONFLICT(chat_id) DO NOTHING",
            )
            .bind(chat_id.0)
            .bind(bytes)
            .execute(&self.pool)
            .await?;
            Ok(result.rows_affected() != 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatching::dialogue::serializer::Json;

    #[tokio::test]
    async fn memory_storage_shares_state_across_pool_connections() {
        let storage = SqliteStorage::open(":memory:", Json).await.unwrap();
        let mut reader = storage.pool.acquire().await.unwrap();

        // Holding the reader forces the public write to use a different connection.
        storage.clone().update_dialogue(ChatId(1), String::from("shared")).await.unwrap();

        let stored: Vec<u8> =
            sqlx::query_scalar("SELECT dialogue FROM teloxide_dialogues WHERE chat_id = ?")
                .bind(1_i64)
                .fetch_one(&mut *reader)
                .await
                .unwrap();
        let dialogue: String = Json.deserialize(&stored).unwrap();
        assert_eq!(dialogue, "shared");
    }

    /// Decode classification for the `enter` safe-recovery gate (#188):
    /// a corrupted stored row classifies as a decode error (fallback
    /// write allowed), transport/not-found errors do not, and the
    /// classification survives error erasure.
    #[tokio::test]
    async fn decode_errors_are_classified_including_through_erasure() {
        let storage = SqliteStorage::open(":memory:", Json).await.unwrap();
        storage.clone().update_dialogue(ChatId(1), String::from("ok")).await.unwrap();
        sqlx::query("UPDATE teloxide_dialogues SET dialogue = ? WHERE chat_id = ?")
            .bind(b"not json".to_vec())
            .bind(1_i64)
            .execute(&storage.pool)
            .await
            .unwrap();

        let err: SqliteStorageError<serde_json::Error> =
            <SqliteStorage<Json> as Storage<String>>::get_dialogue(storage.clone(), ChatId(1))
                .await
                .unwrap_err();
        assert!(
            <SqliteStorage<Json> as Storage<String>>::is_decode_error(&storage, &err),
            "corrupt row is a decode error: {err:?}"
        );
        assert!(
            !<SqliteStorage<Json> as Storage<String>>::is_decode_error(
                &storage,
                &SqliteStorageError::DialogueNotFound
            ),
            "not-found is not a decode error"
        );

        let erased = <SqliteStorage<Json> as Storage<String>>::erase(storage.clone());
        let erased_err = erased.clone().get_dialogue(ChatId(1)).await.unwrap_err();
        assert!(erased.is_decode_error(&erased_err), "classification survives erasure");
    }
}
