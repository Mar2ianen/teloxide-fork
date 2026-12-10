//! Bounded reference-model contract runs for locally available
//! backends (#378): InMem and SQLite. PostgreSQL/Redis execute the
//! same model functions under their CI gates (see their test files).

mod dialogue_contract;

use teloxide::dispatching::dialogue::InMemStorage;
#[cfg(feature = "atomic-dialogue-storage")]
use teloxide::{dispatching::dialogue::AtomicStorage as _, types::ChatId};

#[tokio::test(flavor = "multi_thread")]
async fn inmem_reference_model() {
    let storage = InMemStorage::new();
    dialogue_contract::run_reference_model(storage.clone(), 42, 300).await;
    dialogue_contract::run_reference_model(InMemStorage::new(), 0xDEAD_BEEF, 300).await;
}

#[cfg(feature = "atomic-dialogue-storage")]
#[tokio::test(flavor = "multi_thread")]
async fn inmem_atomic_reference_model_and_race() {
    let storage = InMemStorage::new();
    dialogue_contract::run_atomic_reference_model(storage.clone(), 7, 200).await;
    dialogue_contract::run_concurrent_insert_race(storage, ChatId(4242)).await;
}

#[cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]
mod sqlite {
    use std::{fmt, fs};

    #[cfg(feature = "atomic-dialogue-storage")]
    use teloxide::dispatching::dialogue::AtomicStorage as _;
    use teloxide::{
        dispatching::dialogue::{serializer::Json, Serializer, SqliteStorage, Storage},
        types::ChatId,
    };

    use super::dialogue_contract;

    fn temp_dir(tag: &str) -> String {
        let dir = format!("./test_db_contract_{tag}_{}", std::process::id());
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sqlite_reference_model_and_restart_persistence() {
        let dir = temp_dir("model");
        let path = format!("{dir}/test.sqlite");
        let storage = SqliteStorage::open(&path, Json).await.unwrap();
        dialogue_contract::run_reference_model(storage.clone(), 1234, 300).await;

        // Persistence: values written before a restart survive it verbatim.
        storage.clone().update_dialogue(ChatId(777), "persisted".to_owned()).await.unwrap();
        drop(storage);
        let reopened = SqliteStorage::open(&path, Json).await.unwrap();
        let persisted_value: Option<String> =
            reopened.clone().get_dialogue(ChatId(777)).await.unwrap();
        assert_eq!(persisted_value.as_deref(), Some("persisted"));
        dialogue_contract::cleanup_keys(&reopened).await;
        let _ = <SqliteStorage<Json> as Storage<String>>::remove_dialogue(
            reopened.clone(),
            ChatId(777),
        )
        .await;
        drop(reopened);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(feature = "atomic-dialogue-storage")]
    #[tokio::test(flavor = "multi_thread")]
    async fn sqlite_atomic_reference_model_and_race() {
        let dir = temp_dir("atomic");
        let path = format!("{dir}/test.sqlite");
        let storage = SqliteStorage::open(&path, Json).await.unwrap();
        dialogue_contract::run_atomic_reference_model(storage.clone(), 99, 200).await;
        dialogue_contract::run_concurrent_insert_race(storage.clone(), ChatId(4242)).await;
        dialogue_contract::cleanup_keys(&storage).await;
        let _ = <SqliteStorage<Json> as Storage<String>>::remove_dialogue(
            storage.clone(),
            ChatId(4242),
        )
        .await;
        drop(storage);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Serializer that rejects one sentinel value, to pin rejected-transition
    /// atomicity: a failed update/insert must leave prior state untouched.
    #[derive(Debug)]
    struct FailOnMarker;

    #[derive(Debug)]
    enum FailError {
        Rejected,
    }

    impl fmt::Display for FailError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("sentinel serialization rejected")
        }
    }

    impl std::error::Error for FailError {}

    impl Serializer<String> for FailOnMarker {
        type Error = FailError;

        fn serialize(&self, val: &String) -> Result<Vec<u8>, Self::Error> {
            if val == "FAIL" {
                Err(FailError::Rejected)
            } else {
                Json.serialize(val).map_err(|_| FailError::Rejected)
            }
        }

        fn deserialize(&self, data: &[u8]) -> Result<String, Self::Error> {
            Json.deserialize(data).map_err(|_| FailError::Rejected)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sqlite_serialization_failure_preserves_prior_state() {
        let dir = temp_dir("serfail");
        let path = format!("{dir}/test.sqlite");
        let storage = SqliteStorage::open(&path, FailOnMarker).await.unwrap();
        let chat = ChatId(555);

        storage.clone().update_dialogue(chat, "ok".to_owned()).await.unwrap();
        assert!(storage.clone().update_dialogue(chat, "FAIL".to_owned()).await.is_err());
        assert_eq!(
            storage.clone().get_dialogue(chat).await.unwrap().as_deref(),
            Some("ok"),
            "failed update must not clobber the stored value"
        );
        drop(storage);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(feature = "atomic-dialogue-storage")]
    #[tokio::test(flavor = "multi_thread")]
    async fn sqlite_failed_atomic_insert_leaves_key_absent() {
        let dir = temp_dir("serfail_atomic");
        let path = format!("{dir}/test.sqlite");
        let storage = SqliteStorage::open(&path, FailOnMarker).await.unwrap();
        let chat = ChatId(556);

        assert!(storage.clone().insert_dialogue_if_absent(chat, "FAIL".to_owned()).await.is_err());
        assert_eq!(storage.clone().get_dialogue(chat).await.unwrap(), None);
        drop(storage);
        fs::remove_dir_all(&dir).unwrap();
    }
}
