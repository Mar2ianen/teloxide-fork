use serde_json::{json, Value};
use teloxide_core::types::{
    ExternalReplyInfo, ExternalReplyInfoApiKwargs, ExternalReplyInfoKind, Message, StoredUpdate,
    Update,
};

const ORIGIN: &str = r#""origin":{"type":"hidden_user","date":0,"sender_user_name":"Ada"}"#;
const GEO: &str = r#"{"longitude":-73.9856564,"latitude":40.7484331,"horizontal_accuracy":12.5}"#;

fn decode(fields: &str) -> serde_json::Result<ExternalReplyInfo> {
    serde_json::from_str(&format!("{{{ORIGIN}{fields}}}"))
}

#[test]
fn metadata_only_has_no_content_and_preserves_known_fields() {
    let reply = decode(
        r#","message_id":19,"chat":{"id":-100123,"type":"channel","title":"A"},
            "link_preview_options":{"is_disabled":true}"#,
    )
    .unwrap();

    assert!(reply.kind.is_none());
    let extensions: &ExternalReplyInfoApiKwargs = &reply.api_kwargs;
    assert!(extensions.as_map().is_empty());
    assert_eq!(reply.message_id.unwrap().0, 19);
    assert_eq!(reply.chat.as_ref().unwrap().id.0, -100123);
    assert!(reply.link_preview_options.as_ref().unwrap().is_disabled);
    let serialized = serde_json::to_value(&reply).unwrap();
    assert_eq!(serialized["message_id"], 19);
    assert_eq!(serde_json::from_value::<ExternalReplyInfo>(serialized).unwrap(), reply);
}

#[test]
fn nonstandard_keys_survive_with_or_without_known_content() {
    let future = r#","future_media":{"meta":[1,null,{"quality":1.25}]},"future_flag":false"#;
    let opaque = decode(future).unwrap();
    assert!(opaque.kind.is_none());
    let known = decode(&format!(r#","location":{GEO}{future}"#)).unwrap();
    let Some(ExternalReplyInfoKind::Location(location)) = &known.kind else {
        panic!("location must remain typed");
    };
    assert_eq!(location.longitude, -73.9856564);
    assert_eq!(location.latitude, 40.7484331);
    assert_eq!(location.horizontal_accuracy, Some(12.5));

    for reply in [opaque, known] {
        assert_eq!(reply.api_kwargs.as_map()["future_flag"], false);
        assert_eq!(reply.api_kwargs.as_map()["future_media"]["meta"][2]["quality"], 1.25);
        let wire = serde_json::to_value(&reply).unwrap();
        assert_eq!(&wire["future_media"], &reply.api_kwargs.as_map()["future_media"]);
        assert_eq!(serde_json::from_value::<ExternalReplyInfo>(wire).unwrap(), reply);
    }
}

#[test]
fn historical_aliases_keep_specific_content_in_both_orders() {
    let location = format!(r#""location":{GEO}"#);
    let venue = format!(r#""venue":{{"location":{GEO},"title":"A","address":"B"}}"#);
    let animation =
        r#""animation":{"file_id":"a","file_unique_id":"u","width":1,"height":1,"duration":2}"#;
    let document = r#""document":{"file_id":"a","file_unique_id":"u"}"#;

    for (specific, alias, key, alias_key) in [
        (venue.as_str(), location.as_str(), "venue", "location"),
        (animation, document, "animation", "document"),
    ] {
        for fields in [format!(",{specific},{alias}"), format!(",{alias},{specific}")] {
            let reply = decode(&fields).unwrap();
            let wire = serde_json::to_value(&reply).unwrap();
            assert!(wire.get(key).is_some());
            assert!(wire.get(alias_key).is_none());
            assert!(reply.api_kwargs.as_map().is_empty());
            assert_eq!(serde_json::from_value::<ExternalReplyInfo>(wire).unwrap(), reply);
        }
    }
}

#[test]
fn known_payload_failures_are_distinct_from_absence() {
    for fields in [
        r#","location":null"#,
        r#","location":{"longitude":1.25}"#,
        r#","photo":"not an array""#,
        r#","location":{"longitude":1,"latitude":2},"audio":null"#,
        r#","location":{},"future_media":{"a":1}"#,
        r#","venue":{"title":"A","address":"B","location":{"longitude":1,"latitude":2}},"location":{}"#,
        r#","venue":{"title":"A","address":"B","location":{"longitude":1,"latitude":2}},"location":{"longitude":1,"latitude":3}"#,
        r#","animation":{"file_id":"a","file_unique_id":"u","width":1,"height":1,"duration":2},"document":{"file_id":"b","file_unique_id":"u"}"#,
        r#","animation":{"file_id":"a","file_unique_id":"u","width":1,"height":1,"duration":2},"document":{"file_id":"a","file_unique_id":"u","future_document_property":1}"#,
        r#","location":{"longitude":1,"latitude":2},"photo":[]"#,
        r#","future_media":{"repeated":1,"repeated":2}"#,
        r#","location":{"longitude":1,"latitude":2},"\u006cocation":{"longitude":1,"latitude":2}"#,
    ] {
        assert!(decode(fields).is_err(), "{fields}");
    }
    assert!(serde_json::from_str::<ExternalReplyInfo>(r#"{"future_media":{}}"#).is_err());
    assert!(serde_json::from_str::<ExternalReplyInfo>("[]").is_err());
}

#[test]
fn marker_shaped_message_id_is_rejected_before_value_buffering() {
    let wire = r#"{"origin":{"type":"hidden_user","date":0,"sender_user_name":"Ada"},
            "message_id":{"$serde_json::private::Number":"42"}}"#;
    assert!(
        serde_json::from_str::<ExternalReplyInfo>(wire).is_err(),
        "raw object-shaped message_id must be rejected, including with arbitrary_precision"
    );

    let normalized: Value = serde_json::from_str(wire).unwrap();
    if normalized["message_id"].as_i64() == Some(42) {
        // With arbitrary_precision, serde_json normalizes the private marker
        // object before this crate sees it; a Value cannot recover the wire
        // shape. Text decoding above stays the authoritative reject path.
        assert_eq!(
            serde_json::from_value::<ExternalReplyInfo>(normalized).unwrap().message_id.unwrap().0,
            42
        );
    } else {
        assert!(normalized["message_id"].is_object());
        assert!(serde_json::from_value::<ExternalReplyInfo>(normalized).is_err());
    }
}

#[test]
fn unknown_singleton_marker_extension_keeps_value_semantics() {
    let fields = r#","future_object":{"$serde_json::private::Number":"123.5"}"#;
    let wire = format!("{{{ORIGIN}{fields}}}");
    let reply: ExternalReplyInfo = serde_json::from_str(&wire).unwrap();
    let expected: Value =
        serde_json::from_str(r#"{"future_object":{"$serde_json::private::Number":"123.5"}}"#)
            .expect("parse the extension on its own");

    // Unknown extensions are not typed fields. Their representation matches
    // serde_json's public `Value` semantics in both feature configurations;
    // the typed `message_id` path above is what guards wire discriminators.
    assert_eq!(reply.api_kwargs.as_map()["future_object"], expected["future_object"]);
    let roundtrip = serde_json::to_value(&reply).unwrap();
    assert_eq!(roundtrip["future_object"], expected["future_object"]);
}

#[test]
fn nested_message_and_storage_accept_metadata_opaque_and_geo_replies() {
    for (reply_fields, has_geo) in [
        (String::new(), false),
        (r#","future_field":{"version":1}"#.to_owned(), false),
        (format!(r#","location":{GEO},"future_field":{{"version":1}}"#), true),
    ] {
        let wire = format!(
            r#"{{"message_id":1,"date":0,"chat":{{"type":"private","id":9}},"text":"reply",
                "external_reply":{{{ORIGIN}{reply_fields}}}}}"#,
        );
        let message: Message = serde_json::from_str(&wire).unwrap();
        assert_eq!(message.text(), Some("reply"));
        let reply = message.external_reply().unwrap();
        assert_eq!(matches!(reply.kind, Some(ExternalReplyInfoKind::Location(_))), has_geo);
        assert_eq!(
            reply.api_kwargs.as_map().get("future_field"),
            reply_fields.contains("future_field").then_some(&json!({"version":1}))
        );
        let update: Update =
            serde_json::from_str(&format!(r#"{{"update_id":42,"message":{wire}}}"#)).unwrap();
        let stored = StoredUpdate::try_from_update(update.clone()).unwrap();
        let persisted = serde_json::to_string(&stored).unwrap();
        let restored: StoredUpdate = serde_json::from_str(&persisted).unwrap();
        assert_eq!(restored.into_update(), update);
        let serialized: Value = serde_json::to_value(&message).unwrap();
        assert_eq!(serde_json::from_value::<Message>(serialized).unwrap(), message);
    }
}

#[test]
fn same_venue_coordinates_with_different_number_spelling() {
    let a = decode(
        r#","venue":{"title":"A","address":"B","location":{"longitude":1,"latitude":2}},"location":{"longitude":1.0,"latitude":2.0}"#,
    );
    assert!(
        matches!(a.as_ref().map(|reply| &reply.kind), Ok(Some(ExternalReplyInfoKind::Venue(_)))),
        "{a:?}"
    );
}

#[test]
fn different_venue_companion_metadata_is_still_rejected() {
    let a = decode(
        r#","venue":{"title":"A","address":"B","location":{"longitude":1,"latitude":2,"extension":17}},"location":{"longitude":1.0,"latitude":2.0,"extension":18}"#,
    );
    assert!(a.is_err());
}
