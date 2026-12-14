use serde_json::Value;
use teloxide_core::types::{File, FileDownloadPathError, StoredUpdate, UpdateKind};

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

#[test]
fn no_download_path_has_a_typed_error_before_transport() {
    for (field, expected) in [
        ("", FileDownloadPathError::Missing),
        (r#","file_path":null"#, FileDownloadPathError::Missing),
        (r#","file_path":"""#, FileDownloadPathError::Empty),
    ] {
        let file: File = serde_json::from_str(&format!("{{{FILE_META}{field}}}")).unwrap();
        assert_eq!(file.download_path(), Err(expected));
    }
}

#[test]
fn ron_round_trip_preserves_absence_zero_and_legacy_u32_max() {
    let ids = r#""file_id":"id","file_unique_id":"unique""#;
    for (size, path) in [(None, None), (Some(0), Some("")), (Some(u64::from(u32::MAX)), Some("x"))]
    {
        let mut wire = serde_json::from_str::<Value>(&format!("{{{ids}}}")).unwrap();
        if let Some(size) = size {
            wire["file_size"] = size.into();
        }
        if let Some(path) = path {
            wire["file_path"] = path.into();
        }
        let file: File = serde_json::from_value(wire).unwrap();
        let ron = ron::to_string(&file).unwrap();
        let restored: File = ron::from_str(&ron).unwrap();
        assert_eq!(restored.size, size);
        assert_eq!(restored.path.as_deref(), path);
    }
}

#[test]
fn legacy_ron_flattened_file_map_can_be_migrated() {
    // Produced by the previous File serializer. IMPLICIT_SOME is an
    // explicit import option, not a change to the default RON decoder.
    use ron::{extensions::Extensions, Options};
    let old = r#"{"file_id":"id","file_unique_id":"unique","file_size":4294967295,"file_path":""}"#;
    let migrated: File =
        Options::default().with_default_extension(Extensions::IMPLICIT_SOME).from_str(old).unwrap();
    assert_eq!(migrated.size, Some(u64::from(u32::MAX)));
    assert_eq!(migrated.path.as_deref(), Some(""));
}

#[test]
fn repeated_file_fields_are_not_silently_overwritten() {
    let repeated = r#"{"file_id":"id","file_unique_id":"unique","file_path":null,"file_path":"x"}"#;
    let error = serde_json::from_str::<File>(repeated).unwrap_err();
    assert!(error.to_string().contains("duplicate field"));
}
