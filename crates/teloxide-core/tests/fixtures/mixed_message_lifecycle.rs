use super::fixture_types::{Update, UpdateKind};

fn matches_fixture(update: &Update) -> bool {
    let UpdateKind::Message(message) = &update.kind else { return false };
    let Some(parent) = message.reply_to_message() else { return false };
    let Some(pinned) = parent.pinned_message().and_then(|pin| pin.regular_message()) else {
        return false;
    };
    update.id.0 == 3
        && message.id.0 == 93
        && parent.id.0 == 92
        && pinned.id.0 == 91
        && pinned.text() == Some("pinned leaf")
        && parent.reply_to_message().is_none()
        && pinned.reply_to_message().is_none()
}

pub fn mixed_message_lifecycle(update: &Update) -> bool {
    if !matches_fixture(update) {
        return false;
    }
    let cloned = update.clone();
    if !matches_fixture(&cloned) {
        return false;
    }
    let Ok(value) = serde_json::to_value(&cloned) else { return false };
    drop(cloned);
    let Ok(round_trip) = serde_json::from_value::<Update>(value) else { return false };
    let preserved = matches_fixture(&round_trip);
    drop(round_trip);
    preserved
}

fn callback_matches_fixture(update: &Update) -> bool {
    let UpdateKind::CallbackQuery(callback) = &update.kind else { return false };
    let Some(message) = callback.regular_message() else { return false };
    let Some(parent) = message.reply_to_message() else { return false };
    let Some(pin) = parent.pinned_message() else { return false };
    update.id.0 == 2
        && callback.id.0 == "fixture-callback"
        && callback.data.as_deref() == Some("fixture")
        && callback.inline_message_id.is_none()
        && message.id.0 == 93
        && parent.id.0 == 92
        && pin.id().0 == 91
        && pin.chat().id.0 == 42
        && pin.regular_message().is_none()
        && parent.reply_to_message().is_none()
}

pub fn callback_message_lifecycle(update: &Update) -> bool {
    if !callback_matches_fixture(update) {
        return false;
    }
    let cloned = update.clone();
    if !callback_matches_fixture(&cloned) {
        return false;
    }
    let Ok(wire) = serde_json::to_string(&cloned) else { return false };
    drop(cloned);
    let Ok(decoded) = serde_json::from_str::<Update>(&wire) else { return false };
    let preserved = callback_matches_fixture(&decoded);
    drop(decoded);
    preserved
}

/// Covers each update envelope whose payload is a Message. Use a single reply
/// and verify the actual variant, not just the presence of a nested JSON field.
pub fn message_update_entry_points() -> Result<(), &'static str> {
    use serde_json::{json, Value};

    fn matches_fixture(update: &Update, route: &str, chat_id: i64) -> bool {
        let message = match (&update.kind, route) {
            (UpdateKind::Message(m), "message")
            | (UpdateKind::EditedMessage(m), "edited_message")
            | (UpdateKind::ChannelPost(m), "channel_post")
            | (UpdateKind::EditedChannelPost(m), "edited_channel_post")
            | (UpdateKind::GuestMessage(m), "guest_message")
            | (UpdateKind::BusinessMessage(m), "business_message")
            | (UpdateKind::EditedBusinessMessage(m), "edited_business_message") => m,
            _ => return false,
        };
        let Some(reply) = message.reply_to_message() else { return false };
        update.id.0 == 23
            && message.id.0 == 93
            && message.chat.id.0 == chat_id
            && message.text() == Some("outer 🧪")
            && reply.id.0 == 92
            && reply.chat.id.0 == chat_id
            && reply.text() == Some("quoted 🌱")
            && reply.reply_to_message().is_none()
    }

    for (route, channel, edited) in [
        ("message", false, false),
        ("edited_message", false, true),
        ("channel_post", true, false),
        ("edited_channel_post", true, true),
        ("guest_message", false, false),
        ("business_message", false, false),
        ("edited_business_message", false, true),
    ] {
        let (chat, chat_id) = if channel {
            (
                json!({"id": -1_000_000_000_042i64, "type":"channel", "title":"Lab"}),
                -1_000_000_000_042,
            )
        } else {
            (json!({"id":42, "type":"private", "first_name":"F"}), 42)
        };
        let mut message = json!({
            "message_id":93, "date":1_700_000_000, "chat":chat,
            "text":"outer 🧪",
            "reply_to_message":{
                "message_id":92, "date":1_699_999_999, "chat":chat,
                "text":"quoted 🌱"
            }
        });
        if edited {
            message["edit_date"] = json!(1_700_000_001);
        }
        if route == "guest_message" {
            message["guest_query_id"] = json!("fixture-guest");
        }
        if matches!(route, "business_message" | "edited_business_message") {
            message["business_connection_id"] = json!("fixture-business");
        }
        let mut value = json!({"update_id":23});
        value[route] = message;
        let wire = serde_json::to_string(&value).map_err(|_| route)?;

        for original in [
            serde_json::from_str::<Update>(&wire).map_err(|_| route)?,
            serde_json::from_value::<Update>(value).map_err(|_| route)?,
        ] {
            if !matches_fixture(&original, route, chat_id) {
                return Err(route);
            }
            let cloned = original.clone();
            drop(original);

            let wire = serde_json::to_string(&cloned).map_err(|_| route)?;
            let value: Value = serde_json::to_value(&cloned).map_err(|_| route)?;
            for decoded in [
                serde_json::from_str::<Update>(&wire).map_err(|_| route)?,
                serde_json::from_value::<Update>(value).map_err(|_| route)?,
            ] {
                if decoded != cloned || !matches_fixture(&decoded, route, chat_id) {
                    return Err(route);
                }
                drop(decoded);
            }
            drop(cloned);
        }
    }

    Ok(())
}

/// Same nine ordinary message nodes exercised in native and Workerd.
pub fn nine_message_candidate_lifecycle() -> Result<(), &'static str> {
    use super::fixture_types::{Message, MessageKind};
    use serde_json::json;
    let chat = json!({"id":42,"type":"private","first_name":"F"});
    let mut leaf = json!({"message_id":1,"date":1_700_000_000,"chat":chat,"text":"leaf"});
    for id in 2..=9 {
        leaf = json!({"message_id":id,"date":1_700_000_000,"chat":chat,"text":"reply","reply_to_message":leaf});
    }
    let message: Message = serde_json::from_value(leaf).map_err(|_| "decode nine")?;
    let clone = message.clone();
    drop(message);
    let wire = serde_json::to_string(&clone).map_err(|_| "encode nine")?;
    let decoded: Message = serde_json::from_str(&wire).map_err(|_| "round-trip nine")?;
    if decoded != clone {
        return Err("nine changed");
    }

    let mut parts = clone.clone().into_parts();
    let MessageKind::Common(common) = &mut parts.kind else {
        return Err("reply variant");
    };
    common.reply_to_message = Some(Box::new(decoded));
    let mut current = clone.clone();
    let Err(rejected) = current.try_replace_kind(parts.kind) else {
        return Err("replacement accepted extra node");
    };
    if current != clone {
        return Err("failed replacement changed message");
    }
    parts.kind = rejected.into_value();
    if Message::try_from_parts(parts).is_ok() {
        return Err("construction accepted extra node");
    }
    Ok(())
}
