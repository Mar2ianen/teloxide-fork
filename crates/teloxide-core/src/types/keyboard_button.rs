use serde::{de, de::Error, Deserialize, Deserializer, Serialize, Serializer};

use crate::types::{
    CustomEmojiId, KeyboardButtonPollType, KeyboardButtonRequestChat,
    KeyboardButtonRequestManagedBot, KeyboardButtonRequestUsers, True, WebAppInfo,
};

/// This object represents one button of the reply keyboard.
///
/// For filter text buttons String can be used instead of this object to specify
/// text of the button.
///
/// [The official docs](https://core.telegram.org/bots/api#keyboardbutton).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct KeyboardButton {
    /// Text of the button. If none of the optional fields are used, it will
    /// be sent as a message when the button is pressed.
    pub text: String,

    /// Request something from user. This is available in private chats only.
    ///
    /// See [`ButtonRequest`] documentation for options on what can be
    /// requested.
    #[serde(flatten)]
    pub request: Option<Box<ButtonRequest>>,

    /// Unique identifier of the custom emoji shown before the text of the
    /// button.
    pub icon_custom_emoji_id: Option<CustomEmojiId>,

    /// Style of the button.
    ///
    /// The Bot API documents `danger`, `success`, and `primary`,
    /// with the app-specific default when omitted. Outgoing reply-keyboard
    /// validation also preserves the server's accepted spellings: ASCII
    /// case variants, `"default"`, and the empty string. This does not
    /// change the string on the wire or restrict what may be decoded.
    pub style: Option<String>,
}

impl<'de> Deserialize<'de> for KeyboardButton {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        // Decode recognized request fields directly. A flattened Option would
        // discard malformed requests, and a JSON intermediary would change
        // the accepted representations on other Serde backends.
        struct KeyboardButtonVisitor;

        impl<'de> de::Visitor<'de> for KeyboardButtonVisitor {
            type Value = KeyboardButton;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a keyboard button object")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let mut text: Option<String> = None;
                let mut icon_custom_emoji_id = None;
                let mut style = None;
                let mut request = None;

                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "text" => {
                            if text.is_some() {
                                return Err(de::Error::duplicate_field("text"));
                            }
                            text = Some(map.next_value()?);
                        }
                        "icon_custom_emoji_id" => {
                            if icon_custom_emoji_id.is_some() {
                                return Err(de::Error::duplicate_field("icon_custom_emoji_id"));
                            }
                            icon_custom_emoji_id = Some(map.next_value::<Option<CustomEmojiId>>()?);
                        }
                        "style" => {
                            if style.is_some() {
                                return Err(de::Error::duplicate_field("style"));
                            }
                            style = Some(map.next_value::<Option<String>>()?);
                        }
                        "request_contact"
                        | "request_location"
                        | "request_chat"
                        | "request_users"
                        | "request_managed_bot"
                        | "request_poll"
                        | "web_app" => {
                            if request.is_some() {
                                return Err(de::Error::custom(
                                    "keyboard button request fields are mutually exclusive and \
                                     may not be repeated",
                                ));
                            }
                            // The shared serializer uses Option fields, which are
                            // explicit in RON even though JSON emits a bare value.
                            request = match key.as_str() {
                                "request_contact" => map
                                    .next_value::<Option<True>>()?
                                    .map(|True| ButtonRequest::Contact),
                                "request_location" => map
                                    .next_value::<Option<True>>()?
                                    .map(|True| ButtonRequest::Location),
                                "request_chat" => {
                                    map.next_value::<Option<_>>()?.map(ButtonRequest::RequestChat)
                                }
                                "request_users" => {
                                    map.next_value::<Option<_>>()?.map(ButtonRequest::RequestUsers)
                                }
                                "request_managed_bot" => map
                                    .next_value::<Option<_>>()?
                                    .map(ButtonRequest::RequestManagedBot),
                                "request_poll" => {
                                    map.next_value::<Option<_>>()?.map(ButtonRequest::Poll)
                                }
                                "web_app" => {
                                    map.next_value::<Option<_>>()?.map(ButtonRequest::WebApp)
                                }
                                _ => unreachable!("checked request field"),
                            };
                            if request.is_none() {
                                return Err(de::Error::custom(
                                    "keyboard button request field cannot be null",
                                ));
                            }
                        }
                        _ => {
                            let _ = map.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }

                let text = text.ok_or_else(|| de::Error::missing_field("text"))?;
                Ok(KeyboardButton {
                    text,
                    request: request.map(Box::new),
                    icon_custom_emoji_id: icon_custom_emoji_id.flatten(),
                    style: style.flatten(),
                })
            }
        }

        deserializer.deserialize_map(KeyboardButtonVisitor)
    }
}

impl KeyboardButton {
    #[must_use]
    pub fn new<T>(text: T) -> Self
    where
        T: Into<String>,
    {
        Self { text: text.into(), request: None, icon_custom_emoji_id: None, style: None }
    }

    #[must_use]
    pub fn request<T>(mut self, val: T) -> Self
    where
        T: Into<ButtonRequest>,
    {
        self.request = Some(Box::new(val.into()));
        self
    }
}

/// Request something from user, when a button is pressed.
///
/// See individual variants documentation for more info.
#[derive(Clone, Debug, Eq, Hash, PartialEq /*, Serialize, Deserialize */)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum ButtonRequest {
    /// If this variant is used, the user's current location will be sent when
    /// the button is pressed.
    ///
    /// **Note:** this option will only work in Telegram versions released after
    /// 9 April, 2016. Older clients will display unsupported message.
    #[cfg_attr(test, schemars(rename = "request_location", with = "bool"))]
    Location,

    /// If this variant is used, the user's phone number will be sent as a
    /// contact when the button is pressed.
    ///
    /// **Note:** this option will only work in Telegram versions released after
    /// 9 April, 2016. Older clients will display unsupported message.
    #[cfg_attr(test, schemars(rename = "request_contact", with = "bool"))]
    Contact,

    /// If this variant is used, pressing the button will open a list of
    /// suitable chats. Tapping on a chat will send its identifier to the bot in
    /// a [`chat_shared`] service message.
    ///
    /// [`chat_shared`]: crate::types::MessageKind::ChatShared
    #[cfg_attr(test, schemars(rename = "request_chat"))]
    RequestChat(KeyboardButtonRequestChat),

    /// If specified, pressing the button will open a list of suitable users.
    /// Identifiers of selected users will be sent to the bot in a
    /// “users_shared” service message. Available in private chats only.
    #[cfg_attr(test, schemars(rename = "request_users"))]
    RequestUsers(KeyboardButtonRequestUsers),

    /// If specified, pressing the button will ask the user to create and share
    /// a bot that will be managed by the current bot.
    #[cfg_attr(test, schemars(rename = "request_managed_bot"))]
    RequestManagedBot(KeyboardButtonRequestManagedBot),

    /// If this variant is used, the user will be asked to create a poll and
    /// send it to the bot when the button is pressed.
    ///
    /// **Note:** this option will only work in Telegram versions released after
    /// 23 January, 2020. Older clients will display unsupported message.
    #[cfg_attr(test, schemars(rename = "request_poll"))]
    Poll(KeyboardButtonPollType),

    /// If this variant is used, the described Web App will be launched when the
    /// button is pressed. The Web App will be able to send a “web_app_data”
    /// service message.
    ///
    /// **Note:** this option will only work in Telegram versions released after
    /// 16 April, 2022. Older clients will display unsupported message.
    #[cfg_attr(test, schemars(rename = "web_app"))]
    WebApp(WebAppInfo),
}

/// Helper struct for (de)serializing [`ButtonRequest`](ButtonRequest)
#[serde_with::skip_serializing_none]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct RawRequest {
    /// If `true`, the user's phone number will be sent as a contact
    /// when the button is pressed. Available in private chats only.
    #[serde(rename = "request_contact")]
    contact: Option<True>,

    /// If `true`, the user's current location will be sent when the
    /// button is pressed. Available in private chats only.
    #[serde(rename = "request_location")]
    location: Option<True>,

    /// If specified, pressing the button will open a list of suitable chats.
    /// Tapping on a chat will send its identifier to the bot in a “chat_shared”
    /// service message. Available in private chats only.
    #[serde(rename = "request_chat")]
    chat: Option<KeyboardButtonRequestChat>,

    /// If specified, pressing the button will open a list of suitable users.
    /// Identifiers of selected users will be sent to the bot in a
    /// “users_shared” service message. Available in private chats only.
    #[serde(rename = "request_users")]
    users: Option<KeyboardButtonRequestUsers>,

    /// If specified, pressing the button will ask the user to create and share
    /// a bot that will be managed by the current bot.
    #[serde(rename = "request_managed_bot")]
    managed_bot: Option<KeyboardButtonRequestManagedBot>,

    /// If specified, the user will be asked to create a poll and
    /// send it to the bot when the button is pressed. Available in private
    /// chats only.
    #[serde(rename = "request_poll")]
    poll: Option<KeyboardButtonPollType>,

    /// If specified, the described Web App will be launched when the button is
    /// pressed. The Web App will be able to send a “web_app_data” service
    /// message. Available in private chats only.
    web_app: Option<Box<WebAppInfo>>,
}

impl<'de> Deserialize<'de> for ButtonRequest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = RawRequest::deserialize(deserializer)?;
        match raw {
            RawRequest { contact, location, chat, users, managed_bot, poll, web_app }
                if 1 < (contact.is_some() as u8
                    + location.is_some() as u8
                    + chat.is_some() as u8
                    + users.is_some() as u8
                    + managed_bot.is_some() as u8
                    + poll.is_some() as u8
                    + web_app.is_some() as u8) =>
            {
                Err(D::Error::custom(
                    "`request_contact`, `request_location`, `request_chat`, `request_users`, \
                     `request_managed_bot`, `request_poll` and `web_app` fields are mutually \
                     exclusive",
                ))
            }
            RawRequest { contact: Some(True), .. } => Ok(Self::Contact),
            RawRequest { location: Some(True), .. } => Ok(Self::Location),
            RawRequest { chat: Some(request_chat), .. } => Ok(Self::RequestChat(request_chat)),
            RawRequest { users: Some(request_users), .. } => Ok(Self::RequestUsers(request_users)),
            RawRequest { managed_bot: Some(request_managed_bot), .. } => {
                Ok(Self::RequestManagedBot(request_managed_bot))
            }
            RawRequest { poll: Some(poll_type), .. } => Ok(Self::Poll(poll_type)),
            RawRequest { web_app: Some(web_app), .. } => Ok(Self::WebApp(*web_app)),

            RawRequest {
                contact: None,
                location: None,
                chat: None,
                users: None,
                managed_bot: None,
                poll: None,
                web_app: None,
            } => Err(D::Error::custom(
                "Either one of `request_contact`, `request_chat`, `request_users`, \
                 `request_managed_bot`, `request_location`, `request_poll` and `web_app` fields \
                 is required",
            )),
        }
    }
}

impl Serialize for ButtonRequest {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut raw = RawRequest {
            contact: None,
            location: None,
            chat: None,
            users: None,
            managed_bot: None,
            poll: None,
            web_app: None,
        };

        match self {
            Self::Contact => raw.contact = Some(True),
            Self::Location => raw.location = Some(True),
            Self::RequestChat(request_chat) => raw.chat = Some(request_chat.clone()),
            Self::RequestUsers(request_users) => raw.users = Some(request_users.clone()),
            Self::RequestManagedBot(request_managed_bot) => {
                raw.managed_bot = Some(request_managed_bot.clone());
            }
            Self::Poll(poll_type) => raw.poll = Some(poll_type.clone()),
            Self::WebApp(web_app) => raw.web_app = Some(Box::new(web_app.clone())),
        };

        raw.serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use crate::types::RequestId;

    use super::*;

    #[test]
    fn serialize_no_request() {
        let button = KeyboardButton {
            text: String::from(""),
            request: None,
            icon_custom_emoji_id: None,
            style: None,
        };
        let expected = r#"{"text":""}"#;
        let actual = serde_json::to_string(&button).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn serialize_request_contact() {
        let button = KeyboardButton {
            text: String::from(""),
            request: Some(Box::new(ButtonRequest::Contact)),
            icon_custom_emoji_id: None,
            style: None,
        };
        let expected = r#"{"text":"","request_contact":true}"#;
        let actual = serde_json::to_string(&button).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn serialize_chat_request() {
        let button = KeyboardButton {
            text: String::from(""),
            request: Some(Box::new(ButtonRequest::RequestChat(KeyboardButtonRequestChat::new(
                RequestId(0),
                false,
            )))),
            icon_custom_emoji_id: None,
            style: None,
        };
        let expected = r#"{"text":"","request_chat":{"request_id":0,"chat_is_channel":false}}"#;
        let actual = serde_json::to_string(&button).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn deserialize_no_request() {
        let json = r#"{"text":""}"#;
        let expected = KeyboardButton {
            text: String::from(""),
            request: None,
            icon_custom_emoji_id: None,
            style: None,
        };
        let actual = serde_json::from_str(json).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn deserialize_request_contact() {
        let json = r#"{"text":"","request_contact":true}"#;
        let expected = KeyboardButton {
            text: String::from(""),
            request: Some(Box::new(ButtonRequest::Contact)),
            icon_custom_emoji_id: None,
            style: None,
        };
        let actual = serde_json::from_str(json).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn malformed_request_payloads_error_instead_of_dropping_request() {
        // #546: presence of any `request_*` key routes through
        // ButtonRequest validation; errors must surface, not degrade
        // silently to `request = None`.
        for json in [
            // Mutually exclusive variants.
            r#"{"text":"hi","request_contact":true,"request_location":true}"#,
            // Type error inside request_chat (chat_is_channel missing,
            // chat_id mistyped) — invalid either way.
            r#"{"text":"hi","request_chat":{"chat_id":"bad","request_id":1}}"#,
            // Type error inside request_poll.
            r#"{"text":"hi","request_poll":{"type":42}}"#,
            // request_contact must be `true` when present.
            r#"{"text":"hi","request_contact":false}"#,
        ] {
            assert!(serde_json::from_str::<KeyboardButton>(json).is_err(), "must error: {json}");
        }
    }

    #[test]
    fn absent_request_still_decodes_as_none() {
        let button: KeyboardButton = serde_json::from_str(r#"{"text":"hi"}"#).unwrap();
        assert_eq!(button.request, None);
    }

    #[test]
    fn duplicate_request_keys_error() {
        assert!(serde_json::from_str::<KeyboardButton>(
            r#"{"text":"hi","request_contact":true,"request_contact":true}"#
        )
        .is_err());
    }

    #[test]
    fn wellformed_request_variants_roundtrip() {
        for json in [
            r#"{"text":"hi","request_contact":true}"#,
            r#"{"text":"hi","request_location":true}"#,
            r#"{"text":"hi","request_chat":{"request_id":1,"chat_is_channel":true}}"#,
            r#"{"text":"hi","request_poll":{"type":"quiz"}}"#,
            r#"{"text":"hi","request_users":{"request_id":1}}"#,
            r#"{"text":"hi","request_managed_bot":{"request_id":1}}"#,
            r#"{"text":"hi","web_app":{"url":"https://example.com/"}}"#,
        ] {
            let expected: serde_json::Value = serde_json::from_str(json).unwrap();
            let button: KeyboardButton = serde_json::from_value(expected.clone()).unwrap();
            assert!(button.request.is_some(), "{json}");
            assert_eq!(serde_json::to_value(&button).unwrap(), expected, "{json}");
        }
    }
    #[test]
    fn typed_requests_preserve_ron_round_trip() {
        for button in [
            KeyboardButton::new("contact").request(ButtonRequest::Contact),
            KeyboardButton::new("poll").request(ButtonRequest::Poll(KeyboardButtonPollType::Quiz)),
            KeyboardButton::new("plain"),
        ] {
            let encoded = ron::to_string(&button).unwrap();
            assert_eq!(ron::from_str::<KeyboardButton>(&encoded).unwrap(), button, "{encoded}");
        }
    }

    #[test]
    fn null_optional_metadata_is_distinct_from_a_null_request() {
        let button: KeyboardButton =
            serde_json::from_str(r#"{"text":"x","style":null,"icon_custom_emoji_id":null}"#)
                .unwrap();
        assert_eq!(button, KeyboardButton::new("x"));
        for json in [
            r#"{"text":"x","style":null,"style":"primary"}"#,
            r#"{"text":"x","request_contact":null}"#,
            r#"{"text":"x","request_poll":null}"#,
        ] {
            assert!(serde_json::from_str::<KeyboardButton>(json).is_err(), "{json}");
        }
    }
}
