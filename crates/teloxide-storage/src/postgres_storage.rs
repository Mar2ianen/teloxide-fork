use std::{
    convert::Infallible,
    fmt::{Debug, Display},
    str,
    sync::Arc,
};

use futures::future::BoxFuture;
use serde::{de::DeserializeOwned, Serialize};
use sqlx::postgres::{PgPool, PgPoolOptions};
use teloxide_core::types::ChatId;
use thiserror::Error;

use super::{serializer::Serializer, Storage};

/// An error returned from [`PostgresStorage`].
#[derive(Debug, Error)]
pub enum PostgresStorageError<SE>
where
    SE: Debug + Display,
{
    #[error("dialogue serialization error: {0}")]
    SerdeError(SE),

    #[error("postgres error: {0}")]
    PostgresError(#[from] sqlx::Error),

    // TODO maybe add chat_id for the sake of completeness?
    #[error("row not found")]
    DialogueNotFound,
}

/// A persistent dialogue storage based on [PostgreSQL](https://www.postgresql.org/)
pub struct PostgresStorage<S> {
    pool: PgPool,
    serializer: S,
}

impl<S> PostgresStorage<S> {
    /// Opens a connection pool to the [Postgres](https://www.postgresql.org/) database and creates the table
    /// for storing dialogues.
    ///
    /// Parameters:
    /// - database_url: full url to the postgres database, for example
    ///   `"postgres://postgres:password@localhost/test")`
    /// - max_connections: number of connections in creating connection pool. Be
    ///   mindful of the connection limits for your database, each connection
    ///   established with the Postgres creates a new process on the server side
    /// - serializer: what [`Serializer`] will be used to encode the dialogue
    ///   data. Available ones are: [`Json`], [`Bincode`], [`Cbor`]
    ///
    /// [`Json`]: crate::serializer::Json
    /// [`Bincode`]: crate::serializer::Bincode
    /// [`Cbor`]: crate::serializer::Cbor
    pub async fn open(
        database_url: &str,
        max_connections: u32,
        serializer: S,
    ) -> Result<Arc<Self>, PostgresStorageError<Infallible>> {
        let pool =
            PgPoolOptions::new().max_connections(max_connections).connect(database_url).await?;
        // Serialize schema installation across concurrent open() calls
        // (audit B7R-04): two transactions racing CREATE TABLE IF NOT
        // EXISTS can both pass the existence check and one dies on
        // pg_type_typname_nsp_index (23505). Transaction-scoped advisory
        // lock makes the second migrator wait, then observe the finished
        // schema (same mechanism as the V2 backend).
        let mut migration = pool.begin().await?;
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtext('teloxide-storage-legacy-schema-v1')::bigint)",
        )
        .execute(&mut *migration)
        .await?;
        sqlx::query(include_str!("postgres_storage/queries/create_teloxide_dialogues.sql"))
            .execute(&mut *migration)
            .await?;
        migration.commit().await?;

        Ok(Arc::new(Self { pool, serializer }))
    }
}

/// Fetches the raw stored bytes for a chat id, borrowing the pool.
///
/// Borrowing (like the SQLite storage's helper) avoids cloning the
/// `Arc<Self>` in `Storage::get_dialogue` only to deserialize with the
/// still-live original afterwards.
async fn get_dialogue(
    pool: &PgPool,
    ChatId(chat_id): ChatId,
) -> Result<Option<Vec<u8>>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct DialogueDbRow {
        dialogue: Vec<u8>,
    }

    let bytes = sqlx::query_as::<_, DialogueDbRow>(include_str!(
        "postgres_storage/queries/get_dialogue.sql"
    ))
    .bind(chat_id)
    .fetch_optional(pool)
    .await?
    .map(|r| r.dialogue);

    Ok(bytes)
}

// FIXME: these methods' bodies are almostly the same as SqliteStorage ones
// (except actual queries) Maybe combine them somehow?

impl<S, D> Storage<D> for PostgresStorage<S>
where
    S: Send + Sync + Serializer<D> + 'static,
    D: Send + Serialize + DeserializeOwned + 'static,
    <S as Serializer<D>>::Error: Debug + Display,
{
    type Error = PostgresStorageError<<S as Serializer<D>>::Error>;

    fn remove_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            let deleted_rows_count =
                sqlx::query(include_str!("postgres_storage/queries/remove_dialogue.sql"))
                    .bind(chat_id)
                    .execute(&self.pool)
                    .await?
                    .rows_affected();

            if deleted_rows_count == 0 {
                return Err(PostgresStorageError::DialogueNotFound);
            }

            Ok(())
        })
    }

    fn update_dialogue(
        self: Arc<Self>,
        ChatId(chat_id): ChatId,
        dialogue: D,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            let d =
                self.serializer.serialize(&dialogue).map_err(PostgresStorageError::SerdeError)?;
            sqlx::query(include_str!("postgres_storage/queries/update_dialogue.sql"))
                .bind(chat_id)
                .bind(d)
                .execute(&self.pool)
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
                .map(|d| self.serializer.deserialize(&d).map_err(PostgresStorageError::SerdeError))
                .transpose()
        })
    }

    fn is_decode_error(&self, error: &Self::Error) -> bool {
        matches!(error, PostgresStorageError::SerdeError(_))
    }
}

#[cfg(feature = "atomic-dialogue-storage")]
impl<S, D> super::AtomicStorage<D> for PostgresStorage<S>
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
                self.serializer.serialize(&dialogue).map_err(PostgresStorageError::SerdeError)?;
            let result = sqlx::query(
                "INSERT INTO teloxide_dialogues (chat_id, dialogue) VALUES ($1, $2) ON \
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
    #[cfg_attr(not(CI_POSTGRES), ignore = "requires a disposable PostgreSQL database")]
    async fn concurrent_legacy_open_on_fresh_schema() {
        let url = std::env::var("TELOXIDE_STORAGE_TEST_POSTGRES_URL").unwrap_or_else(|_| {
            "postgres://teloxide:rewrite_it_in_rust@localhost:5432/test_postgres_json".to_owned()
        });
        let admin = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        let schema = format!("legacy_open_{}", std::process::id());
        sqlx::query(&format!("CREATE SCHEMA {schema}")).execute(&admin).await.unwrap();
        let sep = if url.contains('?') { '&' } else { '?' };
        let scoped = format!("{url}{sep}options=-csearch_path%3D{schema}");
        let mut results =
            futures::future::join_all((0..8).map(|_| PostgresStorage::open(&scoped, 1, Json)))
                .await;
        let check = async {
            let writer = results.pop().unwrap().unwrap();
            let reader = results.pop().unwrap().unwrap();
            assert!(results.iter().all(Result::is_ok));
            writer.update_dialogue(ChatId(1), "state".to_owned()).await.unwrap();
            assert_eq!(
                Storage::<String>::get_dialogue(reader, ChatId(1)).await.unwrap().as_deref(),
                Some("state")
            );
        };
        use futures::FutureExt as _;
        let outcome = std::panic::AssertUnwindSafe(check).catch_unwind().await;
        drop(results);
        sqlx::query(&format!("DROP SCHEMA {schema} CASCADE")).execute(&admin).await.unwrap();
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    }
}
