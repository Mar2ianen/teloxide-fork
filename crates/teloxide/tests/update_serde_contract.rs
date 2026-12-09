#![cfg(feature = "cbor-serializer")]

use serde_cbor::Value as CborValue;
use teloxide::types::{InlineQueryResult, InputMessageContent, Update, UpdateKind};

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
fn legacy_input_message_content_keeps_cbor_deserialization() {
    let fixture =
        object([("latitude", CborValue::Float(1.25)), ("longitude", CborValue::Float(2.5))]);
    let cbor = serde_cbor::to_vec(&fixture).expect("encode CBOR");
    let content = serde_cbor::from_slice::<InputMessageContent>(&cbor).expect("CBOR input content");

    let InputMessageContent::Location(location) = content else {
        panic!("expected Location");
    };
    assert_eq!((location.latitude, location.longitude), (1.25, 2.5));
}

#[test]
fn cbor_optional_numeric_fields_accept_explicit_null() {
    let omitted =
        object([("latitude", CborValue::Float(1.25)), ("longitude", CborValue::Float(2.5))]);
    let nulls = object([
        ("latitude", CborValue::Float(1.25)),
        ("longitude", CborValue::Float(2.5)),
        ("horizontal_accuracy", CborValue::Null),
        ("heading", CborValue::Null),
        ("live_period", CborValue::Null),
        ("proximity_alert_radius", CborValue::Null),
    ]);
    for fixture in [omitted.clone(), nulls] {
        let cbor = serde_cbor::to_vec(&fixture).expect("encode CBOR location");
        let content =
            serde_cbor::from_slice::<InputMessageContent>(&cbor).expect("CBOR input content");
        assert_eq!(
            content,
            serde_cbor::from_slice::<InputMessageContent>(&serde_cbor::to_vec(&omitted).unwrap())
                .unwrap()
        );
    }

    let invoice = object([
        ("title", CborValue::Text("t".to_owned())),
        ("description", CborValue::Text("d".to_owned())),
        ("payload", CborValue::Text("p".to_owned())),
        ("currency", CborValue::Text("USD".to_owned())),
        (
            "prices",
            CborValue::Array(vec![object([
                ("label", CborValue::Text("l".to_owned())),
                ("amount", CborValue::Integer(1)),
            ])]),
        ),
        ("max_tip_amount", CborValue::Null),
        ("photo_size", CborValue::Null),
        ("photo_width", CborValue::Null),
        ("photo_height", CborValue::Null),
    ]);
    let cbor = serde_cbor::to_vec(&invoice).expect("encode CBOR invoice");
    let content =
        serde_cbor::from_slice::<InputMessageContent>(&cbor).expect("CBOR invoice content");
    let InputMessageContent::Invoice(invoice) = content else {
        panic!("expected Invoice");
    };
    assert_eq!(invoice.max_tip_amount, None);
    assert_eq!(invoice.photo_size, None);
    assert_eq!(invoice.photo_width, None);
    assert_eq!(invoice.photo_height, None);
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
    let content =
        serde_cbor::from_slice::<InputMessageContent>(&cbor).expect("CBOR rich input content");

    let InputMessageContent::Rich(content) = content else {
        panic!("expected Rich content");
    };
    assert!(content.rich_message.blocks_ref().is_some());
}

#[test]
fn cbor_object_shaped_json_number_cannot_be_a_location_coordinate() {
    let number_marker =
        object([("$serde_json::private::Number", CborValue::Text("12.5".to_owned()))]);
    let fixture = object([("latitude", number_marker), ("longitude", CborValue::Float(3.125))]);
    let cbor = serde_cbor::to_vec(&fixture).expect("encode marker-shaped CBOR coordinate");

    assert!(
        serde_cbor::from_slice::<InputMessageContent>(&cbor).is_err(),
        "a CBOR map is not a numeric latitude, even when serde_json arbitrary_precision is enabled"
    );
}

#[test]
fn cbor_object_shaped_json_number_stays_an_object_with_arbitrary_precision() {
    let number_marker =
        object([("$serde_json::private::Number", CborValue::Text("12.5".to_owned()))]);
    let location = object([("latitude", number_marker), ("longitude", CborValue::Float(3.125))]);
    let block = object([
        ("type", CborValue::Text("map".to_owned())),
        ("location", location),
        ("zoom", CborValue::Integer(10)),
        ("width", CborValue::Integer(200)),
        ("height", CborValue::Integer(120)),
    ]);
    let rich = object([("blocks", CborValue::Array(vec![block]))]);
    let fixture = object([("rich_message", rich)]);
    let cbor = serde_cbor::to_vec(&fixture).expect("encode marker-shaped CBOR object");

    assert!(
        serde_cbor::from_slice::<InputMessageContent>(&cbor).is_err(),
        "a CBOR map must not be reinterpreted as serde_json's private number representation"
    );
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
fn inline_query_result_keeps_cbor_roundtrip() {
    let fixture = serde_json::json!({
        "type": "video",
        "id": "id",
        "video_url": "http://video_url/",
        "mime_type": "video/mp4",
        "thumbnail_url": "http://thumb_url/",
        "title": "title",
        "input_message_content": {"latitude": 1.5, "longitude": 2.5}
    });
    let result: InlineQueryResult = serde_json::from_value(fixture).expect("JSON fixture");
    let cbor = serde_cbor::to_vec(&result).expect("encode CBOR");
    let decoded = serde_cbor::from_slice::<InlineQueryResult>(&cbor).expect("CBOR result");

    assert_eq!(decoded, result);
}

#[test]
fn inline_query_result_cbor_accepts_type_and_kind_after_payload() {
    let fixture = object([
        ("id", CborValue::Text("id".to_owned())),
        (
            "input_message_content",
            object([("latitude", CborValue::Float(1.5)), ("longitude", CborValue::Float(2.5))]),
        ),
        ("audio_url", CborValue::Text("http://audio_url/".to_owned())),
        ("title", CborValue::Text("title".to_owned())),
        ("type", CborValue::Text("audio".to_owned())),
    ]);
    let cbor = serde_cbor::to_vec(&fixture).expect("encode reordered CBOR");
    let decoded = serde_cbor::from_slice::<InlineQueryResult>(&cbor).expect("CBOR result");

    let InlineQueryResult::Audio(audio) = decoded else {
        panic!("expected the non-cached Audio variant");
    };
    assert_eq!(audio.id, "id");
    assert!(matches!(audio.input_message_content, Some(InputMessageContent::Location(_))));
}

#[test]
fn inline_query_result_cbor_rejects_marker_shaped_coordinate() {
    let number_marker =
        object([("$serde_json::private::Number", CborValue::Text("12.5".to_owned()))]);
    let fixture = object([
        ("type", CborValue::Text("location".to_owned())),
        ("id", CborValue::Text("id".to_owned())),
        ("latitude", number_marker),
        ("longitude", CborValue::Float(3.125)),
        ("title", CborValue::Text("title".to_owned())),
    ]);
    let cbor = serde_cbor::to_vec(&fixture).expect("encode marker-shaped CBOR coordinate");

    assert!(serde_cbor::from_slice::<InlineQueryResult>(&cbor).is_err());
}
