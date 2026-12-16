use serde::{Deserialize, Serialize};

use crate::types::User;

/// Unique identifier of the topic.
///
/// The Bot API specifies more than 32 significant bits (at most 52) for
/// topic identifiers, so this is stored in a signed 64-bit integer like
/// other wide identifiers; values are not validated against the 52-bit
/// bound on decode.
///
/// Widen a previously typed `i32` explicitly:
///
/// ```
/// use teloxide_core::types::TopicId;
/// let old_id: i32 = 42;
/// assert_eq!(TopicId(i64::from(old_id)).0, 42);
/// ```
///
/// The old tuple-constructor call with a typed `i32` no longer compiles:
///
/// ```compile_fail,E0308
/// use teloxide_core::types::TopicId;
/// let old_id: i32 = 42;
/// let _ = TopicId(old_id);
/// ```
#[derive(Clone, Copy)]
#[derive(Debug, derive_more::Display)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct TopicId(pub i64);

/// Describes a topic of a direct messages chat.
///
/// [The official docs](https://core.telegram.org/bots/api#directmessagestopic).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct DirectMessagesTopic {
    /// Unique identifier of the topic
    pub topic_id: TopicId,

    /// Information about the user that created the topic. Currently, it is
    /// always present
    pub user: Option<User>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ChatId, Message};

    #[test]
    fn topic_id_covers_52_bit_domain() {
        // Representability boundary corpus: i64::MIN, the old i32 range
        // and beyond, 2^32, 2^52-1 (top of the documented range) and
        // 2^52 (just above it; decode does not validate the bound, see
        // `topic_id_decode_does_not_validate_52_bit_bound`). The value
        // must survive decode into the typed field and serialize back
        // to the exact same JSON number (no truncation).
        for value in [
            i64::MIN,
            i64::from(i32::MIN),
            -1,
            0,
            1,
            i64::from(i32::MAX),
            i64::from(i32::MAX) + 1,
            1 << 32,
            (1 << 52) - 1,
            1 << 52,
        ] {
            let topic: DirectMessagesTopic =
                serde_json::from_value(serde_json::json!({ "topic_id": value })).unwrap();
            assert_eq!(topic.topic_id, TopicId(value), "{value}");
            assert_eq!(
                serde_json::to_value(topic).unwrap(),
                serde_json::json!({ "topic_id": value }),
                "{value}"
            );
        }
    }

    #[test]
    fn topic_id_decode_does_not_validate_52_bit_bound() {
        // Disposition (representability, not validation): `TopicId` is a
        // transparent `i64`; the documented 52-bit ceiling is what
        // Telegram is specified to send, but decode currently accepts
        // any `i64`, including `2^52` (one above the ceiling) and
        // `i64::MIN`. Pin that current behavior explicitly so adding
        // validation later is a deliberate, visible contract change.
        for value in [i64::MIN, 1_i64 << 52, i64::MAX] {
            let topic: DirectMessagesTopic =
                serde_json::from_value(serde_json::json!({ "topic_id": value })).unwrap();
            assert_eq!(topic.topic_id, TopicId(value), "{value}");
            assert_eq!(
                DirectMessagesTopic { topic_id: TopicId(value), user: None }.topic_id.0,
                value
            );
        }
    }

    #[test]
    fn wide_topic_id_decodes_in_containing_message() {
        let wide = (1_i64 << 32) + 5;
        let message: Message = serde_json::from_value(serde_json::json!({
            "message_id": 1,
            "date": 1700000000,
            "chat": { "id": ChatId(42), "type": "private", "first_name": "Fixture" },
            "direct_messages_topic": { "topic_id": wide },
            "text": "fixture"
        }))
        .unwrap();
        assert_eq!(message.direct_messages_topic.unwrap().topic_id, TopicId(wide));
    }

    #[test]
    fn wide_topic_id_serializes_in_generated_payloads() {
        use crate::payloads::{setters::*, SendMessage};

        let wide = (1_i64 << 52) - 1;
        let payload = SendMessage::new("hi").direct_messages_topic_id(TopicId(wide));
        let json = serde_json::to_value(payload).unwrap();
        assert_eq!(json["direct_messages_topic_id"], wide);
    }

    /// Payload names derived at runtime from the canonical Bot API IR:
    /// every method whose `args` include `direct_messages_topic_id`,
    /// mapped camelCase -> PascalCase (first letter upper-cased; the IR
    /// names are e.g. `sendMessage`, payloads are `SendMessage`).
    fn ir_topic_bearing_payload_names() -> std::collections::BTreeSet<String> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/codegen/bot_api_ir.json");
        let ir: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("read bot_api_ir.json"))
                .expect("parse bot_api_ir.json");
        let methods = ir["methods"].as_array().expect("IR `methods` is an array");
        let mut names = std::collections::BTreeSet::new();
        for method in methods {
            let has_topic = method["args"]
                .as_array()
                .expect("IR method `args` is an array")
                .iter()
                .any(|arg| arg["name"].as_str() == Some("direct_messages_topic_id"));
            if !has_topic {
                continue;
            }
            let method_name = method["name"].as_str().expect("IR method has a name");
            let mut chars = method_name.chars();
            let first = chars.next().expect("method name is non-empty");
            let payload_name: String = first.to_uppercase().collect::<String>() + chars.as_str();
            assert!(names.insert(payload_name), "duplicate IR method {method_name}");
        }
        names
    }

    /// Count of `"TopicId"` raw types anywhere in a JSON value (generic walk).
    fn count_raw_ty_topic_id(value: &serde_json::Value) -> usize {
        match value {
            serde_json::Value::Object(map) => {
                let here = usize::from(
                    map.get("RawTy").and_then(serde_json::Value::as_str) == Some("TopicId"),
                );
                here + map.values().map(count_raw_ty_topic_id).sum::<usize>()
            }
            serde_json::Value::Array(items) => items.iter().map(count_raw_ty_topic_id).sum(),
            _ => 0,
        }
    }

    fn schema_overrides_topic_id_count() -> usize {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/codegen/schema_overrides.json");
        let overrides: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(path).expect("read schema_overrides.json"),
        )
        .expect("parse schema_overrides.json");
        count_raw_ty_topic_id(&overrides)
    }

    #[test]
    fn wide_topic_id_serializes_in_all_topic_bearing_payloads() {
        // #360 closure: every payload carrying `direct_messages_topic_id`
        // must emit the full 52-bit value, not only SendMessage.
        //
        // The inventory is NOT pinned by a hardcoded count here. At test
        // runtime it is derived from the canonical sources:
        // `src/codegen/bot_api_ir.json` (methods whose `args` include
        // `direct_messages_topic_id`; camelCase method name -> PascalCase
        // payload name by upper-casing the first letter) cross-checked
        // against the `RawTy: "TopicId"` count in
        // `src/codegen/schema_overrides.json`. Adding a 23rd topic-bearing
        // method to the IR and regenerating must fail this test until the
        // explicit payload list below is extended to cover it. NOTE for
        // the integrator: the `SendMediaGroup` entry below uses
        // `InputMedia::Photo`; after #800 merges it may need adaptation
        // (left to the integrator, not done by rebasing this branch).
        use crate::{
            payloads::*,
            types::{
                ChatId, InputFile, InputMedia, InputMediaPhoto, InputPaidMedia,
                InputPaidMediaPhoto, InputRichMessage, LabeledPrice, MessageId,
            },
        };

        let wide = (1_i64 << 52) - 1;
        let topic = TopicId(wide);
        let file = || InputFile::file_id(crate::types::FileId("fixture-file-id".to_owned()));
        let chat = || ChatId(42);
        let from = || ChatId(43);

        let payloads: Vec<(&str, serde_json::Value)> = vec![
            (
                "CopyMessage",
                serde_json::to_value(
                    CopyMessage::new(chat(), from(), MessageId(1)).direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "CopyMessages",
                serde_json::to_value(
                    CopyMessages::new(chat(), from(), [MessageId(1)])
                        .direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "ForwardMessage",
                serde_json::to_value(
                    ForwardMessage::new(chat(), from(), MessageId(1))
                        .direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "ForwardMessages",
                serde_json::to_value(
                    ForwardMessages::new(chat(), from(), [MessageId(1)])
                        .direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "SendAnimation",
                serde_json::to_value(SendAnimation::new(file()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendAudio",
                serde_json::to_value(SendAudio::new(file()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendContact",
                serde_json::to_value(
                    SendContact::new("+10000000000", "Fixture").direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "SendDice",
                serde_json::to_value(SendDice::new(chat()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendDocument",
                serde_json::to_value(SendDocument::new(file()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendInvoice",
                serde_json::to_value(
                    SendInvoice::new(
                        chat(),
                        "title",
                        "description",
                        "payload",
                        "USD",
                        [LabeledPrice::new("label", 100)],
                    )
                    .direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "SendLivePhoto",
                serde_json::to_value(
                    SendLivePhoto::new(file(), file()).direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "SendLocation",
                serde_json::to_value(SendLocation::new(0.0, 0.0).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendMediaGroup",
                serde_json::to_value(
                    SendMediaGroup::new(
                        chat(),
                        [crate::types::InputMediaGroupItem::Photo(InputMediaPhoto::new(file()))],
                    )
                    .direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "SendMessage",
                serde_json::to_value(SendMessage::new("hi").direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendPaidMedia",
                serde_json::to_value(
                    SendPaidMedia::new(
                        chat(),
                        1,
                        [InputPaidMedia::Photo(InputPaidMediaPhoto::new(file()))],
                    )
                    .direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "SendPhoto",
                serde_json::to_value(SendPhoto::new(file()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendRichMessage",
                serde_json::to_value(
                    SendRichMessage::new(InputRichMessage::html("<b>rich</b>"))
                        .direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "SendSticker",
                serde_json::to_value(SendSticker::new(file()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendVenue",
                serde_json::to_value(
                    SendVenue::new(0.0, 0.0, "title", "address").direct_messages_topic_id(topic),
                )
                .unwrap(),
            ),
            (
                "SendVideo",
                serde_json::to_value(SendVideo::new(file()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendVideoNote",
                serde_json::to_value(SendVideoNote::new(file()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
            (
                "SendVoice",
                serde_json::to_value(SendVoice::new(file()).direct_messages_topic_id(topic))
                    .unwrap(),
            ),
        ];

        let ir_names = ir_topic_bearing_payload_names();
        assert_eq!(
            schema_overrides_topic_id_count(),
            ir_names.len(),
            "schema_overrides.json TopicId count disagrees with bot_api_ir.json"
        );
        assert_eq!(
            payloads.len(),
            ir_names.len(),
            "topic-bearing payload inventory changed vs bot_api_ir.json:              extend the \
             explicit payload list in this test to cover the new IR method"
        );
        let test_names: std::collections::BTreeSet<&str> =
            payloads.iter().map(|(name, _)| *name).collect();
        let ir_refs: std::collections::BTreeSet<&str> =
            ir_names.iter().map(String::as_str).collect();
        assert_eq!(
            test_names, ir_refs,
            "payload names in this test must exactly match the IR-derived              \
             direct_messages_topic_id method set (camelCase -> PascalCase)"
        );
        for (name, json) in &payloads {
            assert_eq!(json["direct_messages_topic_id"], wide, "{name}: {json}");
        }
    }

    #[test]
    fn wide_topic_id_decodes_inside_update() {
        use crate::types::Update;

        let wide = (1_i64 << 32) + 7;
        let update: Update = serde_json::from_value(serde_json::json!({
            "update_id": 1,
            "message": {
                "message_id": 1,
                "date": 1700000000,
                "chat": { "id": ChatId(42), "type": "private", "first_name": "Fixture" },
                "direct_messages_topic": { "topic_id": wide },
                "text": "fixture"
            }
        }))
        .unwrap();
        let crate::types::UpdateKind::Message(message) = update.kind else {
            panic!("expected Message update, got {:?}", update.kind);
        };
        assert_eq!(message.direct_messages_topic.unwrap().topic_id, TopicId(wide));
    }

    #[test]
    fn wide_topic_id_round_trips_through_ron() {
        // RON is a dev-dependency of this crate. CBOR is covered from the
        // facade crate instead (bc_021_topic_id_cbor.rs), where serde_cbor
        // is already a dev-dependency; persistence remains unaudited
        // (see BC-021-L01: no persisted TopicId fixture; separate follow-up).
        let wide = (1_i64 << 52) - 1;
        let topic = DirectMessagesTopic { topic_id: TopicId(wide), user: None };
        let encoded = ron::ser::to_string(&topic).unwrap();
        let decoded: DirectMessagesTopic = ron::de::from_str(&encoded).unwrap();
        assert_eq!(decoded.topic_id, TopicId(wide));
    }
}
