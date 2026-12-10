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

    fn recover_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
        fresh: D,
    ) -> BoxFuture<'static, Result<super::DialogueRecovery<D>, Self::Error>>
    where
        D: Clone + Send + 'static,
    {
        Box::pin(async move {
            let fresh_bytes =
                self.serializer.serialize(&fresh).map_err(SqliteStorageError::SerdeError)?;

            // Bounded loop (at most two passes): pass 1 tries the atomic
            // insert and the conditional replace of the observed row;
            // pass 2 only re-reads after a lost conditional race — it
            // may insert-if-absent (row deleted meanwhile) or report the
            // now-current decodable value, but never blind-replaces a
            // row changed underneath us.
            for pass in 0..2 {
                let inserted = sqlx::query(
                    "INSERT INTO teloxide_dialogues (chat_id, dialogue) VALUES (?, ?) ON                      CONFLICT(chat_id) DO NOTHING",
                )
                .bind(chat_id)
                .bind(&fresh_bytes)
                .execute(&self.pool)
                .await?
                .rows_affected();
                if inserted != 0 {
                    return Ok(super::DialogueRecovery::Recovered(fresh));
                }

                #[derive(sqlx::FromRow)]
                struct ObservedRow {
                    rowid: i64,
                    dialogue: Vec<u8>,
                }
                let observed: Option<ObservedRow> = sqlx::query_as(
                    "SELECT rowid, dialogue FROM teloxide_dialogues WHERE chat_id = ?",
                )
                .bind(chat_id)
                .fetch_optional(&self.pool)
                .await?;
                let Some(observed) = observed else {
                    // Deleted between insert attempt and select: one more
                    // conditional insert attempt in the next pass.
                    continue;
                };

                // Reduce to a discriminant first so the serializer error
                // type is never held across an await (it need not be Send).
                let decoded = self.serializer.deserialize(&observed.dialogue).ok();
                match decoded {
                    Some(existing) => return Ok(super::DialogueRecovery::Existing(existing)),
                    None => {
                        if pass == 1 {
                            // Changed underneath us and still undecodable:
                            // report the decode failure rather than
                            // overwriting a version we did not observe.
                            // Re-run the (pure, local) deserialize to
                            // produce the error value for the caller.
                            let decode_err = self
                                .serializer
                                .deserialize(&observed.dialogue)
                                .err()
                                .expect("row was just observed undecodable");
                            return Err(SqliteStorageError::SerdeError(decode_err));
                        }
                        let replaced = sqlx::query(
                            "UPDATE teloxide_dialogues SET dialogue = ? WHERE rowid = ? AND \
                             dialogue = ?",
                        )
                        .bind(&fresh_bytes)
                        .bind(observed.rowid)
                        .bind(&observed.dialogue)
                        .execute(&self.pool)
                        .await?
                        .rows_affected();
                        if replaced != 0 {
                            return Ok(super::DialogueRecovery::Recovered(fresh));
                        }
                        // Lost the race: a concurrent repair/delete/recreate
                        // changed the row. Loop re-reads current state; it
                        // never blind-replaces the new version.
                    }
                }
            }
            // Unreachable in practice (bounded passes above always return);
            // treat exhaustion as a storage error rather than guessing.
            Err(SqliteStorageError::SqliteError(sqlx::Error::Configuration(
                "dialogue recovery did not converged within bounds".into(),
            )))
        })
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
    fn temp_db_path(tag: &str) -> String {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("teloxide-recover-{tag}-{}-{n}.sqlite", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    async fn corrupt_row(storage: &SqliteStorage<Json>, chat: i64) {
        sqlx::query("UPDATE teloxide_dialogues SET dialogue = ? WHERE chat_id = ?")
            .bind(b"not json".to_vec())
            .bind(chat)
            .execute(&storage.pool)
            .await
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn recover_miss_race_exactly_one_wins() {
        use crate::dispatching::dialogue::storage::DialogueRecovery;
        let path = temp_db_path("miss");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
        let spawn = |storage: Arc<SqliteStorage<Json>>, fresh: &'static str| {
            let barrier = std::sync::Arc::clone(&barrier);
            tokio::spawn(async move {
                barrier.wait().await;
                storage.recover_dialogue(ChatId(1), fresh.to_owned()).await.unwrap()
            })
        };
        let outcomes =
            futures::future::join(spawn(a.clone(), "fresh-a"), spawn(b.clone(), "fresh-b")).await;
        let results: Vec<_> = outcomes.0.into_iter().chain(outcomes.1.into_iter()).collect();
        let recovered: Vec<_> = results
            .iter()
            .filter_map(|r| match r {
                DialogueRecovery::Recovered(v) => Some(v.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(recovered.len(), 1, "exactly one conditional insert wins: {results:?}");
        let winner = recovered[0].clone();
        for r in &results {
            match r {
                DialogueRecovery::Recovered(v) | DialogueRecovery::Existing(v) => {
                    assert_eq!(*v, winner)
                }
                DialogueRecovery::Unsupported => panic!("sqlite recovery must be supported"),
            }
        }
        let stored: Option<String> =
            <SqliteStorage<Json> as Storage<String>>::get_dialogue(a.clone(), ChatId(1))
                .await
                .unwrap();
        assert_eq!(stored.as_deref(), Some(winner.as_str()));
        drop(a);
        drop(b);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn recover_decode_race_exactly_one_recovers() {
        use crate::dispatching::dialogue::storage::DialogueRecovery;
        let path = temp_db_path("decode");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        a.clone().update_dialogue(ChatId(1), "corrupt-me".to_owned()).await.unwrap();
        corrupt_row(&a, 1).await;

        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
        let spawn = |storage: Arc<SqliteStorage<Json>>, fresh: &'static str| {
            let barrier = std::sync::Arc::clone(&barrier);
            tokio::spawn(async move {
                barrier.wait().await;
                storage.recover_dialogue(ChatId(1), fresh.to_owned()).await.unwrap()
            })
        };
        let outcomes =
            futures::future::join(spawn(a.clone(), "fresh-a"), spawn(b.clone(), "fresh-b")).await;
        let results: Vec<_> = outcomes.0.into_iter().chain(outcomes.1.into_iter()).collect();
        let recovered: Vec<_> = results
            .iter()
            .filter_map(|r| match r {
                DialogueRecovery::Recovered(v) => Some(v.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(recovered.len(), 1, "exactly one conditional replacement wins: {results:?}");
        let winner = recovered[0].clone();
        for r in &results {
            match r {
                DialogueRecovery::Recovered(v) | DialogueRecovery::Existing(v) => {
                    assert_eq!(*v, winner)
                }
                DialogueRecovery::Unsupported => panic!("sqlite recovery must be supported"),
            }
        }
        let stored: Option<String> =
            <SqliteStorage<Json> as Storage<String>>::get_dialogue(a.clone(), ChatId(1))
                .await
                .unwrap();
        assert_eq!(stored.as_deref(), Some(winner.as_str()));
        drop(a);
        drop(b);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn recover_after_competitor_repair_and_recreate_returns_existing() {
        use crate::dispatching::dialogue::storage::DialogueRecovery;
        let path = temp_db_path("repair");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        a.clone().update_dialogue(ChatId(1), "corrupt-me".to_owned()).await.unwrap();
        corrupt_row(&a, 1).await;

        // Competitor repairs the row before recovery runs.
        b.clone().update_dialogue(ChatId(1), "repaired".to_owned()).await.unwrap();
        let outcome = a.clone().recover_dialogue(ChatId(1), "fresh".to_owned()).await.unwrap();
        assert_eq!(outcome, DialogueRecovery::Existing("repaired".to_owned()));

        // Delete + recreate with a valid value: version distinguishes it
        // from the observed corrupt row; recovery must not overwrite.
        <SqliteStorage<Json> as Storage<String>>::remove_dialogue(b.clone(), ChatId(1))
            .await
            .unwrap();
        b.clone().update_dialogue(ChatId(1), "recreated".to_owned()).await.unwrap();
        let outcome = a.clone().recover_dialogue(ChatId(1), "fresh".to_owned()).await.unwrap();
        assert_eq!(outcome, DialogueRecovery::Existing("recreated".to_owned()));
        let stored: Option<String> =
            <SqliteStorage<Json> as Storage<String>>::get_dialogue(a.clone(), ChatId(1))
                .await
                .unwrap();
        assert_eq!(stored.as_deref(), Some("recreated"));
        drop(a);
        drop(b);
        let _ = std::fs::remove_file(&path);
    }
}
