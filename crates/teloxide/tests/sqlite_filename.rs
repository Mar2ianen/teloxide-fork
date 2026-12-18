#![cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]

use std::{
    fs,
    path::{Path, PathBuf},
};
use telorite::{
    dispatching::dialogue::{serializer::Json, SqliteStorage, Storage},
    types::ChatId,
};
use teloxide_storage::{
    v2::{KvStorage, Scope, ScopedKey},
    SqliteKvStorage,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new_in(parent: &Path, prefix: &str) -> Self {
        let path = parent.join(format!(
            "{prefix}teloxide-sqlite-{}-{:016x}",
            std::process::id(),
            rand::random::<u64>()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn assert_literal_filename(name: &str, parent: &Path, prefix: &str) {
    let legacy_dir = TempDir::new_in(parent, prefix);
    let path = legacy_dir.0.join(name);
    let path_str = path.to_str().unwrap();
    let storage = SqliteStorage::open(path_str, Json).await.unwrap();
    storage.update_dialogue(ChatId(1), String::from("persisted")).await.unwrap();
    assert!(path.is_file(), "legacy dialogue did not create the requested path: {path:?}");

    let storage = SqliteStorage::open(path_str, Json).await.unwrap();
    let dialogue: Option<String> = storage.get_dialogue(ChatId(1)).await.unwrap();
    assert_eq!(dialogue.as_deref(), Some("persisted"));

    // Test V2 independently of the legacy path's artifact.
    let v2_dir = TempDir::new_in(parent, prefix);
    let path = v2_dir.0.join(name);
    let path_str = path.to_str().unwrap();
    let key = ScopedKey::new(Scope::new("paths").unwrap(), "ordinary").unwrap();
    let storage = SqliteKvStorage::open(path_str).await.unwrap();
    storage.put(key.clone(), b"persisted".to_vec()).await.unwrap();
    assert!(path.is_file(), "V2 storage did not create the requested path: {path:?}");
    drop(storage);
    let storage = SqliteKvStorage::open(path_str).await.unwrap();
    assert_eq!(storage.get(&key).await.unwrap().as_deref(), Some(b"persisted".as_slice()));
}

#[tokio::test]
async fn percent_sequences_are_literal_filename_characters() {
    assert_literal_filename("state%20backup.sqlite", &std::env::temp_dir(), "").await;
}

#[cfg(unix)]
#[tokio::test]
async fn question_mark_is_a_literal_filename_character() {
    assert_literal_filename("state?backup.sqlite", &std::env::temp_dir(), "").await;
}

#[cfg(unix)]
#[tokio::test]
async fn file_uri_prefix_is_literal_in_a_relative_path() {
    assert_literal_filename("state%20?backup.sqlite", Path::new(""), "file:").await;
}

#[tokio::test]
async fn memory_storage_is_available_and_isolated() {
    let first = SqliteStorage::open(":memory:", Json).await.unwrap();
    first.clone().update_dialogue(ChatId(1), String::from("first")).await.unwrap();
    let dialogue: Option<String> = first.get_dialogue(ChatId(1)).await.unwrap();
    assert_eq!(dialogue.as_deref(), Some("first"));

    let second = SqliteStorage::open(":memory:", Json).await.unwrap();
    let dialogue: Option<String> = second.get_dialogue(ChatId(1)).await.unwrap();
    assert_eq!(dialogue, None);

    let key = ScopedKey::new(Scope::new("paths").unwrap(), "ordinary").unwrap();
    let first = SqliteKvStorage::open(":memory:").await.unwrap();
    first.put(key.clone(), b"first".to_vec()).await.unwrap();
    assert_eq!(first.get(&key).await.unwrap().as_deref(), Some(b"first".as_slice()));

    let second = SqliteKvStorage::open(":memory:").await.unwrap();
    assert_eq!(second.get(&key).await.unwrap(), None);
}
