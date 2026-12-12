use derive_more::derive::From;
use serde::{Deserialize, Serialize};

use crate::types::{MaybeInaccessibleMessage, Message, User};

/// A unique identifier for this query.
#[derive(
    Default,
    Clone,
    Debug,
    derive_more::Display,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    From
)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
#[from(&'static str, String)]
pub struct CallbackQueryId(pub String);

/// This object represents an incoming callback query from a callback button in
/// an [inline keyboard] or in a rich message.
///
/// If the button that originated the query belongs to a message sent by the
/// bot, the field `message` will be present, unless the field
/// `inline_message_id` is used instead as specified by the
/// `callback_query_mode` setting of `setMySettings`. If the button belongs to
/// a message sent via the bot (in [inline mode]), the field
/// `inline_message_id` will be present. Exactly one of the fields `data` or
/// `game_short_name` will be present.
///
/// For bot-sent messages, `default` uses `message`, `inline` uses
/// `inline_message_id`, and `auto` uses `inline_message_id` when the message
/// is inaccessible (a just-deleted message can still use `message`).
///
/// The decoder preserves independent field presence: it accepts both or
/// neither of `data`/`game_short_name` and accepts `inline_message_id`
/// alongside `message`. This tolerance is not a documented server output shape.
/// Origin must not be inferred from `inline_message_id` alone.
///
/// [The official docs](https://core.telegram.org/bots/api#callbackquery).
///
/// [inline keyboard]: https://core.telegram.org/bots#inline-keyboards-and-on-the-fly-updating
/// [inline mode]: https://core.telegram.org/bots/api#inline-mode
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct CallbackQuery {
    /// A unique identifier for this query.
    pub id: CallbackQueryId,

    /// A sender.
    pub from: User,

    /// Message sent by the bot with the callback button that originated the
    /// query. Absent when `inline_message_id` is used instead, as
    /// specified by the `callback_query_mode` bot setting.
    ///
    /// Note: if the message is too old, it will be
    /// [`MaybeInaccessibleMessage::Inaccessible`].
    pub message: Option<Box<MaybeInaccessibleMessage>>,

    /// Identifier of the message sent via the bot in inline mode, that
    /// originated the query. Can also be present for messages sent by
    /// the bot, depending on the `callback_query_mode` bot setting.
    pub inline_message_id: Option<String>,

    /// A global identifier, uniquely corresponding to the chat to which the
    /// message with the callback button was sent. Useful for high scores in
    /// [games].
    ///
    /// [games]: https://core.telegram.org/bots/api#games
    pub chat_instance: String,

    /// A data associated with the callback button.
    pub data: Option<String>,

    /// A short name of a Game to be returned, serves as the unique identifier
    /// for the game.
    pub game_short_name: Option<String>,
}

impl CallbackQuery {
    /// Returns all users that are "contained" in this `CallbackQuery`
    /// structure.
    ///
    /// This might be useful to track information about users.
    /// Note that this function can return duplicate users.
    pub fn mentioned_users(&self) -> impl Iterator<Item = &User> {
        use crate::util::flatten;
        use std::iter::once;

        once(&self.from).chain(flatten(self.regular_message().map(Message::mentioned_users)))
    }

    #[must_use]
    pub fn regular_message(&self) -> Option<&Message> {
        self.message
            .as_deref()
            // If we can access the message
            .and_then(|maybe| maybe.regular_message())
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{ChatId, MessageId, UserId};

    use super::*;

    const DATE: i64 = 1_569_518_829;

    fn user_json() -> serde_json::Value {
        serde_json::json!({ "id": 12345, "is_bot": false, "first_name": "firstName" })
    }

    fn expected_user() -> User {
        User {
            id: UserId(12345),
            is_bot: false,
            first_name: "firstName".to_string(),
            last_name: None,
            username: None,
            language_code: None,
            is_premium: false,
            added_to_attachment_menu: false,
        }
    }

    fn message_json(date: i64) -> serde_json::Value {
        serde_json::json!({
            "message_id": 77,
            "date": date,
            "chat": { "id": 1, "type": "private", "first_name": "Chat" },
            "text": "button message",
        })
    }

    /// Builds a query wire object with the given optional fields; `None`
    /// omits the key entirely (independent wire presence, #256).
    fn query_json(
        message: Option<serde_json::Value>,
        inline_message_id: Option<&str>,
        data: Option<&str>,
        game_short_name: Option<&str>,
    ) -> String {
        let mut query = serde_json::json!({
            "id": "id",
            "from": user_json(),
            "chat_instance": "123456",
        });
        if let Some(message) = message {
            query["message"] = message;
        }
        if let Some(inline_message_id) = inline_message_id {
            query["inline_message_id"] = serde_json::json!(inline_message_id);
        }
        if let Some(data) = data {
            query["data"] = serde_json::json!(data);
        }
        if let Some(game_short_name) = game_short_name {
            query["game_short_name"] = serde_json::json!(game_short_name);
        }
        query.to_string()
    }

    fn decode(json: &str) -> CallbackQuery {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn ordinary_message_with_data() {
        let actual = decode(&query_json(Some(message_json(DATE)), None, Some("some_data"), None));
        assert_eq!(actual.id, CallbackQueryId("id".to_owned()));
        assert_eq!(actual.from, expected_user());
        assert_eq!(actual.chat_instance, "123456");
        assert_eq!(actual.inline_message_id, None);
        assert_eq!(actual.data.as_deref(), Some("some_data"));
        assert_eq!(actual.game_short_name, None);
        let message = actual.regular_message().expect("regular message");
        assert_eq!(message.id, MessageId(77));
        assert_eq!(message.chat.id, ChatId(1));
    }

    #[test]
    fn inaccessible_message_with_data() {
        // Date 0 marks the inaccessible representation.
        let actual = decode(&query_json(Some(message_json(0)), None, Some("some_data"), None));
        assert!(matches!(
            actual.message.as_deref(),
            Some(MaybeInaccessibleMessage::Inaccessible(_))
        ));
        assert_eq!(actual.regular_message(), None);
        assert_eq!(actual.message.as_ref().map(|m| m.id()), Some(MessageId(77)));
        assert_eq!(actual.data.as_deref(), Some("some_data"));
    }

    #[test]
    fn inline_mode_with_data() {
        let actual = decode(&query_json(None, Some("i_m_id"), Some("some_data"), None));
        assert_eq!(actual.message, None);
        assert_eq!(actual.inline_message_id.as_deref(), Some("i_m_id"));
        assert_eq!(actual.data.as_deref(), Some("some_data"));
        assert_eq!(actual.game_short_name, None);
    }

    #[test]
    fn decoder_tolerates_inline_id_alongside_ordinary_message() {
        // Bot API 10.5 documents replacement, not simultaneous fields.
        // Pin decoder tolerance separately from valid server shapes.
        let actual =
            decode(&query_json(Some(message_json(DATE)), Some("i_m_id"), Some("some_data"), None));
        assert!(actual.regular_message().is_some());
        assert_eq!(actual.inline_message_id.as_deref(), Some("i_m_id"));
        // Both presences survive a serialization round trip exactly.
        let value = serde_json::to_value(&actual).unwrap();
        let object = value.as_object().unwrap();
        assert!(object.contains_key("message"));
        assert_eq!(object.get("inline_message_id").unwrap(), "i_m_id");
        assert!(!object.contains_key("game_short_name"));
        assert_eq!(decode(&serde_json::to_string(&actual).unwrap()), actual);
    }

    #[test]
    fn game_short_name_alternative() {
        let actual = decode(&query_json(None, Some("i_m_id"), None, Some("game_name")));
        assert_eq!(actual.data, None);
        assert_eq!(actual.game_short_name.as_deref(), Some("game_name"));
        assert_eq!(actual.inline_message_id.as_deref(), Some("i_m_id"));
    }

    #[test]
    fn invalid_data_game_combinations_are_tolerated() {
        // Documented tolerance (#256): the decoder is structural and
        // forward-compatible — both-present and neither-present decode
        // with wire presence preserved instead of rejecting the update.
        let both = decode(&query_json(None, Some("i_m_id"), Some("some_data"), Some("game_name")));
        assert_eq!(both.data.as_deref(), Some("some_data"));
        assert_eq!(both.game_short_name.as_deref(), Some("game_name"));

        let neither = decode(&query_json(None, Some("i_m_id"), None, None));
        assert_eq!(neither.data, None);
        assert_eq!(neither.game_short_name, None);
    }
}
