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

use crate::sqlite_path_policy::{classify_sqlite_path, SqlitePathKind};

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
        let mut migration = pool.begin().await?;
        sqlx::query(
            "
CREATE TABLE IF NOT EXISTS teloxide_dialogues (
    chat_id BIGINT PRIMARY KEY,
    dialogue BLOB NOT NULL
);
        ",
        )
        .execute(&mut *migration)
        .await?;
        // Persistent triggers advance the version in the same statement as
        // the dialogue change, including writes from existing Teloxide
        // processes that do not know about the generation table. Install
        // all metadata atomically before issuing any observation token.
        sqlx::query(
            "
CREATE TABLE IF NOT EXISTS teloxide_dialogue_generations (
    chat_id BIGINT PRIMARY KEY,
    generation BIGINT NOT NULL DEFAULT 0
);
        ",
        )
        .execute(&mut *migration)
        .await?;
        for (operation, row) in [("INSERT", "NEW"), ("UPDATE", "NEW"), ("DELETE", "OLD")] {
            // Recreate canonically on every open, inside the migration
            // transaction: a same-name trigger with a divergent body (draft
            // build, manual edit) must not silently disable fencing, which
            // CREATE TRIGGER IF NOT EXISTS would preserve forever.
            // Audited: `operation`/`row` come only from the literal array
            // above; no external input reaches this DDL.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP TRIGGER IF EXISTS teloxide_dialogue_generation_{operation}"
            )))
            .execute(&mut *migration)
            .await?;
            let trigger = format!(
                "CREATE TRIGGER teloxide_dialogue_generation_{operation}
                 AFTER {operation} ON teloxide_dialogues BEGIN
                    INSERT INTO teloxide_dialogue_generations (chat_id, generation)
                    VALUES ({row}.chat_id, 1)
                    ON CONFLICT(chat_id) DO UPDATE SET generation = CASE
                        WHEN generation >= 9223372036854775807
                        THEN RAISE(ABORT, 'dialogue generation exhausted')
                        ELSE generation + 1
                    END;
                 END"
            );
            sqlx::query(sqlx::AssertSqlSafe(trigger)).execute(&mut *migration).await?;
        }
        migration.commit().await?;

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

    fn observe_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
    ) -> BoxFuture<'static, Result<super::ObservedDialogue<D>, Self::Error>> {
        Box::pin(async move {
            #[derive(sqlx::FromRow)]
            struct ObservedRow {
                rowid: i64,
                dialogue: Vec<u8>,
                generation: i64,
            }
            let row: Option<ObservedRow> = sqlx::query_as(
                "SELECT d.rowid AS rowid, d.dialogue AS dialogue, COALESCE(g.generation, 0) AS \
                 generation FROM teloxide_dialogues d LEFT JOIN teloxide_dialogue_generations g \
                 ON g.chat_id = d.chat_id WHERE d.chat_id = ?",
            )
            .bind(chat_id)
            .fetch_optional(&self.pool)
            .await?;
            match row {
                None => {
                    let generation: i64 = sqlx::query_scalar(
                        "SELECT generation FROM teloxide_dialogue_generations WHERE chat_id = ?",
                    )
                    .bind(chat_id)
                    .fetch_optional(&self.pool)
                    .await?
                    .unwrap_or(0);
                    Ok(super::ObservedDialogue::Absent(super::ObservedVersion::new(RowVersion {
                        rowid: 0,
                        generation,
                        dialogue: Vec::new(),
                    })))
                }
                Some(row) => match self.serializer.deserialize(&row.dialogue) {
                    Ok(value) => Ok(super::ObservedDialogue::Present(value)),
                    Err(_) => Ok(super::ObservedDialogue::Undecodable(
                        super::ObservedVersion::new(RowVersion {
                            rowid: row.rowid,
                            generation: row.generation,
                            dialogue: row.dialogue,
                        }),
                    )),
                },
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
            // Clone the observed-version data out of the borrowed token
            // before the first await: the future must stay 'static+Send.
            let expected: Option<RowVersion> = match &observed {
                super::ObservedDialogue::Undecodable(token) => {
                    token.downcast_ref::<RowVersion>().cloned()
                }
                _ => None,
            };
            let was_absent = matches!(observed, super::ObservedDialogue::Absent(_));
            let was_present = match &observed {
                super::ObservedDialogue::Present(value) => Some(value.clone()),
                _ => None,
            };
            if let Some(existing) = was_present {
                return Ok(super::DialogueRecovery::Existing(existing));
            }
            let fresh_bytes =
                self.serializer.serialize(&fresh).map_err(SqliteStorageError::SerdeError)?;

            // Absent observation: one conditional insert only. A conflict
            // means another writer won meanwhile — report its decodable
            // value; never switch to the decode-replace path.
            if was_absent {
                let inserted = sqlx::query(
                    "INSERT INTO teloxide_dialogues (chat_id, dialogue) VALUES (?, ?) ON \
                     CONFLICT(chat_id) DO NOTHING",
                )
                .bind(chat_id)
                .bind(&fresh_bytes)
                .execute(&self.pool)
                .await?
                .rows_affected();
                if inserted != 0 {
                    return Ok(super::DialogueRecovery::Recovered(fresh));
                }
                let bytes = get_dialogue(&self.pool, ChatId(chat_id)).await?.ok_or(
                    SqliteStorageError::SqliteError(sqlx::Error::Configuration(
                        "dialogue disappeared during recovery".into(),
                    )),
                )?;
                let existing =
                    self.serializer.deserialize(&bytes).map_err(SqliteStorageError::SerdeError)?;
                return Ok(super::DialogueRecovery::Existing(existing));
            }

            // Undecodable observation: bind the replace to exactly the
            // observed (rowid, generation, bytes) version, in one
            // conditional UPDATE statement.
            let Some(expected) = expected else {
                return Ok(super::DialogueRecovery::Unsupported);
            };

            #[derive(sqlx::FromRow)]
            struct CurrentRow {
                rowid: i64,
                dialogue: Vec<u8>,
                generation: i64,
            }
            let current: Option<CurrentRow> = sqlx::query_as(
                "SELECT d.rowid AS rowid, d.dialogue AS dialogue, COALESCE(g.generation, 0) AS \
                 generation FROM teloxide_dialogues d LEFT JOIN teloxide_dialogue_generations g \
                 ON g.chat_id = d.chat_id WHERE d.chat_id = ?",
            )
            .bind(chat_id)
            .fetch_optional(&self.pool)
            .await?;

            let Some(current) = current else {
                // A stale decode token cannot recreate a dialogue deleted
                // by another writer. Only an observed miss can insert.
                return Err(SqliteStorageError::DialogueNotFound);
            };

            // Capture the first decode result (audit B7R-05): never
            // deserialize twice and expect the same failure — a stateful
            // Serializer may legitimately answer Err then Ok for the
            // same bytes, which must be a reported decode outcome, not
            // a panic. The error is dropped before any await in the
            // repair branch below, so it is never held across one.
            // Decode in its own block so the (possibly !Send) error and
            // the Result temporary die before the repair branch awaits.
            let decoded_existing = {
                match self.serializer.deserialize(&current.dialogue) {
                    Ok(existing) => Some(existing),
                    Err(decode_err) => {
                        let current_version = RowVersion {
                            rowid: current.rowid,
                            generation: current.generation,
                            dialogue: current.dialogue.clone(),
                        };
                        if current_version != expected {
                            // Changed underneath us (repair attempt with new
                            // bytes, delete+recreate, ...): never overwrite a
                            // version we did not observe. Report the current
                            // decode failure without writing.
                            return Err(SqliteStorageError::SerdeError(decode_err));
                        }
                        None
                    }
                }
            };
            match decoded_existing {
                Some(existing) => Ok(super::DialogueRecovery::Existing(existing)),
                None => {
                    let replaced = sqlx::query(
                        "UPDATE teloxide_dialogues SET dialogue = ? WHERE chat_id = ? AND rowid = \
                         ? AND dialogue = ? AND COALESCE((SELECT generation FROM \
                         teloxide_dialogue_generations WHERE chat_id = ?), 0) = ?",
                    )
                    .bind(&fresh_bytes)
                    .bind(chat_id)
                    .bind(expected.rowid)
                    .bind(&expected.dialogue)
                    .bind(chat_id)
                    .bind(expected.generation)
                    .execute(&self.pool)
                    .await?
                    .rows_affected();
                    if replaced != 0 {
                        return Ok(super::DialogueRecovery::Recovered(fresh));
                    }
                    // Lost the race between select and update: re-read once
                    // and report current state without writing again.
                    let bytes = get_dialogue(&self.pool, ChatId(chat_id)).await?.ok_or(
                        SqliteStorageError::SqliteError(sqlx::Error::Configuration(
                            "dialogue disappeared during recovery".into(),
                        )),
                    )?;
                    let existing = self
                        .serializer
                        .deserialize(&bytes)
                        .map_err(SqliteStorageError::SerdeError)?;
                    Ok(super::DialogueRecovery::Existing(existing))
                }
            }
        })
    }
}

/// Version token of one observed SQLite dialogue row (#188): the
/// rowid, the generation counter value, and the exact stored bytes.
/// The generation is bumped by every SQLite write path
/// (update/remove/atomic insert/recovery), so delete→recreate of the
/// same chat — even with identical bytes — yields a different token
/// (modulo rowid reuse by SQLite itself for the maximal rowid, which
/// the generation counter still distinguishes).
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowVersion {
    rowid: i64,
    generation: i64,
    dialogue: Vec<u8>,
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
    use crate::serializer::Json;

    #[tokio::test]
    async fn stale_decode_observation_uses_first_error_and_preserves_winner() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct ChangingDecoder(Arc<AtomicUsize>);
        impl Serializer<String> for ChangingDecoder {
            type Error = serde_json::Error;

            fn serialize(&self, value: &String) -> Result<Vec<u8>, Self::Error> {
                Json.serialize(value)
            }

            fn deserialize(&self, bytes: &[u8]) -> Result<String, Self::Error> {
                if self.0.fetch_add(1, Ordering::SeqCst) < 2 {
                    Json.deserialize(b"not-json")
                } else {
                    Json.deserialize(bytes)
                }
            }
        }

        let calls = Arc::new(AtomicUsize::new(0));
        let storage =
            SqliteStorage::open(":memory:", ChangingDecoder(calls.clone())).await.unwrap();
        let chat = ChatId(1);
        storage.clone().update_dialogue(chat, "old".to_owned()).await.unwrap();
        let observed = storage.clone().observe_dialogue(chat).await.unwrap();
        assert!(matches!(&observed, super::super::ObservedDialogue::Undecodable(_)));
        storage.clone().update_dialogue(chat, "winner".to_owned()).await.unwrap();

        let result = storage.clone().recover_dialogue(chat, "fallback".to_owned(), observed).await;
        assert!(matches!(result, Err(SqliteStorageError::SerdeError(_))));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(storage.get_dialogue(chat).await.unwrap().as_deref(), Some("winner"));
    }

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
        use crate::{DialogueRecovery, ObservedDialogue};
        let path = temp_db_path("miss");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        // Both observe absence first; the barrier sits between
        // observation and the conditional insert (CAS) (#188).
        let observed_a = a.clone().observe_dialogue(ChatId(1)).await.unwrap();
        let observed_b = b.clone().observe_dialogue(ChatId(1)).await.unwrap();
        assert!(matches!(observed_a, ObservedDialogue::Absent(_)));
        assert!(matches!(observed_b, ObservedDialogue::Absent(_)));
        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
        let spawn = |storage: Arc<SqliteStorage<Json>>,
                     fresh: &'static str,
                     observed: ObservedDialogue<String>| {
            let barrier = std::sync::Arc::clone(&barrier);
            tokio::spawn(async move {
                barrier.wait().await;
                storage.recover_dialogue(ChatId(1), fresh.to_owned(), observed).await.unwrap()
            })
        };
        let outcomes = futures::future::join(
            spawn(a.clone(), "fresh-a", observed_a),
            spawn(b.clone(), "fresh-b", observed_b),
        )
        .await;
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
        use crate::{DialogueRecovery, ObservedDialogue};
        let path = temp_db_path("decode");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        a.clone().update_dialogue(ChatId(1), "corrupt-me".to_owned()).await.unwrap();
        corrupt_row(&a, 1).await;

        // Both observe the undecodable row first; barrier before CAS.
        let observed_a = a.clone().observe_dialogue(ChatId(1)).await.unwrap();
        let observed_b = b.clone().observe_dialogue(ChatId(1)).await.unwrap();
        assert!(matches!(observed_a, ObservedDialogue::Undecodable(_)));
        assert!(matches!(observed_b, ObservedDialogue::Undecodable(_)));
        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
        let spawn = |storage: Arc<SqliteStorage<Json>>,
                     fresh: &'static str,
                     observed: ObservedDialogue<String>| {
            let barrier = std::sync::Arc::clone(&barrier);
            tokio::spawn(async move {
                barrier.wait().await;
                storage.recover_dialogue(ChatId(1), fresh.to_owned(), observed).await.unwrap()
            })
        };
        let outcomes = futures::future::join(
            spawn(a.clone(), "fresh-a", observed_a),
            spawn(b.clone(), "fresh-b", observed_b),
        )
        .await;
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn recover_after_competitor_repair_and_recreate_returns_existing() {
        use crate::{DialogueRecovery, ObservedDialogue};
        let path = temp_db_path("repair");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        a.clone().update_dialogue(ChatId(1), "corrupt-me".to_owned()).await.unwrap();
        corrupt_row(&a, 1).await;

        // A observes the undecodable row (token = its exact version).
        let observed: ObservedDialogue<String> =
            a.clone().observe_dialogue(ChatId(1)).await.unwrap();
        assert!(matches!(observed, ObservedDialogue::Undecodable(_)));

        // Competitor repairs the row before A's CAS runs.
        b.clone().update_dialogue(ChatId(1), "repaired".to_owned()).await.unwrap();
        let outcome = a
            .clone()
            .recover_dialogue(ChatId(1), "fresh".to_owned(), observed.clone())
            .await
            .unwrap();
        assert_eq!(outcome, DialogueRecovery::Existing("repaired".to_owned()));

        // Delete + recreate with a valid value: also Existing, no overwrite.
        <SqliteStorage<Json> as Storage<String>>::remove_dialogue(b.clone(), ChatId(1))
            .await
            .unwrap();
        b.clone().update_dialogue(ChatId(1), "recreated".to_owned()).await.unwrap();
        let outcome = a
            .clone()
            .recover_dialogue(ChatId(1), "fresh".to_owned(), observed.clone())
            .await
            .unwrap();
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn recover_never_overwrites_recreated_row_with_same_corrupt_bytes() {
        use crate::{DialogueRecovery, ObservedDialogue, ObservedVersion};
        let path = temp_db_path("recreate");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        a.clone().update_dialogue(ChatId(1), "corrupt-me".to_owned()).await.unwrap();
        corrupt_row(&a, 1).await;
        let observed = a.clone().observe_dialogue(ChatId(1)).await.unwrap();
        assert!(matches!(observed, ObservedDialogue::Undecodable(_)));

        // B deletes the corrupt row and recreates it with *different*
        // corrupt bytes through the storage write paths (generation bumps).
        <SqliteStorage<Json> as Storage<String>>::remove_dialogue(b.clone(), ChatId(1))
            .await
            .unwrap();
        b.clone().update_dialogue(ChatId(1), "placeholder".to_owned()).await.unwrap();
        sqlx::query("UPDATE teloxide_dialogues SET dialogue = ? WHERE chat_id = ?")
            .bind(b"other garbage".to_vec())
            .bind(1_i64)
            .execute(&b.pool)
            .await
            .unwrap();

        // A's conditional replace is bound to its observed version: it
        // must refuse (error) instead of overwriting B's recreation.
        let outcome =
            a.clone().recover_dialogue(ChatId(1), "fresh".to_owned(), observed.clone()).await;
        assert!(outcome.is_err(), "stale-version recovery must not write: {outcome:?}");
        let raw: Vec<u8> =
            sqlx::query_scalar("SELECT dialogue FROM teloxide_dialogues WHERE chat_id = 1")
                .fetch_one(&a.pool)
                .await
                .unwrap();
        assert_eq!(raw, b"other garbage", "B's recreated row is untouched");

        // Negative control: a token with the right (rowid, bytes) but a
        // stale generation — what a (rowid, bytes)-only guard would
        // accept — must also be refused after a further recreate that
        // restores the original corrupt bytes.
        #[derive(sqlx::FromRow)]
        struct RowInfo {
            rowid: i64,
            dialogue: Vec<u8>,
            generation: i64,
        }
        let current: RowInfo = sqlx::query_as(
            "SELECT d.rowid AS rowid, d.dialogue AS dialogue, COALESCE(g.generation, 0) AS \
             generation FROM teloxide_dialogues d LEFT JOIN teloxide_dialogue_generations g ON \
             g.chat_id = d.chat_id WHERE d.chat_id = 1",
        )
        .fetch_one(&b.pool)
        .await
        .unwrap();
        // Recreate the *same* corrupt bytes B started from is impossible
        // to distinguish by bytes alone; the generation bumped by B's
        // delete/update writes is what protects it here.
        let stale_token = ObservedDialogue::Undecodable(ObservedVersion::new(RowVersion {
            rowid: current.rowid,
            generation: current.generation - 1,
            dialogue: current.dialogue.clone(),
        }));
        let outcome = a.clone().recover_dialogue(ChatId(1), "fresh".to_owned(), stale_token).await;
        assert!(outcome.is_err(), "stale-generation token must not write: {outcome:?}");
        let raw_after: Vec<u8> =
            sqlx::query_scalar("SELECT dialogue FROM teloxide_dialogues WHERE chat_id = 1")
                .fetch_one(&a.pool)
                .await
                .unwrap();
        assert_eq!(raw_after, b"other garbage");

        // Positive control: the current version token recovers cleanly.
        let fresh_observed = a.clone().observe_dialogue(ChatId(1)).await.unwrap();
        let outcome = a
            .clone()
            .recover_dialogue(ChatId(1), "fresh".to_owned(), fresh_observed)
            .await
            .unwrap();
        assert_eq!(outcome, DialogueRecovery::Recovered("fresh".to_owned()));
        drop(a);
        drop(b);
        let _ = std::fs::remove_file(&path);
    }
    #[tokio::test]
    async fn stale_decode_observation_cannot_resurrect_a_deleted_row() {
        let path = temp_db_path("deleted");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        a.clone().update_dialogue(ChatId(1), "before".to_owned()).await.unwrap();
        corrupt_row(&a, 1).await;
        let observed = a.clone().observe_dialogue(ChatId(1)).await.unwrap();
        assert!(matches!(observed, super::super::ObservedDialogue::Undecodable(_)));

        // A separate writer deletes the row after A observed it.
        sqlx::query("DELETE FROM teloxide_dialogues WHERE chat_id = 1")
            .execute(&b.pool)
            .await
            .unwrap();
        let outcome = a.clone().recover_dialogue(ChatId(1), "stale".to_owned(), observed).await;
        assert!(matches!(outcome, Err(SqliteStorageError::DialogueNotFound)));
        assert_eq!(get_dialogue(&a.pool, ChatId(1)).await.unwrap(), None);
        drop(a);
        drop(b);
        std::fs::remove_file(&path).unwrap();
    }

    #[tokio::test]
    async fn legacy_writer_recreating_identical_row_invalidates_decode_token() {
        let path = temp_db_path("legacy-recreate");
        let a = SqliteStorage::open(&path, Json).await.unwrap();
        let b = SqliteStorage::open(&path, Json).await.unwrap();
        a.clone().update_dialogue(ChatId(1), "before".to_owned()).await.unwrap();
        corrupt_row(&a, 1).await;
        let observed = a.clone().observe_dialogue(ChatId(1)).await.unwrap();
        let super::super::ObservedDialogue::Undecodable(ref token) = observed else {
            panic!("expected an undecodable row");
        };
        let rowid = token.downcast_ref::<RowVersion>().unwrap().rowid;

        // Exact same key, rowid and bytes, with no explicit version bump
        // by the old writer. The database, not that writer, must fence A.
        let mut writer = b.pool.begin().await.unwrap();
        sqlx::query("DELETE FROM teloxide_dialogues WHERE chat_id = 1")
            .execute(&mut *writer)
            .await
            .unwrap();
        sqlx::query("INSERT INTO teloxide_dialogues (rowid, chat_id, dialogue) VALUES (?, 1, ?)")
            .bind(rowid)
            .bind(b"not json".as_slice())
            .execute(&mut *writer)
            .await
            .unwrap();
        writer.commit().await.unwrap();
        let outcome = a.clone().recover_dialogue(ChatId(1), "stale".to_owned(), observed).await;
        assert!(matches!(outcome, Err(SqliteStorageError::SerdeError(_))));
        assert_eq!(
            get_dialogue(&a.pool, ChatId(1)).await.unwrap().as_deref(),
            Some(b"not json".as_slice())
        );
        drop(a);
        drop(b);
        std::fs::remove_file(&path).unwrap();
    }

    #[tokio::test]
    async fn erased_storage_recovers_undecodable_row() {
        use crate::{DialogueRecovery, ObservedDialogue};
        let storage = SqliteStorage::open(":memory:", Json).await.unwrap();
        storage.clone().update_dialogue(ChatId(1), "corrupt-me".to_owned()).await.unwrap();
        corrupt_row(&storage, 1).await;

        // The eraser must forward the backend version token payload
        // intact: a double-wrapped token fails the backend downcast and
        // silently downgrades recovery to Unsupported.
        let erased = storage.clone().erase();
        let observed = erased.clone().observe_dialogue(ChatId(1)).await.unwrap();
        assert!(matches!(observed, ObservedDialogue::Undecodable(_)));
        let outcome =
            erased.clone().recover_dialogue(ChatId(1), "fresh".to_owned(), observed).await.unwrap();
        assert!(matches!(outcome, DialogueRecovery::Recovered(ref v) if v == "fresh"));
        let stored = erased.get_dialogue(ChatId(1)).await.unwrap();
        assert_eq!(stored.as_deref(), Some("fresh"));
    }

    #[tokio::test]
    async fn generation_overflow_fails_closed_without_changing_row() {
        let storage = SqliteStorage::open(":memory:", Json).await.unwrap();
        storage.clone().update_dialogue(ChatId(1), "value".to_owned()).await.unwrap();
        sqlx::query("UPDATE teloxide_dialogue_generations SET generation = ? WHERE chat_id = 1")
            .bind(i64::MAX - 1)
            .execute(&storage.pool)
            .await
            .unwrap();
        // Reaches MAX and succeeds; the next write must fail closed with
        // the stored row unchanged (no silent wrap to a reusable value).
        storage.clone().update_dialogue(ChatId(1), "at-max".to_owned()).await.unwrap();
        let outcome = storage.clone().update_dialogue(ChatId(1), "overflow".to_owned()).await;
        assert!(outcome.is_err(), "generation overflow must abort the write");
        let stored =
            <SqliteStorage<Json> as Storage<String>>::get_dialogue(storage.clone(), ChatId(1))
                .await
                .unwrap();
        assert_eq!(stored.as_deref(), Some("at-max"));
    }

    #[tokio::test]
    async fn open_repairs_divergent_generation_trigger() {
        let path = temp_db_path("trigger-repair");
        let first = SqliteStorage::open(&path, Json).await.unwrap();
        first.pool.close().await;
        drop(first);

        // Simulate a draft/manual edit: same-name trigger, wrong body.
        let pool = sqlx::SqlitePool::connect(&format!("sqlite:{path}")).await.unwrap();
        sqlx::query("DROP TRIGGER teloxide_dialogue_generation_INSERT")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TRIGGER teloxide_dialogue_generation_INSERT AFTER INSERT ON \
             teloxide_dialogues BEGIN SELECT 1; END",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let storage = SqliteStorage::open(&path, Json).await.unwrap();
        let sql: String = sqlx::query_scalar(
            "SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = \
             'teloxide_dialogue_generation_INSERT'",
        )
        .fetch_one(&storage.pool)
        .await
        .unwrap();
        assert!(
            sql.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains("teloxide_dialogue_generations"),
            "canonical trigger body restored: {sql}"
        );
        storage.clone().update_dialogue(ChatId(1), "fenced".to_owned()).await.unwrap();
        let generation: i64 = sqlx::query_scalar(
            "SELECT generation FROM teloxide_dialogue_generations WHERE chat_id = 1",
        )
        .fetch_one(&storage.pool)
        .await
        .unwrap();
        assert_eq!(generation, 1, "repaired trigger advances the generation");
        drop(storage);
        std::fs::remove_file(&path).unwrap();
    }
}
