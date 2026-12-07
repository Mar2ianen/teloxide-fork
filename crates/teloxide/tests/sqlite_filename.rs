#![cfg(any(feature = "sqlite-storage-nativetls", feature = "sqlite-storage-rustls"))]

use std::{fs, path::PathBuf};
use teloxide::{
    dispatching::dialogue::{serializer::Json, SqliteStorage, Storage},
    types::ChatId,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "teloxide-sqlite-{}-{:016x}",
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

async fn assert_literal_filename(name: &str) {
    let dir = TempDir::new();
    let path = dir.0.join(name);
    let path_str = path.to_str().unwrap();
    let storage = SqliteStorage::open(path_str, Json).await.unwrap();
    storage.update_dialogue(ChatId(1), String::from("persisted")).await.unwrap();
    assert!(path.is_file(), "did not create the requested path: {path:?}");

    let storage = SqliteStorage::open(path_str, Json).await.unwrap();
    let dialogue: Option<String> = storage.get_dialogue(ChatId(1)).await.unwrap();
    assert_eq!(dialogue.as_deref(), Some("persisted"));
}

#[tokio::test]
async fn percent_sequences_are_literal_filename_characters() {
    assert_literal_filename("state%20backup.sqlite").await;
}

#[cfg(unix)]
#[tokio::test]
async fn question_mark_is_a_literal_filename_character() {
    assert_literal_filename("state?backup.sqlite").await;
}

#[cfg(unix)]
#[tokio::test]
async fn file_uri_prefix_is_literal_in_a_relative_path() {
    let dir =
        TempDir(PathBuf::from(format!("file:teloxide-sqlite-{:016x}", rand::random::<u64>())));
    fs::create_dir(&dir.0).unwrap();
    let path = dir.0.join("state%20?backup.sqlite");
    let storage = SqliteStorage::open(path.to_str().unwrap(), Json).await.unwrap();
    drop(storage);
    assert!(path.is_file(), "did not create the requested path: {path:?}");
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
}
