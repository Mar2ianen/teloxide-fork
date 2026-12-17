#![cfg(feature = "cbor-serializer")]

use serde_cbor::Value as CborValue;
use telorite::types::{Update, UpdateKind};

fn object<const N: usize>(entries: [(&'static str, CborValue); N]) -> CborValue {
    CborValue::Map(
        entries.into_iter().map(|(key, value)| (CborValue::Text(key.to_owned()), value)).collect(),
    )
}

fn known_update() -> CborValue {
    object([
        ("update_id", CborValue::Integer(42)),
        (
            "poll_answer",
            object([
                ("poll_id", CborValue::Text("poll".to_owned())),
                (
                    "user",
                    object([
                        ("id", CborValue::Integer(7)),
                        ("is_bot", CborValue::Bool(false)),
                        ("first_name", CborValue::Text("Ada".to_owned())),
                    ]),
                ),
                ("option_ids", CborValue::Array(vec![CborValue::Integer(0)])),
            ]),
        ),
    ])
}

fn unknown_update() -> CborValue {
    object([
        ("update_id", CborValue::Integer(43)),
        (
            "future_update",
            object([(
                "extension",
                CborValue::Array(vec![
                    CborValue::Integer(1),
                    CborValue::Bool(true),
                    CborValue::Null,
                ]),
            )]),
        ),
    ])
}

fn known_kind() -> CborValue {
    let CborValue::Map(mut update) = known_update() else { unreachable!() };
    update.remove(&CborValue::Text("update_id".to_owned()));
    CborValue::Map(update)
}

fn unknown_kind() -> CborValue {
    let CborValue::Map(mut update) = unknown_update() else { unreachable!() };
    update.remove(&CborValue::Text("update_id".to_owned()));
    CborValue::Map(update)
}

fn assert_update_formats(fixture: CborValue) {
    let json = serde_json::to_string(&fixture).expect("encode JSON");
    let expected = serde_json::from_str::<Update>(&json).expect("JSON Update");
    let value = serde_json::from_str::<serde_json::Value>(&json).expect("JSON Value");
    let from_value = serde_json::from_value::<Update>(value).expect("Value Update");
    let cbor = serde_cbor::to_vec(&fixture).expect("encode CBOR");
    let from_cbor = serde_cbor::from_slice::<Update>(&cbor).expect("CBOR Update");

    assert_eq!(from_value, expected);
    assert_eq!(from_cbor, expected);
}

fn assert_kind_formats(fixture: CborValue) {
    let json = serde_json::to_string(&fixture).expect("encode JSON");
    let expected = serde_json::from_str::<UpdateKind>(&json).expect("JSON UpdateKind");
    let value = serde_json::from_str::<serde_json::Value>(&json).expect("JSON Value");
    let from_value = serde_json::from_value::<UpdateKind>(value).expect("Value UpdateKind");
    let cbor = serde_cbor::to_vec(&fixture).expect("encode CBOR");
    let from_cbor = serde_cbor::from_slice::<UpdateKind>(&cbor).expect("CBOR UpdateKind");

    assert_eq!(from_value, expected);
    assert_eq!(from_cbor, expected);
}

#[test]
fn update_known_and_unknown_fixtures_match_json_value_and_cbor() {
    assert_update_formats(known_update());
    assert_update_formats(unknown_update());
}

#[test]
fn update_kind_known_and_unknown_fixtures_match_json_value_and_cbor() {
    assert_kind_formats(known_kind());
    assert_kind_formats(unknown_kind());
}

#[test]
fn update_id_requires_an_unsigned_integer() {
    let valid = r#"{"update_id":42,"future_update":{}}"#;
    assert_eq!(serde_json::from_str::<Update>(valid).unwrap().id.0, 42);

    for id in [r#""42""#, "42.0", "true", "null", "-1", "4294967296"] {
        let fixture = format!(r#"{{"update_id":{id},"future_update":{{}}}}"#);
        assert!(
            serde_json::from_str::<Update>(&fixture).is_err(),
            "Update must reject non-u32 update_id {id}"
        );
    }
}

#[test]
fn raw_marker_shaped_update_id_is_not_a_typed_id() {
    let wire = r#"{"update_id":{"$serde_json::private::Number":"42"},"future_update":{}}"#;
    assert!(
        serde_json::from_str::<Update>(wire).is_err(),
        "raw object-shaped update_id must be rejected, including with arbitrary_precision"
    );
}

#[test]
fn normalized_value_cannot_recover_marker_shaped_id_input() {
    let wire = r#"{"update_id":{"$serde_json::private::Number":"42"},"future_update":{}}"#;
    let value = serde_json::from_str::<serde_json::Value>(wire).expect("parse JSON Value");
    let normalized_id = &value["update_id"];

    if normalized_id.as_u64() == Some(42) {
        // With arbitrary_precision, serde_json has already normalized the
        // private marker-shaped object to a Number. A Value deserializer
        // cannot recover the original wire shape.
        assert_eq!(serde_json::from_value::<Update>(value).unwrap().id.0, 42);
    } else {
        assert!(
            normalized_id.is_object(),
            "without marker normalization, the source object remains visible"
        );
        assert!(serde_json::from_value::<Update>(value).is_err());
    }
}

#[test]
fn update_id_range_rejection_is_preserved_for_cbor() {
    for id in [-1, 4_294_967_296] {
        let fixture =
            object([("update_id", CborValue::Integer(id)), ("future_update", object([]))]);
        let cbor = serde_cbor::to_vec(&fixture).expect("encode CBOR");

        assert!(
            serde_cbor::from_slice::<Update>(&cbor).is_err(),
            "Update must reject out-of-range CBOR update_id {id}"
        );
    }
}

#[test]
fn duplicate_update_ids_are_rejected_for_json_and_cbor() {
    for json in [r#"{"update_id":42,"update_id":43}"#, r#"{"update_id":42,"\u0075pdate_id":43}"#] {
        assert!(serde_json::from_str::<Update>(json).is_err());
    }

    let mut cbor = vec![0xa2, 0x69];
    cbor.extend_from_slice(b"update_id");
    cbor.extend_from_slice(&[0x18, 42, 0x69]);
    cbor.extend_from_slice(b"update_id");
    cbor.extend_from_slice(&[0x18, 43]);

    assert!(serde_cbor::from_slice::<Update>(&cbor).is_err());
}

#[test]
fn cbor_unknown_content_rejects_recursively_duplicated_keys() {
    let mut wire = vec![0xa2, 0x69];
    wire.extend_from_slice(b"update_id");
    wire.extend_from_slice(&[0x18, 42, 0x6d]);
    wire.extend_from_slice(b"future_update");
    wire.extend_from_slice(&[0xa2, 0x61, b'x', 1, 0x61, b'x', 2]);

    assert!(serde_cbor::from_slice::<Update>(&wire).is_err());
}

#[test]
fn rich_input_message_content_keeps_cbor_deserialization() {
    let fixture = serde_json::json!({
        "rich_message": {
            "blocks": [
                {
                    "type": "photo",
                    "photo": { "media": "existing-file-id" }
                }
            ]
        }
    });
    let cbor = serde_cbor::to_vec(&fixture).expect("encode rich content");
    let content = serde_cbor::from_slice::<telorite::types::InputMessageContent>(&cbor)
        .expect("CBOR rich input content");

    let telorite::types::InputMessageContent::Rich(content) = content else {
        panic!("expected Rich content");
    };
    assert!(content.rich_message.blocks_ref().is_some());
}

#[test]
fn checklist_task_completed_by_chat_survives_cbor_round_trip() {
    let wire = r#"{"id":1,"text":"t","completed_by_chat":{"id":-100123,"title":"chan","type":"channel"},"completion_date":1700000000}"#;
    let task: telorite::types::ChecklistTask = serde_json::from_str(wire).expect("JSON task");
    let cbor = serde_cbor::to_vec(&task).expect("encode CBOR task");
    let decoded: telorite::types::ChecklistTask = serde_cbor::from_slice(&cbor).expect("CBOR task");
    assert_eq!(decoded, task);
    assert!(decoded.completed_by_chat.is_some());
    assert!(decoded.is_completed());
}

#[test]
fn legacy_geo_input_message_content_decodes_by_shape_in_cbor() {
    use telorite::types::InputMessageContent;

    let location = object([
        ("latitude", CborValue::Float(1.25)),
        ("longitude", CborValue::Float(2.5)),
        ("horizontal_accuracy", CborValue::Null),
    ]);
    let venue = object([
        ("latitude", CborValue::Float(1.25)),
        ("longitude", CborValue::Float(2.5)),
        ("title", CborValue::Text("Library".into())),
        ("address", CborValue::Text("Main Street".into())),
    ]);
    let incomplete_venue = object([
        ("latitude", CborValue::Float(1.25)),
        ("longitude", CborValue::Float(2.5)),
        ("address", CborValue::Text("Main Street".into())),
    ]);

    let decode = |value: &CborValue| {
        serde_cbor::from_slice::<InputMessageContent>(&serde_cbor::to_vec(value).unwrap())
    };
    assert!(matches!(
        decode(&location).unwrap(),
        InputMessageContent::Location(location)
            if (location.latitude, location.longitude) == (1.25, 2.5)
            && location.horizontal_accuracy.is_none()
    ));
    assert!(matches!(
        decode(&venue).unwrap(),
        InputMessageContent::Venue(venue)
            if (venue.latitude, venue.longitude) == (1.25, 2.5)
            && venue.title == "Library"
            && venue.address == "Main Street"
    ));
    assert!(decode(&incomplete_venue).is_err());
}

#[test]
fn message_entities_preserve_kind_and_range_in_cbor_archives() {
    use telorite::types::{MessageEntity, MessageEntityKind};

    for fixture in [
        r#"{"type":"bold","offset":1,"length":2}"#,
        r#"{"type":"pre","offset":0,"length":4,"language":"rust"}"#,
        r#"{"type":"future_kind","offset":1,"length":2,"extra":{"flags":[1,null]}}"#,
    ] {
        let entity = serde_json::from_str::<MessageEntity>(fixture).expect("JSON entity");
        let archive = serde_cbor::to_vec(&entity).expect("encode CBOR entity");
        let restored: MessageEntity = serde_cbor::from_slice(&archive).expect("CBOR entity");
        assert_eq!(restored, entity);
        if let MessageEntityKind::Unknown(kind) = restored.kind {
            assert_eq!(kind.tag(), "future_kind");
            assert_eq!(kind.extra()["extra"], serde_json::json!({"flags":[1,null]}));
        }
    }
}
