#[cfg(feature = "atomic-dialogue-storage")]
mod atomic_dialogue;
mod dialogue_contract;

use std::{
    fmt::{Debug, Display},
    sync::Arc,
};
use teloxide::{
    dispatching::dialogue::{RedisStorage, RedisStorageError, Serializer, Storage},
    types::ChatId,
};

#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn test_redis_json() {
    let storage = RedisStorage::open(
        "redis://127.0.0.1:7777",
        teloxide::dispatching::dialogue::serializer::Json,
    )
    .await
    .unwrap();
    test_redis(storage).await;
}

#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn test_redis_bincode() {
    let storage = RedisStorage::open(
        "redis://127.0.0.1:7778",
        teloxide::dispatching::dialogue::serializer::Bincode,
    )
    .await
    .unwrap();
    test_redis(storage).await;
}

#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn test_redis_cbor() {
    let storage = RedisStorage::open(
        "redis://127.0.0.1:7779",
        teloxide::dispatching::dialogue::serializer::Cbor,
    )
    .await
    .unwrap();
    test_redis(storage).await;
}

#[cfg(feature = "atomic-dialogue-storage")]
#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn atomic_across_redis_pools_preserves_undecodable_value() {
    use deadpool_redis::redis::{AsyncCommands, Client};
    use teloxide::dispatching::dialogue::{serializer::Json, AtomicInitError, Dialogue};

    let url = "redis://127.0.0.1:7777";
    let first = RedisStorage::open(url, Json).await.unwrap();
    let second = RedisStorage::open(url, Json).await.unwrap();
    // Disjoint from the other fixtures and from the two siblings below.
    let id = i64::from(std::process::id()) * 3 + 9_001_900;
    let a = Dialogue::new(first.clone(), ChatId(id));
    let b = Dialogue::new(second.clone(), ChatId(id));
    atomic_dialogue::assert_competing_insert(&a, &b).await;
    a.exit().await.unwrap();
    atomic_dialogue::assert_competing_initializers(first.clone(), second, ChatId(id + 1)).await;

    // Model a value left behind by a different serializer. Seed only if the
    // test owns this key, and compare stored bytes via a separate connection.
    let mut raw = Client::open(url).unwrap().get_multiplexed_async_connection().await.unwrap();
    let corrupt_key = id + 2;
    let bytes = b"\x00\xffnot-json";
    assert!(raw.set_nx::<_, _, bool>(corrupt_key, bytes.as_slice()).await.unwrap());
    let dialogue = Dialogue::<String, _>::new(first, ChatId(corrupt_key));
    let read = dialogue.get_or_default_atomic().await;
    let inserted = dialogue.insert_if_absent("replacement".to_owned()).await;
    let stored: Vec<u8> = raw.get(corrupt_key).await.unwrap();
    dialogue.exit().await.unwrap();

    assert!(matches!(read, Err(AtomicInitError::Storage(RedisStorageError::SerdeError(_)))));
    assert!(!inserted.unwrap());
    assert_eq!(stored, bytes);
}

type Dialogue = String;

macro_rules! test_dialogues {
    ($storage:expr, $_0:expr, $_1:expr, $_2:expr) => {
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(1)).await.unwrap(), $_0);
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(11)).await.unwrap(), $_1);
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(256)).await.unwrap(), $_2);
    };
}

async fn test_redis<S>(storage: Arc<RedisStorage<S>>)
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
        RedisStorageError::DialogueNotFound
    ));

    // Bounded reference-model contract (#378), starting from the empty
    // state asserted above; restores emptiness afterwards.
    dialogue_contract::run_reference_model(storage.clone(), 2026, 300).await;
    dialogue_contract::cleanup_keys(&storage).await;
}
