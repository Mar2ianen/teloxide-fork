use teloxide_core::types::{Message, Update};

fn reply_chain(wraps: usize) -> String {
    let chat = r#"{"id":42,"type":"private","first_name":"F"}"#;
    let mut json = format!(r#"{{"message_id":1,"date":1700000000,"chat":{chat},"text":"leaf"}}"#);
    for outer in 0..wraps {
        json = format!(
            r#"{{"message_id":{},"date":1700000000,"chat":{chat},"text":"reply","reply_to_message":{json}}}"#,
            outer + 2
        );
    }
    json
}

#[test]
fn rejected_nested_messages_do_not_poison_the_next_decode_on_the_same_thread() {
    // Stay within a test process with a constrained thread. An over-depth
    // input may be declined by the JSON parser: do not promise a separate
    // Message limit just from this JSON regression.
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let deep = reply_chain(150);
            let shallow = reply_chain(2);
            let error = serde_json::from_str::<Message>(&deep).unwrap_err();
            assert!(error.is_syntax() || error.is_data(), "{error}");
            let message: Message = serde_json::from_str(&shallow).unwrap();
            assert_eq!(message.id.0, 3);
            let leaf = message.reply_to_message().unwrap().reply_to_message().unwrap();
            assert_eq!(leaf.text(), Some("leaf"));

            // The webhook envelope must not make a truncated Message look
            // successful. The same worker must then accept healthy input.
            let bad_update = format!(r#"{{"update_id":42,"message":{deep}}}"#);
            assert!(serde_json::from_str::<Update>(&bad_update).is_err());
            let good_update = format!(r#"{{"update_id":43,"message":{shallow}}}"#);
            let update: Update = serde_json::from_str(&good_update).unwrap();
            assert_eq!(update.id.0, 43);
            assert!(matches!(update.kind, teloxide_core::types::UpdateKind::Message(_)));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn ordinary_reply_chains_survive_clone_json_round_trip_and_drop() {
    for wraps in [2, 8] {
        assert_reply_chain_lifecycle(wraps);
    }
}

fn assert_reply_chain_lifecycle(wraps: usize) {
    fn assert_chain(message: &Message, wraps: usize) {
        let mut current = Some(message);
        for id in (1..=wraps + 1).rev() {
            let text = if id == 1 { "leaf" } else { "reply" };
            let item = current.expect("reply chain lost a message");
            assert_eq!(usize::try_from(item.id.0).unwrap(), id);
            assert_eq!(item.chat.id.0, 42);
            assert_eq!(item.text(), Some(text));
            current = item.reply_to_message();
        }
        assert!(current.is_none(), "reply chain gained a message");
    }

    fn assert_update_chain(update: &Update, wraps: usize) {
        assert_eq!(update.id.0, 43);
        let teloxide_core::types::UpdateKind::Message(message) = &update.kind else {
            panic!("expected an ordinary message update");
        };
        assert_chain(message, wraps);
    }

    // Fixed ordinary fixture, not a stack threshold or a portable depth cap.
    let wire = reply_chain(wraps);
    let original: Message = serde_json::from_str(&wire).unwrap();
    let cloned = original.clone();
    drop(original);
    assert_chain(&cloned, wraps);
    let encoded = serde_json::to_string(&cloned).unwrap();
    let decoded: Message = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, cloned);
    drop(cloned);
    assert_chain(&decoded, wraps);
    drop(decoded);

    let wire = format!(r#"{{"update_id":43,"message":{wire}}}"#);
    let original: Update = serde_json::from_str(&wire).unwrap();
    let cloned = original.clone();
    drop(original);
    assert_update_chain(&cloned, wraps);
    let encoded = serde_json::to_string(&cloned).unwrap();
    let decoded: Update = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, cloned);
    drop(cloned);
    assert_update_chain(&decoded, wraps);
    drop(decoded);
}

#[test]
fn pinned_message_update_retains_regular_and_inaccessible_leaves_after_clone_and_round_trip() {
    for (date, regular) in [(0, false), (1_700_000_000, true)] {
        let leaf_text = if regular { r#","text":"pinned text""# } else { "" };
        let wire = format!(
            r#"{{"update_id":43,"message":{{"message_id":2,"date":1700000000,
                "chat":{{"id":42,"type":"private","first_name":"F"}},
                "pinned_message":{{"message_id":1,"date":{date},
                    "chat":{{"id":42,"type":"private","first_name":"F"}}{leaf_text}}}
            }}}}"#
        );
        let original: Update = serde_json::from_str(&wire).unwrap();
        let cloned = original.clone();
        drop(original);
        let encoded = serde_json::to_string(&cloned).unwrap();
        let decoded: Update = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, cloned);
        drop(cloned);
        assert_eq!(decoded.id.0, 43);
        let teloxide_core::types::UpdateKind::Message(outer) = &decoded.kind else {
            panic!("expected message update");
        };
        assert_eq!(outer.id.0, 2);
        let pinned = outer.pinned_message().expect("pinned message was lost");
        assert_eq!(pinned.id().0, 1);
        assert_eq!(pinned.chat().id.0, 42);
        assert_eq!(pinned.regular_message().is_some(), regular);
        assert_eq!(
            pinned.regular_message().and_then(Message::text),
            regular.then_some("pinned text")
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&encoded).unwrap()["message"]
                ["pinned_message"]["date"],
            date
        );
    }
}

use teloxide_core::types as fixture_types;

#[path = "fixtures/mixed_message_lifecycle.rs"]
mod mixed_message_fixture;

#[test]
fn mixed_reply_and_pin_lifecycle_matches_workerd_fixture() {
    const STACK: usize = 2 * 1024 * 1024;
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            let json = include_str!("fixtures/message-reply-pinned.json");
            let update: Update = serde_json::from_str(json).unwrap();
            assert!(mixed_message_fixture::mixed_message_lifecycle(&update));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn ordinary_callback_reply_and_inaccessible_pin_survive_full_lifecycle() {
    let wire = include_str!("fixtures/callback-reply-inaccessible-pin.json");
    let update: Update = serde_json::from_str(wire).unwrap();
    assert!(mixed_message_fixture::callback_message_lifecycle(&update));
    drop(update);
}

#[test]
fn message_update_envelope_matrix_preserves_a_reply_across_lifecycle() {
    mixed_message_fixture::message_update_entry_points()
        .unwrap_or_else(|route| panic!("Message reply lifecycle changed at {route}"));
}

#[test]
fn nine_message_candidate_native_matches_workerd() {
    mixed_message_fixture::nine_message_candidate_lifecycle().unwrap();
}
