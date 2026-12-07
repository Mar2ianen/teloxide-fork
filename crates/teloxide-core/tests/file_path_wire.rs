use serde_json::Value;
use teloxide_core::types::{File, StoredUpdate, UpdateKind};

const FILE_META: &str = r#""file_id":"file","file_unique_id":"unique","file_size":42"#;

#[test]
fn path_preserves_empty_relative_and_local_paths() {
    for expected in ["", "images/photo.jpg", "/var/lib/bot-api/photo.jpg"] {
        let raw =
            format!(r#"{{{FILE_META},"file_path":{}}}"#, serde_json::to_string(expected).unwrap());
        let file: File = serde_json::from_str(&raw).unwrap();
        assert_eq!(file.path.as_deref(), Some(expected));
        let output = serde_json::to_value(&file).unwrap();
        assert_eq!(output["file_path"].as_str(), Some(expected));
        assert_eq!(serde_json::from_value::<File>(output).unwrap(), file);
    }
}

#[test]
fn path_tolerates_null_but_serializes_absence_by_omission() {
    for field in ["", r#","file_path":null"#] {
        let raw = format!("{{{FILE_META}{field}}}");
        let file: File = serde_json::from_str(&raw).unwrap();
        assert!(file.path.is_none());
        assert!(serde_json::to_value(file).unwrap().get("file_path").is_none());
    }
    for value in ["42", "false", "[]", "{}"] {
        let raw = format!(r#"{{{FILE_META},"file_path":{value}}}"#);
        assert!(serde_json::from_str::<File>(&raw).is_err(), "{raw}");
    }
}

#[test]
fn stored_sticker_preserves_optional_and_legacy_empty_premium_animation_paths() {
    for (field, expected) in [("", None), (r#","file_path":"""#, Some(""))] {
        let raw = format!(
            r#"{{
                "format":"teloxide.stored-update","version":1,"kind":"update",
                "update":{{"update_id":42,"message":{{"message_id":1,"date":0,
                    "chat":{{"id":1,"type":"private"}},
                    "sticker":{{
                        "file_id":"sticker","file_unique_id":"sticker-unique",
                        "type":"regular","width":512,"height":512,"is_animated":false,"is_video":false,
                        "premium_animation":{{{FILE_META}{field}}}
                    }}
                }}}}
            }}"#
        );
        let stored: StoredUpdate = serde_json::from_str(&raw).unwrap();
        let serialization: Value = serde_json::to_value(&stored).unwrap();
        let persisted_animation =
            &serialization["update"]["message"]["sticker"]["premium_animation"];
        assert_eq!(persisted_animation.get("file_path").and_then(Value::as_str), expected);
        if expected.is_none() {
            assert!(persisted_animation.get("file_path").is_none());
        }

        let UpdateKind::Message(message) = stored.into_update().kind else {
            panic!("expected a sticker message");
        };
        let animation = message.sticker().unwrap().premium_animation().unwrap();
        assert_eq!(animation.path.as_deref(), expected);
    }
}
