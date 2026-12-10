use serde::{Deserialize, Serialize};

use crate::types::{ChatId, PhotoSize, RequestId};

/// Information about a chat that was shared with the bot using a
/// [`KeyboardButtonRequestChat`] button.
///
/// [`KeyboardButtonRequestChat`]: crate::types::KeyboardButtonRequestChat
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChatShared {
    /// Identifier of the request.
    pub request_id: RequestId,

    /// Identifier of the shared chat.
    pub chat_id: ChatId,

    /// Title of the chat, if it was requested.
    pub title: Option<String>,

    /// Username of the chat, if it was requested.
    pub username: Option<String>,

    /// Available sizes of the chat photo, if it was requested.
    pub photo: Option<Vec<PhotoSize>>,
}

#[cfg(test)]
mod tests {
    use serde_json::{from_str, to_string};

    use super::*;
    use crate::types::MessageChatShared;

    fn absent() -> ChatShared {
        ChatShared {
            request_id: RequestId(348349),
            chat_id: ChatId(384939),
            title: None,
            username: None,
            photo: None,
        }
    }

    /// Optional-field emission policy (#260): absent fields are omitted,
    /// present-but-empty collections are still emitted, and explicit
    /// nulls on input canonicalize to the omitted form on output.
    #[test]
    fn absent_optionals_are_omitted_not_null() {
        assert_eq!(to_string(&absent()).unwrap(), r#"{"request_id":348349,"chat_id":384939}"#);
    }

    #[test]
    fn present_optionals_are_emitted_exactly() {
        let present = ChatShared {
            title: Some("Title".into()),
            username: None,
            photo: Some(Vec::new()),
            ..absent()
        };
        assert_eq!(
            to_string(&present).unwrap(),
            r#"{"request_id":348349,"chat_id":384939,"title":"Title","photo":[]}"#
        );
    }

    #[test]
    fn explicit_nulls_canonicalize_and_nested_shape_is_omitted() {
        let parsed: ChatShared = from_str(
            r#"{"request_id":348349,"chat_id":384939,"title":null,"username":null,"photo":null}"#,
        )
        .unwrap();
        assert_eq!(parsed, absent());

        let nested = MessageChatShared { chat_shared: absent() };
        assert_eq!(
            to_string(&nested).unwrap(),
            r#"{"chat_shared":{"request_id":348349,"chat_id":384939}}"#
        );
    }
}
