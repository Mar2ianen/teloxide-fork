#![cfg(not(target_family = "wasm"))]

use std::{io::SeekFrom, path::PathBuf};

use futures::StreamExt as _;
use teloxide_core::{
    net::{stream_local_file, Download},
    Bot,
};
use tokio::{
    fs::File,
    io::{AsyncSeekExt as _, AsyncWriteExt as _},
};

struct RemoveFile(PathBuf);

impl Drop for RemoveFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn fixture() -> (RemoveFile, File) {
    let path = std::env::temp_dir().join(format!("teloxide-local-stream-{}", uuid::Uuid::new_v4()));
    let file = File::options().write(true).create_new(true).open(&path).await.unwrap();
    (RemoveFile(path), file)
}

#[tokio::test]
async fn trusted_file_stream_preserves_bytes_cursor_and_eof() {
    let (path, mut writer) = fixture().await;
    let payload: Vec<u8> = (0..400_123).map(|i| (i % 251) as u8).collect();
    writer.write_all(&payload).await.unwrap();
    writer.flush().await.unwrap();
    drop(writer);

    let mut file = File::open(&path.0).await.unwrap();
    file.seek(SeekFrom::Start(123)).await.unwrap();
    let mut chunks = std::pin::pin!(stream_local_file(file));
    let mut contents = Vec::new();
    let mut count = 0;
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.unwrap();
        assert!(!chunk.is_empty());
        assert!(chunk.len() <= 128 * 1024);
        contents.extend_from_slice(&chunk);
        count += 1;
    }
    assert!(count > 1);
    assert_eq!(contents, payload[123..]);
}

#[tokio::test]
async fn write_only_handle_yields_one_io_error_then_ends() {
    let (_path, writer) = fixture().await;
    let mut chunks = std::pin::pin!(stream_local_file(writer));
    assert!(matches!(chunks.next().await, Some(Err(_))));
    assert!(chunks.next().await.is_none());
}

#[test]
fn http_download_stream_keeps_the_reqwest_error_contract() {
    fn require_http_contract<T: Download<StreamErr = reqwest::Error>>() {}
    require_http_contract::<Bot>();
}
