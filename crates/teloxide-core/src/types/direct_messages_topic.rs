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
}
