use serde::{Deserialize, Serialize};

use super::inaccessible_message_policy;
use crate::types::{Chat, InaccessibleMessage, Message, MessageId};

/// This object describes a message that can be inaccessible to the bot. It can
/// be one of:
/// - [Message]
/// - [InaccessibleMessage]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum MaybeInaccessibleMessage {
    Inaccessible(InaccessibleMessage),
    Regular(Box<Message>),
}

impl MaybeInaccessibleMessage {
    pub fn id(&self) -> MessageId {
        match self {
            Self::Inaccessible(i_message) => i_message.message_id,
            Self::Regular(message) => message.id,
        }
    }

    #[must_use]
    pub fn regular_message(&self) -> Option<&Message> {
        match self {
            Self::Regular(message) => Some(message),
            Self::Inaccessible(_) => None,
        }
    }

    #[must_use]
    pub fn chat(&self) -> &Chat {
        match self {
            Self::Regular(message) => &message.chat,
            Self::Inaccessible(i_message) => &i_message.chat,
        }
    }
}

impl<'de> Deserialize<'de> for MaybeInaccessibleMessage {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let message: Message = Message::deserialize(deserializer)?;

        // Thank you, TBA 7.0 authors!
        if inaccessible_message_policy::is_inaccessible(message.date.timestamp()) {
            return Ok(MaybeInaccessibleMessage::Inaccessible(InaccessibleMessage {
                chat: message.chat,
                message_id: message.id,
            }));
        }
        Ok(MaybeInaccessibleMessage::Regular(Box::new(message)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inaccessible_message() {
        let json = r#"{
            "chat": {
                "id": 42,
                "first_name": "Вадим Игоревич",
                "last_name": "Сырцев",
                "username": "syrtcevvi",
                "type": "private"
            },
            "message_id": 4,
            "date": 0
        }"#;

        let inaccessible_message = serde_json::from_str::<MaybeInaccessibleMessage>(json);
        assert!(inaccessible_message.is_ok());
        assert!(matches!(inaccessible_message.unwrap(), MaybeInaccessibleMessage::Inaccessible(_)));
    }

    #[test]
    fn test_regular_message() {
        let json = r#"{
            "chat": {
                "id": 42,
                "first_name": "Вадим Игоревич",
                "last_name": "Сырцев",
                "username": "syrtcevvi",
                "type": "private"
            },
            "message_id": 4,
            "date": 1
        }"#;

        let regular_message = serde_json::from_str::<MaybeInaccessibleMessage>(json);
        assert!(regular_message.is_ok());
        assert!(matches!(regular_message.unwrap(), MaybeInaccessibleMessage::Regular(_)));
    }

    const INACCESSIBLE_MESSAGE: &str = r#"{
        "chat": {"id": 42, "first_name": "Вадим", "type": "private"},
        "message_id": 4,
        "date": 0
    }"#;

    const REGULAR_MESSAGE: &str = r#"{
        "chat": {"id": 42, "first_name": "Вадим", "type": "private"},
        "message_id": 4,
        "date": 1567927221
    }"#;

    #[test]
    fn inaccessible_variant_round_trips_with_the_zero_date() {
        let message: MaybeInaccessibleMessage = serde_json::from_str(INACCESSIBLE_MESSAGE).unwrap();
        assert!(matches!(message, MaybeInaccessibleMessage::Inaccessible(_)));

        let encoded = serde_json::to_value(&message).unwrap();
        assert_eq!(encoded["date"], 0);

        let decoded: MaybeInaccessibleMessage = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, message);
    }

    #[test]
    fn regular_variant_round_trips_without_changing_the_date() {
        let message: MaybeInaccessibleMessage = serde_json::from_str(REGULAR_MESSAGE).unwrap();
        assert!(matches!(message, MaybeInaccessibleMessage::Regular(_)));

        let encoded = serde_json::to_value(&message).unwrap();
        assert_eq!(encoded["date"], 1567927221);

        let decoded: MaybeInaccessibleMessage = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, message);
    }

    #[test]
    fn callback_query_round_trips_an_inaccessible_message() {
        let json = format!(
            r#"{{
                "id": "4382bfdd79f20cd826",
                "from": {{"id": 42, "is_bot": false, "first_name": "Вадим"}},
                "message": {INACCESSIBLE_MESSAGE},
                "chat_instance": "-9223372036854775808",
                "data": "button"
            }}"#
        );

        let query: crate::types::CallbackQuery = serde_json::from_str(&json).unwrap();
        assert!(matches!(query.message, Some(MaybeInaccessibleMessage::Inaccessible(_))));

        let encoded = serde_json::to_value(&query).unwrap();
        assert_eq!(encoded["message"]["date"], 0);

        let decoded: crate::types::CallbackQuery = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, query);
    }
    #[test]
    fn wrapper_discrimination_unchanged_by_direct_contract() {
        let base = |date_field: &str| {
            format!(
                r#"{{"chat":{{"id":42,"type":"private","first_name":"A"}},"message_id":4{date_field}}}"#
            )
        };
        // Zero date discriminates to Inaccessible; nonzero stays Regular.
        assert!(matches!(
            serde_json::from_str::<MaybeInaccessibleMessage>(&base(",\"date\":0")).unwrap(),
            MaybeInaccessibleMessage::Inaccessible(_)
        ));
        assert!(matches!(
            serde_json::from_str::<MaybeInaccessibleMessage>(&base(",\"date\":999")).unwrap(),
            MaybeInaccessibleMessage::Regular(_)
        ));
        // The wrapper path decodes a full Message, so a missing date is an
        // error there (unlike the lenient direct decode).
        assert!(serde_json::from_str::<MaybeInaccessibleMessage>(&base("")).is_err());
        assert!(serde_json::from_str::<MaybeInaccessibleMessage>(&base(",\"date\":\"0\"")).is_err());
    }

    #[test]
    fn wrapper_discrimination_cbor_matches_json() {
        for (date, inaccessible) in [(0_i64, true), (999, false)] {
            let value = serde_json::json!({
                "chat": {"id": 42, "type": "private", "first_name": "A"},
                "message_id": 4,
                "date": date
            });
            let bytes = serde_cbor::to_vec(&value).unwrap();
            let decoded = serde_cbor::from_slice::<MaybeInaccessibleMessage>(&bytes).unwrap();
            assert_eq!(
                matches!(decoded, MaybeInaccessibleMessage::Inaccessible(_)),
                inaccessible,
                "{value}"
            );
        }
    }
}
