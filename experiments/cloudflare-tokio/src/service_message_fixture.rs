//! Ordinary service Message lifecycle checks for the Workerd fixture.

use serde_json::{json, Value};
use teloxide::types::{Message, Update, UpdateKind};

pub(crate) fn service_message_lifecycle() -> Result<(), &'static str> {
    for (field, payload) in [
        ("new_chat_title", json!("Lab renamed")),
        ("forum_topic_closed", json!({})),
        ("video_chat_ended", json!({"duration":42})),
    ] {
        let mut message = json!({
            "message_id": 45, "date": 1_700_000_000,
            "chat": {"id": -1_000_000_000_042i64, "type":"supergroup", "title":"Lab"}
        });
        message[field] = payload.clone();
        let as_message = |value: &Value| -> Result<Message, &'static str> {
            let bytes = serde_json::to_vec(value).map_err(|_| field)?;
            serde_json::from_slice(&bytes).map_err(|_| field)
        };
        let original = as_message(&message)?;
        let update: Update =
            serde_json::from_value(json!({"update_id":42,"message":message})).map_err(|_| field)?;
        let UpdateKind::Message(wrapped) = &update.kind else { return Err(field) };
        if wrapped != &original {
            return Err(field);
        }
        let cloned = original.clone();
        drop(original);
        drop(update);
        let wire = serde_json::to_value(&cloned).map_err(|_| field)?;
        if wire.get(field) != Some(&payload) || wire.get("text").is_some() {
            return Err(field);
        }
        let decoded = as_message(&wire)?;
        if decoded != cloned {
            return Err(field);
        }
        drop(decoded);
        drop(cloned);
    }
    Ok(())
}
