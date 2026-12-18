use serde_json::{json, Value};
use teloxide_core::types::Message;

fn leaf(id: u32) -> Value {
    json!({
        "message_id": id,
        "chat": {"id": 42, "type":"private", "first_name":"F"},
        "date": 1_700_000_000,
        "text": "ordinary"
    })
}

fn decode_with_fields(fields: Value) -> Message {
    let mut wire = leaf(2);
    wire.as_object_mut().unwrap().remove("text");
    wire.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    serde_json::from_value(wire).unwrap()
}

#[test]
fn ordinary_construction_and_replacement_keep_typed_contents() {
    for fields in [
        json!({"text":"reply","reply_to_message":leaf(1)}),
        json!({"future_extension":{},"reply_to_message":leaf(1)}),
        json!({"pinned_message":leaf(1)}),
        json!({"giveaway_completed":{"winner_count":1,"giveaway_message":leaf(1)}}),
        json!({"poll_option_added":{"option_persistent_id":"p","option_text":"green","poll_message":leaf(1)}}),
    ] {
        let ordinary = decode_with_fields(fields);
        let parts = ordinary.clone().into_parts();
        assert_eq!(Message::try_from_parts(parts).unwrap(), ordinary);

        let plain: Message = serde_json::from_value(leaf(3)).unwrap();
        let mut candidate = plain.clone();
        let new_kind = ordinary.into_kind();
        let previous = candidate.try_replace_kind(new_kind.clone()).unwrap();
        assert_eq!(&previous, plain.kind());
        assert_eq!(candidate.kind(), &new_kind);
        assert_eq!(candidate.id, plain.id);
    }
}

#[test]
fn inaccessible_pin_and_opaque_value_are_not_typed_children() {
    let inaccessible =
        json!({"date":0,"message_id":1,"chat":{"id":42,"type":"private","first_name":"F"}});
    for fields in [
        json!({"pinned_message": inaccessible}),
        json!({"future_extension":{"reply_to_message":leaf(1)}}),
    ] {
        let message = decode_with_fields(fields);
        let rebuilt = Message::try_from_parts(message.clone().into_parts()).unwrap();
        assert_eq!(rebuilt, message);
    }
}

#[test]
fn unrelated_public_fields_remain_independently_movable() {
    let message: Message = serde_json::from_value(leaf(1)).unwrap();
    let chat = message.chat;
    assert_eq!(chat.id.0, 42);
    assert_eq!(message.id.0, 1);
}
