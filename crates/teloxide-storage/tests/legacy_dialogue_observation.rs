#![cfg(all(
    feature = "dialogue",
    any(
        feature = "postgres-storage-nativetls",
        feature = "postgres-storage-rustls",
        feature = "redis-storage"
    )
))]

use std::{fmt::Debug, sync::Arc};

use serde_json::{json, Value};
use teloxide_core::types::ChatId;
use teloxide_storage::{serializer::Json, DialogueRecovery, ObservedDialogue, Storage};

async fn observes_incompatible_state_without_rewriting<S>(storage: Arc<S>, chat: ChatId)
where
    S: Storage<String> + Storage<Value> + Send + Sync + 'static,
    <S as Storage<String>>::Error: Debug,
    <S as Storage<Value>>::Error: Debug,
{
    assert!(matches!(
        Storage::<String>::observe_dialogue(storage.clone(), chat).await.unwrap(),
        ObservedDialogue::Absent(_)
    ));

    let old_state = json!({"state": "v1"});
    storage.clone().update_dialogue(chat, old_state.clone()).await.unwrap();
    let observation = Storage::<String>::observe_dialogue(storage.clone(), chat).await.unwrap();
    assert!(matches!(&observation, ObservedDialogue::Undecodable(_)));
    assert!(matches!(
        storage.clone().recover_dialogue(chat, "new".to_owned(), observation).await.unwrap(),
        DialogueRecovery::Unsupported
    ));
    assert_eq!(
        Storage::<Value>::get_dialogue(storage.clone(), chat).await.unwrap(),
        Some(old_state)
    );

    storage.clone().update_dialogue(chat, "current".to_owned()).await.unwrap();
    assert!(matches!(
        Storage::<String>::observe_dialogue(storage.clone(), chat).await.unwrap(),
        ObservedDialogue::Present(state) if state == "current"
    ));
    Storage::<String>::remove_dialogue(storage, chat).await.unwrap();
}

#[cfg(any(feature = "postgres-storage-nativetls", feature = "postgres-storage-rustls"))]
#[cfg_attr(not(CI_POSTGRES), ignore = "requires a disposable PostgreSQL database")]
#[tokio::test]
async fn postgres_legacy_dialogue_observation() {
    use teloxide_storage::{PostgresStorage, PostgresStorageError};

    let url = std::env::var("TELOXIDE_STORAGE_TEST_POSTGRES_URL").unwrap_or_else(|_| {
        "postgres://teloxide:rewrite_it_in_rust@localhost:5432/test_postgres_json".to_owned()
    });
    let storage = PostgresStorage::open(&url, 1, Json).await.unwrap();
    assert!(!Storage::<String>::is_decode_error(
        storage.as_ref(),
        &PostgresStorageError::PostgresError(sqlx::Error::PoolClosed)
    ));
    observes_incompatible_state_without_rewriting(
        storage,
        ChatId(1_911_927 + i64::from(std::process::id())),
    )
    .await;
}

#[cfg(feature = "redis-storage")]
#[cfg_attr(not(CI_REDIS), ignore = "requires a disposable Redis database")]
#[tokio::test]
async fn redis_legacy_dialogue_observation() {
    use teloxide_storage::{RedisStorage, RedisStorageError};

    let url = std::env::var("TELOXIDE_STORAGE_TEST_REDIS_URL")
        .unwrap_or_else(|_| "redis://127.0.0.1:7779/15".to_owned());
    let storage = RedisStorage::open(&url, Json).await.unwrap();
    assert!(!Storage::<String>::is_decode_error(
        storage.as_ref(),
        &RedisStorageError::DialogueNotFound
    ));
    observes_incompatible_state_without_rewriting(
        storage,
        ChatId(1_911_927 + i64::from(std::process::id())),
    )
    .await;
}
