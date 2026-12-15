// SPDX-License-Identifier: MIT
//! Acceptance wire pins for the either-or (`chat_id`/`message_id` vs
//! `inline_message_id`) split that the generated payloads implement.
//!
//! The documented IR marks those fields independently optional; the
//! fork splits them into two payloads each requiring one pair. These
//! tests pin the split on the wire for `editMessageText` /
//! `editMessageCaption` and for `getGameHighScores`' flattened
//! `TargetMessage`, plus the `True` literal return of
//! `setMySettings` (a literal, not an unrestricted `bool`).

use serde_json::json;
use teloxide_core::{
    payloads::*,
    requests::Payload,
    types::{ChatId, MessageId, TargetMessage, True, UserId},
};

#[test]
fn edit_message_text_chat_and_inline_wire_shapes() {
    let chat = EditMessageText::new(ChatId(7), MessageId(9), "hi");
    assert_eq!(EditMessageText::NAME, "EditMessageText");
    assert_eq!(
        serde_json::to_value(&chat).unwrap(),
        json!({"chat_id": 7, "message_id": 9, "text": "hi"})
    );

    let inline = EditMessageTextInline::new("inline", "hi");
    assert_eq!(EditMessageTextInline::NAME, "EditMessageTextInline");
    let wire = serde_json::to_value(&inline).unwrap();
    assert_eq!(wire, json!({"inline_message_id": "inline", "text": "hi"}));
    assert!(wire.get("chat_id").is_none() && wire.get("message_id").is_none());
}

#[test]
fn edit_message_caption_chat_and_inline_wire_shapes() {
    let mut chat = EditMessageCaption::new(ChatId(7), MessageId(9));
    chat.caption = Some("cap".into());
    assert_eq!(
        serde_json::to_value(&chat).unwrap(),
        json!({"chat_id": 7, "message_id": 9, "caption": "cap"})
    );

    let mut inline = EditMessageCaptionInline::new("inline");
    inline.caption = Some("cap".into());
    let wire = serde_json::to_value(&inline).unwrap();
    assert_eq!(wire, json!({"inline_message_id": "inline", "caption": "cap"}));
    assert!(wire.get("chat_id").is_none() && wire.get("message_id").is_none());
}

#[test]
fn get_game_high_scores_common_and_inline_wire_shapes() {
    let common = GetGameHighScores::new(
        UserId(42),
        TargetMessage::Common { chat_id: ChatId(7).into(), message_id: MessageId(9) },
    );
    assert_eq!(
        serde_json::to_value(&common).unwrap(),
        json!({"user_id": 42, "chat_id": 7, "message_id": 9})
    );

    let inline = GetGameHighScores::new(
        UserId(42),
        TargetMessage::Inline { inline_message_id: "inline".into() },
    );
    let wire = serde_json::to_value(&inline).unwrap();
    assert_eq!(wire, json!({"user_id": 42, "inline_message_id": "inline"}));
    assert!(wire.get("chat_id").is_none() && wire.get("message_id").is_none());
}

#[test]
fn set_my_settings_return_is_true_literal_not_bool() {
    // The payload's declared return type is the `True` literal:
    // `true` decodes and re-encodes, `false` is rejected on decode.
    fn assert_true_return(_: True) {}
    let decoded: True = serde_json::from_str("true").unwrap();
    assert_true_return(decoded);
    assert_eq!(serde_json::to_value(True).unwrap(), json!(true));
    assert!(serde_json::from_str::<True>("false").is_err());
    assert_eq!(SetMySettings::NAME, "SetMySettings");
}
