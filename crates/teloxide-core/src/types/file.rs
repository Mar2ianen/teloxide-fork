use std::ops::Deref;

use derive_more::derive::From;
use serde::{Deserialize, Serialize};

/// This object represents a file ready to be downloaded.
///
/// The file can be downloaded via the [`Bot::download_file(file_path, dst)`]
/// method. It is guaranteed that the path from [`GetFile`] will be valid for at
/// least 1 hour. When the path expires, a new one can be requested by calling
/// [`GetFile`].
///
/// [The official docs](https://core.telegram.org/bots/api#file).
///
/// [`GetFile`]: crate::payloads::GetFile
/// [`Bot::download_file(file_path, dst)`]: crate::net::Download::download_file
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct File {
    /// Metadata of the file.
    ///
    /// Note that [`FileMeta`]'s fields are available on `File` too (via deref
    /// coercion).
    #[serde(flatten)]
    pub meta: FileMeta,

    /// File path. Use [`Bot::download_file(file_path, dst)`] to get the file.
    ///
    /// [`Bot::download_file(file_path, dst)`]: crate::net::Download::download_file
    #[serde(default, rename = "file_path")]
    pub path: String,
}

/// Identifier for a file
#[derive(
    Default,
    Clone,
    Debug,
    derive_more::Display,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    From
)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
#[from(&'static str, String)]
pub struct FileId(pub String);

/// Unique identifier for a file, which is supposed to be the same over
/// time and for different bots. Can't be used to download or reuse the
/// file.
#[derive(
    Default,
    Clone,
    Debug,
    derive_more::Display,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    From
)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
#[from(&'static str, String)]
pub struct FileUniqueId(pub String);

/// Metadata of a [`File`].
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct FileMeta {
    /// Identifier for this file.
    #[serde(rename = "file_id")]
    pub id: FileId,

    /// Unique identifier for this file, which is supposed to be the same over
    /// time and for different bots. Can't be used to download or reuse the
    /// file.
    #[serde(rename = "file_unique_id")]
    pub unique_id: FileUniqueId,

    /// File size in bytes.
    ///
    /// `None` when the server did not report a size; absence is preserved
    /// on serialization instead of substituting a sentinel value. Sizes
    /// use the full documented domain (up to 52 significant bits).
    #[serde(rename = "file_size", default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// Allows access to [`FileMeta`]'s fields for [`File`].
///
/// ## Examples
///
/// ```rust
/// use teloxide_core::types::{File, FileId, FileUniqueId};
/// #
/// # let get_file = || File { meta: teloxide_core::types::FileMeta { id: FileId(String::new()), unique_id: FileUniqueId(String::new()), size: Some(0) }, path: String::new() };
/// let file: File = get_file();
///
/// let file_id: &FileId = &file.id;
/// let file_unique_id: &FileUniqueId = &file.unique_id;
/// let file_size: Option<u64> = file.size;
/// #
/// # let _ = (file_id, file_unique_id, file_size);
/// ```
impl Deref for File {
    type Target = FileMeta;

    fn deref(&self) -> &Self::Target {
        &self.meta
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{File, FileId, FileMeta, FileUniqueId};

    // As per <https://github.com/tdlib/telegram-bot-api/issues/192> file size is **not** optional,
    // But <https://github.com/tdlib/telegram-bot-api/issues/294> suggests that it can be missing in case Telegram servers are going insane.
    // Absence is preserved as `None` rather than substituted with a sentinel.
    #[test]
    fn no_file_size() {
        let json =
            r#"{"file_id":"FILE_ID","file_unique_id":"FILE_UNIQUE_ID","file_path":"FILE_PATH"}"#;
        let file: File = serde_json::from_str(json).unwrap();

        assert_eq!(
            file,
            File {
                meta: FileMeta {
                    id: FileId("FILE_ID".to_owned()),
                    unique_id: FileUniqueId("FILE_UNIQUE_ID".to_owned()),
                    size: None,
                },
                path: "FILE_PATH".to_owned(),
            }
        );
    }

    // In some places file metadata w/o path is returned. Make sure that we can
    // deserialize it.
    #[test]
    fn no_file_path() {
        let json = r#"{"file_id":"FILE_ID","file_unique_id":"FILE_UNIQUE_ID","file_size":42}"#;
        let file: FileMeta = serde_json::from_str(json).unwrap();

        assert_eq!(
            file,
            FileMeta {
                id: FileId("FILE_ID".to_owned()),
                unique_id: FileUniqueId("FILE_UNIQUE_ID".to_owned()),
                size: Some(42)
            }
        );
    }

    #[test]
    fn full_file() {
        let json = r#"{"file_id":"FILE_ID","file_unique_id":"FILE_UNIQUE_ID","file_size":42,"file_path":"FILE_PATH"}"#;
        let file: File = serde_json::from_str(json).unwrap();

        assert_eq!(
            file,
            File {
                meta: FileMeta {
                    id: FileId("FILE_ID".to_owned()),
                    unique_id: FileUniqueId("FILE_UNIQUE_ID".to_owned()),
                    size: Some(42),
                },
                path: "FILE_PATH".to_owned(),
            }
        );
    }
    #[test]
    fn file_size_boundaries_round_trip_exactly() {
        // Absent, zero, i32/u32 edges, u32::MAX+1 and the top of the
        // documented 52-bit domain: each value must survive decode into
        // the typed field and serialize back to the exact same JSON
        // number; absence must stay absent (no sentinel substitution),
        // including through the flattened `File` embedding.
        let cases: Vec<Option<u64>> = vec![
            None,
            Some(0),
            Some(1 << 31),
            Some(u64::from(u32::MAX)),
            Some(u64::from(u32::MAX) + 1),
            Some((1 << 52) - 1),
        ];
        for case in cases {
            let json = match case {
                Some(size) => format!(
                    r#"{{"file_id":"ID","file_unique_id":"UID","file_size":{size},"file_path":"P"}}"#
                ),
                None => r#"{"file_id":"ID","file_unique_id":"UID","file_path":"P"}"#.to_owned(),
            };
            let file: File = serde_json::from_str(&json).unwrap();
            assert_eq!(file.size, case, "{json}");
            let encoded = serde_json::to_value(&file).unwrap();
            match case {
                Some(size) => assert_eq!(encoded["file_size"], size, "{json}"),
                None => assert!(encoded.get("file_size").is_none(), "{encoded}"),
            }
        }
    }

    #[test]
    fn wide_file_size_decodes_in_containing_message() {
        use crate::types::Message;

        let wide = (1_u64 << 52) - 1;
        let message: Message = serde_json::from_value(serde_json::json!({
            "message_id": 1,
            "date": 1700000000,
            "chat": { "id": 42, "type": "private", "first_name": "Fixture" },
            "document": {
                "file_id": "ID",
                "file_unique_id": "UID",
                "file_name": "doc.bin",
                "mime_type": "application/octet-stream",
                "file_size": wide
            }
        }))
        .unwrap();
        assert_eq!(message.document().unwrap().file.size, Some(wide));
    }
}
