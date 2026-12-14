use std::ops::Deref;

use derive_more::derive::From;
use serde::{Deserialize, Serialize};

/// Represents file metadata returned by Telegram.
///
/// When a download path is provided, obtain it with [`File::download_path`].
/// A path returned by [`GetFile`] is guaranteed to remain valid for at least
/// one hour. Call [`GetFile`] again when it expires.
///
/// ```compile_fail,E0308
/// use teloxide_core::types::File;
/// fn old(file: &File) -> &str { &file.path }
/// ```
/// ```
/// use teloxide_core::types::{File, FileDownloadPathError};
/// fn migrated(file: &File) -> Result<&str, FileDownloadPathError> {
///     file.download_path()
/// }
/// ```
///
/// [The official docs](https://core.telegram.org/bots/api#file).
///
/// [`GetFile`]: crate::payloads::GetFile
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct File {
    /// Metadata of the file.
    ///
    /// Note that [`FileMeta`]'s fields are available on `File` too (via deref
    /// coercion).
    #[serde(flatten)]
    pub meta: FileMeta,

    /// An absent or null path decodes as `None`. An explicit empty string is
    /// preserved but cannot be used to download this file.
    #[serde(default, rename = "file_path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl<'de> Deserialize<'de> for File {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error as _, IgnoredAny, MapAccess, Visitor};

        struct WireFile;

        impl<'de> Visitor<'de> for WireFile {
            type Value = File;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a map of Telegram file metadata")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<File, A::Error> {
                let (mut id, mut unique_id, mut size, mut path) = (None, None, None, None);
                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    // The flattened serializer writes string map keys. RON
                    // distinguishes those from bare struct identifiers, so
                    // deriving Deserialize for the flattened struct cannot
                    // read its own output. Read each wire value directly.
                    macro_rules! read_once {
                        ($slot:ident, $name:literal) => {{
                            if $slot.is_some() {
                                return Err(A::Error::duplicate_field($name));
                            }
                            $slot = Some(map.next_value()?);
                        }};
                    }
                    match key.as_ref() {
                        "file_id" => read_once!(id, "file_id"),
                        "file_unique_id" => read_once!(unique_id, "file_unique_id"),
                        "file_size" => read_once!(size, "file_size"),
                        "file_path" => read_once!(path, "file_path"),
                        _ => {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(File {
                    meta: FileMeta {
                        id: id.ok_or_else(|| A::Error::missing_field("file_id"))?,
                        unique_id: unique_id
                            .ok_or_else(|| A::Error::missing_field("file_unique_id"))?,
                        size: size.flatten(),
                    },
                    path: path.flatten(),
                })
            }
        }

        deserializer.deserialize_map(WireFile)
    }
}

/// Why a Telegram file cannot be downloaded by its recorded path.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum FileDownloadPathError {
    /// Telegram did not supply a file path.
    #[error("Telegram did not provide a file path")]
    Missing,
    /// Telegram supplied an empty file path.
    #[error("Telegram provided an empty file path")]
    Empty,
}

impl File {
    /// Returns the recorded path or a typed error before invoking a transport.
    /// This does not open a file, check its existence, or choose a download
    /// backend.
    pub fn download_path(&self) -> Result<&str, FileDownloadPathError> {
        match self.path.as_deref() {
            None => Err(FileDownloadPathError::Missing),
            Some("") => Err(FileDownloadPathError::Empty),
            Some(path) => Ok(path),
        }
    }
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

    /// File size in bytes, if provided by Telegram.
    ///
    /// ```compile_fail,E0308
    /// use teloxide_core::types::FileMeta;
    /// fn old(meta: FileMeta) -> u32 { meta.size }
    /// ```
    /// ```
    /// use teloxide_core::types::FileMeta;
    /// fn migrated(meta: FileMeta) -> Option<u64> {
    ///     meta.size
    /// }
    /// ```
    ///
    /// The Bot API documents sizes with up to 52 significant bits for several
    /// file objects. An explicit size of zero is distinct from an absent size.
    /// Decoding also tolerates JSON `null` as absent; it is not a documented
    /// size value and is never serialized as `null`.
    #[serde(default, rename = "file_size", skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// Allows access to [`FileMeta`]'s fields for [`File`].
///
/// ## Examples
///
/// ```rust
/// use teloxide_core::types::{File, FileId, FileUniqueId};
/// #
/// # let get_file = || File { meta: teloxide_core::types::FileMeta { id: FileId(String::new()), unique_id: FileUniqueId(String::new()), size: Some(0) }, path: None };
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
                path: Some("FILE_PATH".to_owned()),
            }
        );
        assert_eq!(
            serde_json::to_value(&file).unwrap(),
            serde_json::from_str::<serde_json::Value>(json).unwrap()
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
                path: Some("FILE_PATH".to_owned()),
            }
        );
    }

    #[test]
    fn file_size_preserves_wire_integers_and_omits_absence() {
        let ids = r#""file_id":"id","file_unique_id":"unique""#;
        for size in [0_u64, 42, 1 << 31, u64::from(u32::MAX), 1 << 32, (1 << 52) - 1] {
            let input = format!(r#"{{{ids},"file_path":"file/path","file_size":{size}}}"#);
            let file: File = serde_json::from_str(&input).unwrap();
            assert_eq!(file.size, Some(size));
            assert_eq!(serde_json::to_value(&file).unwrap()["file_size"].as_u64(), Some(size));
        }

        for field in ["", r#","file_size":null"#] {
            let meta: FileMeta = serde_json::from_str(&format!("{{{ids}{field}}}")).unwrap();
            assert_eq!(meta.size, None);
            assert!(serde_json::to_value(meta).unwrap().get("file_size").is_none());
        }
    }

    #[test]
    fn file_size_rejects_non_unsigned_integer_values() {
        for size in ["-1", "1.5", r#""42""#, "18446744073709551616"] {
            let input =
                format!(r#"{{"file_id":"id","file_unique_id":"unique","file_size":{size}}}"#);
            assert!(serde_json::from_str::<FileMeta>(&input).is_err(), "{input}");
            assert!(serde_json::from_str::<File>(&input).is_err(), "{input}");
        }
    }

    #[test]
    fn persisted_message_keeps_explicit_old_size_and_nested_absence() {
        use crate::types::{StoredUpdate, UpdateKind};

        for size in [u64::from(u32::MAX), (1 << 52) - 1] {
            let wire = format!(
                r#"{{
                "format":"teloxide.stored-update","version":1,"kind":"update",
                "update":{{"update_id":42,"message":{{"message_id":1,"date":0,
                    "chat":{{"id":1,"type":"private"}},
                    "document":{{
                        "file_id":"document","file_unique_id":"unique","file_size":{size},
                        "thumbnail":{{"file_id":"thumb","file_unique_id":"unique-thumb","width":1,"height":1}}
                    }}
                }}}}
            }}"#
            );
            let stored: StoredUpdate = serde_json::from_str(&wire).unwrap();
            let serialized = serde_json::to_value(&stored).unwrap();
            let document = &serialized["update"]["message"]["document"];
            assert_eq!(document["file_size"].as_u64(), Some(size));
            assert!(document["thumbnail"].get("file_size").is_none());

            let UpdateKind::Message(message) = stored.into_update().kind else {
                panic!("expected a message");
            };
            let document = message.document().unwrap();
            assert_eq!(document.file.size, Some(size));
            assert_eq!(document.thumbnail.as_ref().unwrap().file.size, None);
        }
    }

    #[test]
    fn passport_file_tolerates_omitted_size_without_inventing_one() {
        use crate::types::{EncryptedPassportElement, EncryptedPassportElementKind};

        let input = r#"{
            "type":"utility_bill","hash":"hash","files":[
                {"file_id":"a","file_unique_id":"first","file_date":0},
                {"file_id":"b","file_unique_id":"second","file_date":0,"file_size":42}
            ]
        }"#;
        let element: EncryptedPassportElement = serde_json::from_str(input).unwrap();
        let EncryptedPassportElementKind::UtilityBill(bill) = &element.kind else {
            panic!("expected file-bearing passport element");
        };
        assert_eq!(bill.files[0].size, None);
        assert_eq!(bill.files[1].size, Some(42));
        let output = serde_json::to_value(element).unwrap();
        assert!(output["files"][0].get("file_size").is_none());
        assert_eq!(output["files"][1]["file_size"].as_u64(), Some(42));
    }
}
