use serde_json::{json, Value};
use teloxide_core::types::{ChatFullInfo, ReactionType};

fn fixture(kind: &str) -> Value {
    let (id, name) = match kind {
        "private" => (42, "first_name"),
        "group" => (-42, "title"),
        "supergroup" | "channel" => (-1_000_000_001_234_i64, "title"),
        _ => unreachable!(),
    };
    json!({
        "id": id,
        "type": kind,
        name: "Example",
        "accent_color_id": 0,
        "max_reaction_count": 1,
        "accepted_gift_types": {
            "unlimited_gifts": false,
            "limited_gifts": false,
            "unique_gifts": false,
            "premium_subscription": false,
            "gifts_from_channels": false
        }
    })
}

#[test]
fn public_chat_reactions_distinguish_omitted_empty_and_populated_lists() {
    // Omitted means unrestricted; an explicit empty list remains an empty
    // allowlist. Check all public untagged/flattened variants independently.
    for kind in ["group", "supergroup", "channel"] {
        for available in [None, Some(json!([])), Some(json!([{"type": "emoji", "emoji": "👍"}]))]
        {
            let mut payload = fixture(kind);
            if let Some(value) = available.as_ref() {
                payload["available_reactions"] = value.clone();
            }
            if kind == "supergroup" {
                payload["is_direct_messages"] = json!(true);
                payload["parent_chat"] =
                    json!({"id": -1_000_000_005_678_i64, "type": "channel", "title": "Parent"});
            }
            let chat: ChatFullInfo = serde_json::from_value(payload).unwrap();
            assert_eq!(chat.is_group(), kind == "group");
            assert_eq!(chat.is_supergroup(), kind == "supergroup");
            assert_eq!(chat.is_channel(), kind == "channel");
            assert_eq!(chat.title(), Some("Example"));
            match available.as_ref() {
                None => assert_eq!(chat.available_reactions(), None),
                Some(list) if list.as_array().unwrap().is_empty() => {
                    assert_eq!(chat.available_reactions(), Some(&[][..]));
                }
                Some(_) => assert!(matches!(
                    chat.available_reactions(),
                    Some([ReactionType::Emoji { emoji }]) if emoji == "👍"
                )),
            }
            let encoded = serde_json::to_value(&chat).unwrap();
            assert_eq!(encoded.get("available_reactions"), available.as_ref());
            assert_eq!(encoded["type"], kind);
            assert_eq!(encoded["accent_color_id"], 0);
            assert_eq!(encoded.get("is_forum"), None);
            if kind == "supergroup" {
                assert_eq!(encoded["is_direct_messages"], true);
                assert_eq!(encoded["parent_chat"]["id"], -1_000_000_005_678_i64);
            }
            assert_eq!(serde_json::from_value::<ChatFullInfo>(encoded).unwrap(), chat);
        }
    }
}

#[test]
fn full_chat_requires_type_reaction_limit_and_gift_flags_independently() {
    for kind in ["private", "group", "supergroup", "channel"] {
        let valid = fixture(kind);
        assert!(serde_json::from_value::<ChatFullInfo>(valid.clone()).is_ok(), "{kind}");
        for required in ["type", "max_reaction_count", "accepted_gift_types"] {
            let mut missing = valid.clone();
            missing.as_object_mut().unwrap().remove(required);
            assert!(
                serde_json::from_value::<ChatFullInfo>(missing).is_err(),
                "{kind}: decoded without {required}"
            );
        }
        let mut wrong_type = valid;
        wrong_type["type"] = json!("not_a_chat_kind");
        assert!(
            serde_json::from_value::<ChatFullInfo>(wrong_type).is_err(),
            "{kind}: fell back on unsupported type"
        );
    }
}

#[test]
fn private_chat_retains_documented_protection_flag() {
    // TDLib represents this flag for user dialogs and the pinned TBA uses
    // the same full-chat serializer for private and public peers.
    for protected in [None, Some(false), Some(true)] {
        let mut payload = fixture("private");
        if let Some(value) = protected {
            payload["has_protected_content"] = json!(value);
        }
        let chat: ChatFullInfo = serde_json::from_value(payload).unwrap();
        assert_eq!(chat.has_protected_content(), protected.unwrap_or(false));
        let encoded = serde_json::to_value(&chat).unwrap();
        assert_eq!(
            encoded.get("has_protected_content"),
            (protected == Some(true)).then_some(&Value::Bool(true))
        );
        assert_eq!(serde_json::from_value::<ChatFullInfo>(encoded).unwrap(), chat);
    }
}
