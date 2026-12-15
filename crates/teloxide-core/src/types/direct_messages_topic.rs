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
        // Representability boundary corpus: 0, the old i32 ceiling and
        // beyond, 2^32, and the top of the documented 52-bit range. The
        // value must survive decode into the typed field and serialize
        // back to the exact same JSON number (no truncation).
        for value in [
            i64::from(i32::MIN),
            -1,
            0,
            1,
            i64::from(i32::MAX),
            i64::from(i32::MAX) + 1,
            1 << 32,
            (1 << 52) - 1,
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

    #[test]
    fn wide_topic_id_serializes_in_all_topic_bearing_payloads() {
        // #360 closure: every payload carrying `direct_messages_topic_id`
        // must emit the full 52-bit value, not only SendMessage. The count
        // assertion pins the size of this list to the audited inventory
        // (22), so accidental edits to the list itself are caught;
        // schema-check tests guard IR/generated consistency generally.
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

        let payloads: Vec<serde_json::Value> = vec![
            serde_json::to_value(
                CopyMessage::new(chat(), from(), MessageId(1)).direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(
                CopyMessages::new(chat(), from(), [MessageId(1)]).direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(
                ForwardMessage::new(chat(), from(), MessageId(1)).direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(
                ForwardMessages::new(chat(), from(), [MessageId(1)])
                    .direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(SendAnimation::new(file()).direct_messages_topic_id(topic))
                .unwrap(),
            serde_json::to_value(SendAudio::new(file()).direct_messages_topic_id(topic)).unwrap(),
            serde_json::to_value(
                SendContact::new("+10000000000", "Fixture").direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(SendDice::new(chat()).direct_messages_topic_id(topic)).unwrap(),
            serde_json::to_value(SendDocument::new(file()).direct_messages_topic_id(topic))
                .unwrap(),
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
            serde_json::to_value(
                SendLivePhoto::new(file(), file()).direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(SendLocation::new(0.0, 0.0).direct_messages_topic_id(topic))
                .unwrap(),
            serde_json::to_value(
                SendMediaGroup::new(chat(), [InputMedia::Photo(InputMediaPhoto::new(file()))])
                    .direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(SendMessage::new("hi").direct_messages_topic_id(topic)).unwrap(),
            serde_json::to_value(
                SendPaidMedia::new(
                    chat(),
                    1,
                    [InputPaidMedia::Photo(InputPaidMediaPhoto::new(file()))],
                )
                .direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(SendPhoto::new(file()).direct_messages_topic_id(topic)).unwrap(),
            serde_json::to_value(
                SendRichMessage::new(InputRichMessage::html("<b>rich</b>"))
                    .direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(SendSticker::new(file()).direct_messages_topic_id(topic)).unwrap(),
            serde_json::to_value(
                SendVenue::new(0.0, 0.0, "title", "address").direct_messages_topic_id(topic),
            )
            .unwrap(),
            serde_json::to_value(SendVideo::new(file()).direct_messages_topic_id(topic)).unwrap(),
            serde_json::to_value(SendVideoNote::new(file()).direct_messages_topic_id(topic))
                .unwrap(),
            serde_json::to_value(SendVoice::new(file()).direct_messages_topic_id(topic)).unwrap(),
        ];

        assert_eq!(payloads.len(), 22, "topic-bearing payload inventory changed");
        for json in &payloads {
            assert_eq!(json["direct_messages_topic_id"], wide, "{json}");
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
        // is already a dev-dependency; persistence remains unaudited.
        let wide = (1_i64 << 52) - 1;
        let topic = DirectMessagesTopic { topic_id: TopicId(wide), user: None };
        let encoded = ron::ser::to_string(&topic).unwrap();
        let decoded: DirectMessagesTopic = ron::de::from_str(&encoded).unwrap();
        assert_eq!(decoded.topic_id, TopicId(wide));
    }
}
