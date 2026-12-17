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
