use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::types::{Chat, MessageId, User};

/// This object describes the origin of a message
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[serde(tag = "type")]
pub enum MessageOrigin {
    User {
        /// Date the message was sent originally in Unix time
        #[serde(with = "crate::types::serde_date_from_unix_timestamp")]
        #[cfg_attr(test, schemars(with = "i64"))]
        date: DateTime<Utc>,
        /// User that sent the message originally
        sender_user: User,
    },
    HiddenUser {
        /// Date the message was sent originally in Unix time
        #[serde(with = "crate::types::serde_date_from_unix_timestamp")]
        #[cfg_attr(test, schemars(with = "i64"))]
        date: DateTime<Utc>,
        /// Name of the user that sent the message originally
        sender_user_name: String,
    },
    Chat {
        /// Date the message was sent originally in Unix time
        #[serde(with = "crate::types::serde_date_from_unix_timestamp")]
        #[cfg_attr(test, schemars(with = "i64"))]
        date: DateTime<Utc>,
        /// Chat that sent the message originally
        sender_chat: Chat,
        /// For messages originally sent by an anonymous chat administrator,
        /// original message author signature
        author_signature: Option<String>,
    },
    Channel {
        /// Date the message was sent originally in Unix time
        #[serde(with = "crate::types::serde_date_from_unix_timestamp")]
        #[cfg_attr(test, schemars(with = "i64"))]
        date: DateTime<Utc>,
        /// Channel chat to which the message was originally sent
        chat: Chat,
        /// Unique message identifier inside the chat
        #[serde(flatten)]
        message_id: MessageId,
        /// Signature of the original post author
        author_signature: Option<String>,
    },
}

impl MessageOrigin {
    pub fn date(&self) -> DateTime<Utc> {
        *match self {
            Self::User { date, .. } => date,
            Self::HiddenUser { date, .. } => date,
            Self::Chat { date, .. } => date,
            Self::Channel { date, .. } => date,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Message;

    const USER: &str = r#"{"id":7,"is_bot":false,"first_name":"Ann"}"#;
    const CHAT: &str = r#"{"id":42,"type":"private","first_name":"Ann"}"#;

    fn origin_with_date(date: &str) -> Vec<String> {
        vec![
            format!(r#"{{"type":"user","date":{date},"sender_user":{USER}}}"#),
            format!(r#"{{"type":"hidden_user","date":{date},"sender_user_name":"source"}}"#),
            format!(r#"{{"type":"chat","date":{date},"sender_chat":{CHAT}}}"#),
            format!(r#"{{"type":"channel","date":{date},"chat":{CHAT},"message_id":5}}"#),
        ]
    }

    #[test]
    fn valid_and_zero_dates_decode_for_all_variants() {
        for wire in origin_with_date("1700000000") {
            let origin: MessageOrigin = serde_json::from_str(&wire).unwrap();
            assert_eq!(origin.date().timestamp(), 1700000000, "{wire}");
        }
        for wire in origin_with_date("0") {
            let origin: MessageOrigin = serde_json::from_str(&wire).unwrap();
            assert_eq!(origin.date().timestamp(), 0, "{wire}");
        }
    }

    #[test]
    fn missing_or_invalid_dates_are_rejected_for_all_variants() {
        for wire in origin_with_date(r#""soon""#) {
            assert!(serde_json::from_str::<MessageOrigin>(&wire).is_err(), "{wire}");
        }
        for wire in [
            format!(r#"{{"type":"user","sender_user":{USER}}}"#),
            r#"{"type":"hidden_user","sender_user_name":"source"}"#.to_owned(),
            format!(r#"{{"type":"chat","sender_chat":{CHAT}}}"#),
            format!(r#"{{"type":"channel","chat":{CHAT},"message_id":5}}"#),
        ] {
            assert!(serde_json::from_str::<MessageOrigin>(&wire).is_err(), "{wire}");
        }

        // The containing message inherits the rejection.
        let message = format!(
            r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"forward_origin":{{"type":"hidden_user","sender_user_name":"source"}}}}"#
        );
        assert!(serde_json::from_str::<Message>(&message).is_err());
    }
}
