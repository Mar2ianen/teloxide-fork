use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use teloxide_core::types::{
    Animation, Audio, Document, EncryptedPassportElementKind, File, FileMeta, LivePhoto, Message,
    PassportFile, PhotoSize, Sticker, Update, UpdateKind, Video, VideoNote, VideoQuality, Voice,
};

// Representability at the shared DTO boundary is not a promise that Telegram
// accepts every value for every media kind.
const SIZES: [Option<u64>; 6] =
    [None, Some(0), Some(1 << 31), Some(u32::MAX as u64), Some(1 << 32), Some((1 << 52) - 1)];

fn file_payload(mut fields: Value, size: Option<u64>) -> Value {
    let fields = fields.as_object_mut().unwrap();
    fields.insert("file_id".into(), json!("fixture-file"));
    fields.insert("file_unique_id".into(), json!("fixture-unique"));
    if let Some(size) = size {
        fields.insert("file_size".into(), json!(size));
    }
    Value::Object(std::mem::take(fields))
}

fn read<T: DeserializeOwned>(wire: &Value) -> T {
    serde_json::from_str(&wire.to_string()).unwrap()
}

fn assert_size_in_wire(wire: &Value, size: Option<u64>, context: &str) {
    assert_eq!(wire.get("file_size"), size.map(|size| json!(size)).as_ref(), "{context}");
}

fn check_direct<T: DeserializeOwned + Serialize>(fields: Value, get: impl Fn(&T) -> Option<u64>) {
    let name = std::any::type_name::<T>();
    for expected in SIZES {
        let value: T = read(&file_payload(fields.clone(), expected));
        assert_eq!(get(&value), expected, "{name}");
        assert_size_in_wire(&serde_json::to_value(value).unwrap(), expected, name);
    }
}

#[test]
fn shared_metadata_and_standalone_file_sizes_preserve_none_zero_and_width() {
    check_direct::<FileMeta>(json!({}), |x| x.size);
    check_direct::<File>(json!({}), |x| x.meta.size);
    check_direct::<Animation>(json!({"width":1,"height":1,"duration":2}), |x| x.file.size);
    check_direct::<Audio>(json!({"duration":2}), |x| x.file.size);
    check_direct::<Document>(json!({}), |x| x.file.size);
    check_direct::<PassportFile>(json!({"file_date":1700000000}), |x| x.file.size);
    check_direct::<PhotoSize>(json!({"width":1,"height":1}), |x| x.file.size);
    check_direct::<Sticker>(json!({"type":"regular","width":1,"height":1}), |x| x.file.size);
    check_direct::<Video>(json!({"width":1,"height":1,"duration":2}), |x| x.file.size);
    check_direct::<VideoNote>(json!({"length":1,"duration":2}), |x| x.file.size);
    check_direct::<Voice>(json!({"duration":2}), |x| x.file.size);
    check_direct::<LivePhoto>(json!({"width":1,"height":1,"duration":2}), |x| x.file_size);
    check_direct::<VideoQuality>(json!({"width":1,"height":1,"codec":"fixture"}), |x| x.file_size);

    for (spelling, expect_ok) in [
        ("null", true),
        ("-1", false),
        ("1.5", false),
        (r#""1""#, false),
        ("18446744073709551616", false),
    ] {
        let wire = format!(
            r#"{{"file_id":"fixture-file","file_unique_id":"fixture-unique","file_size":{spelling}}}"#
        );
        let meta = serde_json::from_str::<FileMeta>(&wire);
        let file = serde_json::from_str::<File>(&wire);
        assert_eq!(meta.is_ok(), expect_ok, "FileMeta: {spelling}");
        assert_eq!(file.is_ok(), expect_ok, "File: {spelling}");
        if let (Ok(meta), Ok(file)) = (meta, file) {
            assert_eq!(meta.size, None);
            assert_eq!(file.size, None);
            assert_size_in_wire(&serde_json::to_value(meta).unwrap(), None, "FileMeta");
            assert_size_in_wire(&serde_json::to_value(file).unwrap(), None, "File");
        }
    }
}

fn check_envelopes(
    key: &str,
    path: &str,
    wrap_file: impl Fn(Option<u64>) -> Value,
    read_size: impl Fn(&Message) -> Option<Option<u64>>,
) {
    for expected in SIZES {
        let mut wire = json!({
            "message_id": 1,
            "date": 1700000000,
            "chat": {"id": 7, "type":"private", "first_name":"Fixture"}
        });
        wire.as_object_mut().unwrap().insert(key.into(), wrap_file(expected));
        let message: Message = read(&wire);
        assert_eq!(read_size(&message), Some(expected), "Message{path}");
        let rendered = serde_json::to_value(message).unwrap();
        assert_size_in_wire(rendered.pointer(path).unwrap(), expected, path);

        let update: Update = read(&json!({"update_id": 1, "message": wire}));
        let UpdateKind::Message(message) = &update.kind else {
            panic!("expected typed UpdateKind::Message for {path}");
        };
        assert_eq!(read_size(message), Some(expected), "Update{path}");
        let rendered = serde_json::to_value(update).unwrap();
        assert_size_in_wire(rendered["message"].pointer(path).unwrap(), expected, path);
    }
}

#[test]
fn media_sizes_remain_typed_through_message_and_update() {
    macro_rules! media {
        ($name:ident, $fields:expr, $size:expr) => {
            check_envelopes(
                stringify!($name),
                concat!("/", stringify!($name)),
                |size| file_payload($fields, size),
                |message| message.$name().map($size),
            );
        };
    }
    media!(animation, json!({"width":1,"height":1,"duration":2}), |x: &Animation| x.file.size);
    media!(audio, json!({"duration":2}), |x: &Audio| x.file.size);
    media!(document, json!({}), |x: &Document| x.file.size);
    media!(sticker, json!({"type":"regular","width":1,"height":1}), |x: &Sticker| x.file.size);
    media!(video, json!({"width":1,"height":1,"duration":2}), |x: &Video| x.file.size);
    media!(video_note, json!({"length":1,"duration":2}), |x: &VideoNote| x.file.size);
    media!(voice, json!({"duration":2}), |x: &Voice| x.file.size);
    media!(live_photo, json!({"width":1,"height":1,"duration":2}), |x: &LivePhoto| x.file_size);
    check_envelopes(
        "photo",
        "/photo/0",
        |size| json!([file_payload(json!({"width":1,"height":1}), size)]),
        |message| message.photo()?.first().map(|x| x.file.size),
    );
    check_envelopes(
        "video",
        "/video/qualities/0",
        |size| {
            file_payload(
                json!({
                    "width": 1, "height": 1, "duration": 2,
                    "qualities": [file_payload(json!({"width":1,"height":1,"codec":"fixture"}), size)]
                }),
                None,
            )
        },
        |message| message.video()?.qualities.as_deref()?.first().map(|x| x.file_size),
    );
    check_envelopes(
        "passport_data",
        "/passport_data/data/0/files/0",
        |size| {
            json!({
                "data": [{
                    "type":"utility_bill", "hash":"fixture",
                    "files":[file_payload(json!({"file_date":1700000000}), size)]
                }],
                "credentials":{"data":"fixture","hash":"fixture","secret":"synthetic"}
            })
        },
        |message| match &message.passport_data()?.data.first()?.kind {
            EncryptedPassportElementKind::UtilityBill(bill) => {
                bill.files.first().map(|x| x.file.size)
            }
            _ => None,
        },
    );
}
