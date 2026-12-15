use derive_more::{Display, From};
use serde::{Deserialize, Serialize};

use crate::types::{ChatId, UserId, UserIdOutOfChatRange};

/// A unique identifier for the target chat or username of the target channel
/// (in the format `@channelusername`).
#[derive(Clone, PartialEq, Eq, Hash)]
#[derive(Debug, Display, From)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum Recipient {
    /// A chat identifier.
    #[display("{_0}")]
    Id(ChatId),

    /// A channel username (in the format @channelusername).
    #[display("{_0}")]
    ChannelUsername(String),
}

impl TryFrom<UserId> for Recipient {
    type Error = UserIdOutOfChatRange;

    /// Convert a user before passing it to a requester with an
    /// `Into<Recipient>` bound. Chat IDs and channel usernames are unchanged.
    ///
    /// ```compile_fail,E0277
    /// use teloxide_core::{payloads::SendMessageSetters, requests::Requester, types::UserId, Bot};
    /// let bot = Bot::new("token");
    /// let _ = bot.send_message("hello").chat_id(UserId(42));
    /// ```
    ///
    /// ```
    /// use teloxide_core::{
    ///     payloads::SendMessageSetters,
    ///     requests::Requester,
    ///     types::{Recipient, UserId, UserIdOutOfChatRange},
    ///     Bot,
    /// };
    /// # fn main() -> Result<(), UserIdOutOfChatRange> {
    /// let bot = Bot::new("token");
    /// let _ = bot.send_message("hello").chat_id(Recipient::try_from(UserId(42))?);
    /// # Ok(()) }
    /// ```
    fn try_from(id: UserId) -> Result<Self, Self::Error> {
        ChatId::try_from(id).map(Self::Id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_id_id_serialization() {
        let expected_json = String::from("123456");
        let actual_json = serde_json::to_string(&Recipient::Id(ChatId(123_456))).unwrap();

        assert_eq!(expected_json, actual_json)
    }

    #[test]
    fn chat_id_channel_username_serialization() {
        let expected_json = String::from(r#""@username""#);
        let actual_json =
            serde_json::to_string(&Recipient::ChannelUsername(String::from("@username"))).unwrap();

        assert_eq!(expected_json, actual_json)
    }
}
