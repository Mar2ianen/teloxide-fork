#[cfg(feature = "atomic-dialogue-storage")]
mod atomic_dialogue;
mod dialogue_contract;

use std::{
    fmt::{Debug, Display},
    fs,
    sync::Arc,
};
use teloxide::{
    dispatching::dialogue::{Serializer, SqliteStorage, SqliteStorageError, Storage},
    types::ChatId,
};

#[tokio::test(flavor = "multi_thread")]
async fn test_sqlite_json() {
    fs::create_dir("./test_db1").unwrap();
    let storage = SqliteStorage::open(
        "./test_db1/test_db1.sqlite",
        teloxide::dispatching::dialogue::serializer::Json,
    )
    .await
    .unwrap();
    test_sqlite(storage).await;
    fs::remove_dir_all("./test_db1").unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_sqlite_bincode() {
    fs::create_dir("./test_db2").unwrap();
    let storage = SqliteStorage::open(
        "./test_db2/test_db2.sqlite",
        teloxide::dispatching::dialogue::serializer::Bincode,
    )
    .await
    .unwrap();
    test_sqlite(storage).await;
    fs::remove_dir_all("./test_db2").unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_sqlite_cbor() {
    fs::create_dir("./test_db3").unwrap();
    let storage = SqliteStorage::open(
        "./test_db3/test_db3.sqlite",
        teloxide::dispatching::dialogue::serializer::Cbor,
    )
    .await
    .unwrap();
    test_sqlite(storage).await;
    fs::remove_dir_all("./test_db3").unwrap();
}

type Dialogue = String;

macro_rules! test_dialogues {
    ($storage:expr, $_0:expr, $_1:expr, $_2:expr) => {
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(1)).await.unwrap(), $_0);
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(11)).await.unwrap(), $_1);
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(256)).await.unwrap(), $_2);
    };
}

async fn test_sqlite<S>(storage: Arc<SqliteStorage<S>>)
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
        SqliteStorageError::DialogueNotFound
    ));

    // Bounded reference-model contract (#378), starting from the empty
    // state asserted above; restores emptiness afterwards.
    dialogue_contract::run_reference_model(storage.clone(), 2026, 300).await;
    dialogue_contract::cleanup_keys(&storage).await;
}

#[cfg(feature = "atomic-dialogue-storage")]
#[tokio::test(flavor = "multi_thread")]
async fn atomic_across_sqlite_pools_preserves_undecodable_row() {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use teloxide::dispatching::dialogue::{serializer::Json, AtomicInitError, Dialogue};

    let dir = format!("./test_db_atomic_{}", std::process::id());
    fs::create_dir(&dir).unwrap();
    let path = format!("{dir}/test.sqlite");
    let first = SqliteStorage::open(&path, Json).await.unwrap();
    let second = SqliteStorage::open(&path, Json).await.unwrap();
    let raw = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();

    let race_chat = ChatId(1);
    let a = Dialogue::new(first.clone(), race_chat);
    let b = Dialogue::new(second.clone(), race_chat);
    atomic_dialogue::assert_competing_insert(&a, &b).await;
    atomic_dialogue::assert_competing_initializers(first.clone(), second, ChatId(3)).await;

    let corrupt_chat = ChatId(2);
    let bytes = b"\x00\xffnot-json";
    sqlx::query("INSERT INTO teloxide_dialogues (chat_id, dialogue) VALUES (?, ?)")
        .bind(corrupt_chat.0)
        .bind(bytes.as_slice())
        .execute(&raw)
        .await
        .unwrap();
    let corrupt = Dialogue::<String, _>::new(first, corrupt_chat);
    assert!(matches!(
        corrupt.get_or_default_atomic().await,
        Err(AtomicInitError::Storage(SqliteStorageError::SerdeError(_)))
    ));
    assert!(!corrupt.insert_if_absent("replacement".to_owned()).await.unwrap());
    let stored: Vec<u8> =
        sqlx::query_scalar("SELECT dialogue FROM teloxide_dialogues WHERE chat_id = ?")
            .bind(corrupt_chat.0)
            .fetch_one(&raw)
            .await
            .unwrap();
    assert_eq!(stored, bytes);

    drop((a, b, corrupt));
    raw.close().await;
    fs::remove_dir_all(dir).unwrap();
}
