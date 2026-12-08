use proptest::prelude::*;
use serde_json::json;
use teloxide_core::types::{ChatId, Message, MessageId};

const CHAT: ChatId = ChatId(-1_001_234_567_890);
const USERNAME: &str = "example_channel";

enum EphemeralMarker {
    MessageId,
    Receiver,
}

fn message(id: i32, marker: Option<EphemeralMarker>) -> Message {
    let mut wire = json!({
        "message_id": id,
        "date": 1700000000,
        "chat": {"id": CHAT.0, "title": "test supergroup", "type": "supergroup", "username": USERNAME},
        "text": "test"
    });
    match marker {
        Some(EphemeralMarker::MessageId) => wire["ephemeral_message_id"] = json!(99),
        Some(EphemeralMarker::Receiver) => {
            wire["receiver_user"] = json!({"id": 7, "is_bot": false, "first_name": "receiver"});
        }
        None => {}
    }
    serde_json::from_value(wire).unwrap()
}

fn assert_no_ordinary_link(msg: Message) {
    assert!(msg.url().is_none());
    assert!(msg.comment_url(MessageId(17)).is_none());
    assert!(msg.url_in_thread(MessageId(1)).is_none());
}

// Synthetic fixtures: exercise each defensive guard without relying on the
// other.
#[test]
fn ephemeral_id_alone_prevents_ordinary_links() {
    assert_no_ordinary_link(message(50, Some(EphemeralMarker::MessageId)));
}

#[test]
fn receiver_alone_prevents_ordinary_links() {
    assert_no_ordinary_link(message(50, Some(EphemeralMarker::Receiver)));
}

#[test]
fn ordinary_link_id_boundaries() {
    // Zero is also used for a scheduled, not-yet-usable ordinary message.
    for id in [-1, 0] {
        assert_no_ordinary_link(message(id, None));
    }

    let msg = message(1, None);
    assert!(msg.url().is_some());
    for id in [-1, 0, 1] {
        assert_eq!(msg.comment_url(MessageId(id)).is_some(), id == 1);
        assert_eq!(msg.url_in_thread(MessageId(id)).is_some(), id == 1);
    }
}

#[test]
fn ordinary_link_formats_are_preserved() {
    let msg = message(42, None);
    assert_eq!(msg.url().unwrap().as_str(), "https://t.me/example_channel/42");
    assert_eq!(
        msg.comment_url(MessageId(17)).unwrap().as_str(),
        "https://t.me/example_channel/42?comment=17"
    );
    assert_eq!(
        msg.url_in_thread(MessageId(1)).unwrap().as_str(),
        "https://t.me/example_channel/42?thread=1"
    );
    assert_eq!(
        Message::url_of(CHAT, None, MessageId(42)).unwrap().as_str(),
        "https://t.me/c/1234567890/42"
    );
    assert!(Message::url_of(ChatId(9), None, MessageId(42)).is_none());
}

proptest! {
    #[test]
    fn each_explicit_link_target_requires_a_positive_id(main in any::<i32>(), related in any::<i32>()) {
        for username in [None, Some(USERNAME)] {
            let both = main > 0 && related > 0;
            prop_assert_eq!(Message::url_of(CHAT, username, MessageId(main)).is_some(), main > 0);
            prop_assert_eq!(Message::comment_url_of(CHAT, username, MessageId(main), MessageId(related)).is_some(), both);
            prop_assert_eq!(Message::url_in_thread_of(CHAT, username, MessageId(related), MessageId(main)).is_some(), both);
        }
    }
}
