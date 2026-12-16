use teloxide_core::types::{MessageEntityKind, Update, UpdateKind};

/// Incoming updates remain usable even when Telegram adds an entity kind.
/// A non-BMP character makes it impossible to accidentally treat the wire
/// offsets as either bytes or Unicode scalars.
#[test]
fn unknown_entity_does_not_discard_update_text_or_neighboring_utf16_ranges() {
    let update: Update = serde_json::from_str(
        r#"{
        "update_id": 41,
        "message": {
            "message_id": 7,
            "date": 1700000000,
            "chat": {"id": 8, "type": "private", "first_name": "Fixture"},
            "text": "a😀β",
            "entities": [
                {"type": "future_kind", "offset": 1, "length": 2, "extra": {"flags": [1, null]}},
                {"type": "bold", "offset": 3, "length": 1}
            ]
        }
    }"#,
    )
    .unwrap();
    let UpdateKind::Message(message) = update.kind else {
        panic!("unknown entity must not turn a message update into a fallback");
    };
    assert_eq!(message.text(), Some("a😀β"));
    let entities = message.parse_entities().unwrap();
    assert_eq!(entities.len(), 2);
    assert_eq!(entities[0].kind(), &MessageEntityKind::Unknown);
    assert_eq!(entities[0].text(), "😀");
    assert_eq!(entities[1].kind(), &MessageEntityKind::Bold);
    assert_eq!(entities[1].text(), "β");
}
