use serde_json::{json, Value};
use teloxide_core::types::{Message, StoredUpdate, Update, UpdateKind};

fn forwarded_message(origin: &Value) -> Value {
    json!({
        "message_id": 7,
        "date": 1_700_000_001,
        "chat": {"type": "private", "id": 42, "first_name": "Ann"},
        "text": "Forwarded text",
        "forward_origin": origin,
    })
}

fn assert_typed(message: &Message, timestamp: i64) {
    assert_eq!(message.text(), Some("Forwarded text"));
    assert_eq!(message.forward_origin().unwrap().date().timestamp(), timestamp);
}

#[test]
fn forwarding_dates_preserve_typed_or_opaque_updates_through_storage() {
    let origins = [
        json!({"type": "user", "sender_user": {"id": 7, "is_bot": false, "first_name": "Ann"}}),
        json!({"type": "hidden_user", "sender_user_name": "Ann"}),
        json!({"type": "chat", "sender_chat": {"type": "supergroup", "id": -42, "title": "Source"}}),
        json!({"type": "channel", "chat": {"type": "channel", "id": -43, "title": "Source"},
               "message_id": 5}),
    ];
    for origin in origins {
        for (date, expected) in [
            (Some(json!(0)), Some(0)),
            (Some(json!(1_700_000_000)), Some(1_700_000_000)),
            (None, None),
            (Some(json!("soon")), None),
        ] {
            let mut origin = origin.clone();
            if let Some(date) = date {
                origin["date"] = date;
            }
            let message_wire = forwarded_message(&origin);
            let direct = serde_json::from_str::<Message>(&message_wire.to_string());
            if let Some(timestamp) = expected {
                assert_typed(&direct.unwrap(), timestamp);
            } else {
                assert!(direct.is_err(), "unexpected typed Message: {origin}");
            }

            let opaque = json!({"message": message_wire});
            let update_wire = json!({"update_id": 17, "message": opaque["message"]});
            let update: Update = serde_json::from_str(&update_wire.to_string()).unwrap();
            assert_eq!(update.id.0, 17);
            match (&update.kind, expected) {
                (UpdateKind::Message(message), Some(timestamp)) => assert_typed(message, timestamp),
                (UpdateKind::Error(raw), None) => assert_eq!(raw, &opaque),
                (actual, _) => panic!("unexpected update kind for {origin}: {actual:?}"),
            }

            let stored = StoredUpdate::try_from_update(update.clone()).unwrap();
            let encoded = serde_json::to_string(&stored).unwrap();
            let restored: StoredUpdate = serde_json::from_str(&encoded).unwrap();
            let replayed = restored.into_update();
            assert_eq!(replayed, update, "archive replay changed the update for {origin}");
            if let UpdateKind::Error(raw) = replayed.kind {
                assert_eq!(raw, opaque, "archive replay changed opaque fields for {origin}");
            }
        }
    }
}
