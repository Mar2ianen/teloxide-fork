use proptest::prelude::*;
use serde_json::json;
use teloxide_core::types::{ChatId, Message, MessageId};

const CHAT: ChatId = ChatId(-1_001_234_567_890);
const USERNAME: &str = "example_channel";

fn message(id: i32, ephemeral: bool) -> Message {
    let mut wire = json!({
        "message_id": id,
        "date": 1700000000,
        "chat": {"id": CHAT.0, "title": "test supergroup", "type": "supergroup", "username": USERNAME},
        "text": "test"
    });
    if ephemeral {
        wire["ephemeral_message_id"] = json!(99);
        wire["receiver_user"] = json!({"id": 7, "is_bot": false, "first_name": "receiver"});
    }
    serde_json::from_value(wire).unwrap()
}

#[test]
fn unavailable_or_ephemeral_messages_have_no_ordinary_link() {
    // Zero is also used for a scheduled, not-yet-usable ordinary message.
    for (id, ephemeral) in [(0, false), (0, true), (50, true)] {
        let msg = message(id, ephemeral);
        assert!(msg.url().is_none(), "id={id}, ephemeral={ephemeral}");
        assert!(msg.comment_url(MessageId(17)).is_none());
        assert!(msg.url_in_thread(MessageId(1)).is_none());
    }
}

#[test]
fn ordinary_link_formats_are_preserved() {
    let msg = message(42, false);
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
