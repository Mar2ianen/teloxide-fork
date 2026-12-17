#[cfg(feature = "atomic-dialogue-storage")]
mod atomic_dialogue;
mod dialogue_contract;

use std::{
    fmt::{Debug, Display},
    sync::Arc,
};
use telorite::{
    dispatching::dialogue::{
        serializer::Json, PostgresStorage, PostgresStorageError, Serializer, Storage,
    },
    types::ChatId,
};

const JSON_TEST_DATABASE_URL: &str =
    "postgres://teloxide:rewrite_it_in_rust@localhost:5432/test_postgres_json";

// These tests share a database. On an empty fixture, concurrent
// CREATE TABLE IF NOT EXISTS calls can collide in the PostgreSQL catalog.
// Serialize only setup, not the dialogue operations or competing pools.
static JSON_OPEN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn open_json_storage(max_connections: u32) -> Arc<PostgresStorage<Json>> {
    let _guard = JSON_OPEN_LOCK.lock().await;
    PostgresStorage::open(JSON_TEST_DATABASE_URL, max_connections, Json).await.unwrap()
}

// These examples are meant to run under the CI with the postgres service
// Were checked locally
#[tokio::test]
#[cfg_attr(not(CI_POSTGRES), ignore)]
async fn test_postgres_json() {
    let storage = open_json_storage(2).await;

    test_postgres(storage).await;
}

#[tokio::test]
#[cfg_attr(not(CI_POSTGRES), ignore)]
async fn test_postgres_bincode() {
    let storage = PostgresStorage::open(
        "postgres://teloxide:rewrite_it_in_rust@localhost:5432/test_postgres_bincode",
        2,
        telorite::dispatching::dialogue::serializer::Bincode,
    )
    .await
    .unwrap();

    test_postgres(storage).await;
}

#[tokio::test]
#[cfg_attr(not(CI_POSTGRES), ignore)]
async fn test_postgres_cbor() {
    let storage = PostgresStorage::open(
        "postgres://teloxide:rewrite_it_in_rust@localhost:5432/test_postgres_cbor",
        2,
        telorite::dispatching::dialogue::serializer::Cbor,
    )
    .await
    .unwrap();

    test_postgres(storage).await;
}

type Dialogue = String;

macro_rules! test_dialogues {
    ($storage:expr, $_0:expr, $_1:expr, $_2:expr) => {
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(1)).await.unwrap(), $_0);
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(11)).await.unwrap(), $_1);
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(256)).await.unwrap(), $_2);
    };
}

async fn test_postgres<S>(storage: Arc<PostgresStorage<S>>)
where
    S: Send + Sync + Serializer<Dialogue> + 'static,
    <S as Serializer<Dialogue>>::Error: Debug + Display,
{
    test_dialogues!(storage, None, None, None);

    #[cfg(feature = "atomic-dialogue-storage")]
    {
        atomic_dialogue::assert_atomic_contract(storage.clone()).await;
        dialogue_contract::run_atomic_reference_model(storage.clone(), 77, 200).await;
        dialogue_contract::cleanup_keys(&storage).await;
    }

    Arc::clone(&storage).update_dialogue(ChatId(1), "ABC".to_owned()).await.unwrap();
    Arc::clone(&storage).update_dialogue(ChatId(11), "DEF".to_owned()).await.unwrap();
    Arc::clone(&storage).update_dialogue(ChatId(256), "GHI".to_owned()).await.unwrap();

    test_dialogues!(
        storage,
        Some("ABC".to_owned()),
        Some("DEF".to_owned()),
        Some("GHI".to_owned())
    );

    Arc::clone(&storage).remove_dialogue(ChatId(1)).await.unwrap();
    Arc::clone(&storage).remove_dialogue(ChatId(11)).await.unwrap();
    Arc::clone(&storage).remove_dialogue(ChatId(256)).await.unwrap();

    test_dialogues!(storage, None, None, None);

    // Check that a try to remove a non-existing dialogue results in an error.
    assert!(matches!(
        Arc::clone(&storage).remove_dialogue(ChatId(1)).await.unwrap_err(),
        PostgresStorageError::DialogueNotFound
    ));

    // Bounded reference-model contract (#378), starting from the empty
    // state asserted above; restores emptiness afterwards.
    dialogue_contract::run_reference_model(storage.clone(), 2026, 300).await;
    dialogue_contract::cleanup_keys(&storage).await;
}

#[tokio::test]
#[cfg_attr(not(CI_POSTGRES), ignore)]
async fn postgres_legacy_recovery_keeps_a_concurrent_insert() {
    use telorite::dispatching::dialogue::{DialogueRecovery, ObservedDialogue};

    let reader = open_json_storage(1).await;
    let writer = open_json_storage(1).await;
    let chat = ChatId(i64::from(std::process::id()) + 10_482_900);

    let observed = Storage::<String>::observe_dialogue(reader.clone(), chat).await.unwrap();
    assert!(matches!(observed, ObservedDialogue::Absent(_)));
    writer.clone().update_dialogue(chat, "winner".to_owned()).await.unwrap();
    let recovery =
        reader.clone().recover_dialogue(chat, "default".to_owned(), observed).await.unwrap();
    assert!(matches!(recovery, DialogueRecovery::Existing(state) if state == "winner"));
    assert_eq!(
        Storage::<String>::get_dialogue(reader.clone(), chat).await.unwrap().as_deref(),
        Some("winner")
    );
    Storage::<String>::remove_dialogue(writer.clone(), chat).await.unwrap();

    let observed = Storage::<String>::observe_dialogue(reader.clone(), chat).await.unwrap();
    let recovery = reader.recover_dialogue(chat, "fresh".to_owned(), observed).await.unwrap();
    assert!(matches!(recovery, DialogueRecovery::Recovered(state) if state == "fresh"));
    Storage::<String>::remove_dialogue(writer, chat).await.unwrap();
}

#[cfg(feature = "atomic-dialogue-storage")]
#[tokio::test]
#[cfg_attr(not(CI_POSTGRES), ignore)]
async fn atomic_across_postgres_pools_preserves_undecodable_row() {
    use telorite::dispatching::dialogue::{AtomicInitError, Dialogue};

    let first = open_json_storage(1).await;
    let second = open_json_storage(1).await;
    let raw = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(JSON_TEST_DATABASE_URL)
        .await
        .unwrap();

    // The existing JSON test only uses 1, 11 and 256. Choose per-process
    // IDs and do not delete any row before proving this test created it.
    let id = i64::from(std::process::id()) * 3 + 9_001_900;
    let race_chat = ChatId(id);
    let a = Dialogue::new(first.clone(), race_chat);
    let b = Dialogue::new(second.clone(), race_chat);
    atomic_dialogue::assert_competing_insert(&a, &b).await;
    atomic_dialogue::assert_competing_initializers(first.clone(), second, ChatId(id + 2)).await;

    let corrupt_chat = ChatId(id + 1);
    let bytes = b"\x00\xffnot-json";
    sqlx::query("INSERT INTO teloxide_dialogues (chat_id, dialogue) VALUES ($1, $2)")
        .bind(corrupt_chat.0)
        .bind(bytes.as_slice())
        .execute(&raw)
        .await
        .unwrap();
    let corrupt = Dialogue::<String, _>::new(first, corrupt_chat);
    assert!(matches!(
        corrupt.get_or_default_atomic().await,
        Err(AtomicInitError::Storage(PostgresStorageError::SerdeError(_)))
    ));
    assert!(!corrupt.insert_if_absent("replacement".to_owned()).await.unwrap());
    let stored: Vec<u8> =
        sqlx::query_scalar("SELECT dialogue FROM teloxide_dialogues WHERE chat_id = $1")
            .bind(corrupt_chat.0)
            .fetch_one(&raw)
            .await
            .unwrap();
    assert_eq!(stored, bytes);

    a.exit().await.unwrap();
    corrupt.exit().await.unwrap();
    raw.close().await;
}
