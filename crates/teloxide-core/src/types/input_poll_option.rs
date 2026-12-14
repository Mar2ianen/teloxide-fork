use serde::{de, Deserialize, Serialize};

use crate::types::{InputPollOptionMedia, MessageEntity, ParseMode};

/// This object contains information about one answer option in a poll to send.
///
/// [The official docs](https://core.telegram.org/bots/api#inputpolloption).
#[derive(Clone, Debug)]
#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InputPollOption {
    /// Option text, 1-100 characters.
    pub text: String,

    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub formatting: Option<InputPollOptionFormatting>,

    /// Media added to the poll option.
    ///
    /// **Send-only**: serializing a constructed option produces the
    /// `media` key, but this crate's `Deserialize` implementation for
    /// `InputPollOption` rejects any `media` key — file-based media
    /// (`InputFile`) cannot be reconstructed from JSON. Received poll
    /// options deserialize as [`PollOption`](crate::types::PollOption),
    /// not as this send-side input type (#547).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<InputPollOptionMedia>,
}

impl<'de> Deserialize<'de> for InputPollOption {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        // Manual visitor (audit hunt S02), mirroring KeyboardButton:
        // a flattened Option enum would silently drop duplicate or
        // malformed formatting keys (first key wins; malformed
        // entities degrade the whole formatting to None).
        struct InputPollOptionVisitor;

        impl<'de> de::Visitor<'de> for InputPollOptionVisitor {
            type Value = InputPollOption;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an input poll option object")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let mut text: Option<String> = None;
                let mut formatting: Option<InputPollOptionFormatting> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "text" => {
                            if text.is_some() {
                                return Err(de::Error::duplicate_field("text"));
                            }
                            text = Some(map.next_value()?);
                        }
                        "text_parse_mode" => {
                            if formatting.is_some() {
                                return Err(de::Error::custom(
                                    "text_parse_mode and text_entities are mutually exclusive and \
                                     may not be repeated",
                                ));
                            }
                            if let Some(mode) = map.next_value::<Option<ParseMode>>()? {
                                formatting = Some(InputPollOptionFormatting::TextParseMode(mode));
                            }
                        }
                        "text_entities" => {
                            if formatting.is_some() {
                                return Err(de::Error::custom(
                                    "text_parse_mode and text_entities are mutually exclusive and \
                                     may not be repeated",
                                ));
                            }
                            if let Some(entities) =
                                map.next_value::<Option<Vec<MessageEntity>>>()?
                            {
                                formatting =
                                    Some(InputPollOptionFormatting::TextEntities(entities));
                            }
                        }
                        "media" => {
                            let _ = map.next_value::<de::IgnoredAny>()?;
                            return Err(de::Error::custom(
                                "deserializing InputPollOption media is not supported",
                            ));
                        }
                        _ => {
                            let _ = map.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }
                let text = text.ok_or_else(|| de::Error::missing_field("text"))?;
                Ok(InputPollOption { text, formatting, media: None })
            }
        }

        deserializer.deserialize_map(InputPollOptionVisitor)
    }
}

#[derive(Clone, Debug)]
#[derive(PartialEq, Eq, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum InputPollOptionFormatting {
    /// Mode for parsing entities in the text. See [formatting options] for more
    /// details. Currently, only custom emoji entities are allowed.
    ///
    /// [formatting options]: https://core.telegram.org/bots/api#formatting-options
    TextParseMode(ParseMode),

    /// A JSON-serialized list of special entities that appear in the poll
    /// option text. It can be specified instead of _text\_parse\_mode_.
    TextEntities(Vec<MessageEntity>),
}

impl InputPollOption {
    pub fn new<S>(text: S) -> Self
    where
        S: Into<String>,
    {
        Self { text: text.into(), formatting: None, media: None }
    }

    pub fn text_parse_mode(self, text_parse_mode: ParseMode) -> Self {
        Self { formatting: Some(InputPollOptionFormatting::TextParseMode(text_parse_mode)), ..self }
    }

    pub fn text_entities(self, text_entities: Vec<MessageEntity>) -> Self {
        Self { formatting: Some(InputPollOptionFormatting::TextEntities(text_entities)), ..self }
    }

    /// Attaches media to the poll option (send-side only; see the
    /// `media` field docs — deserialization rejects `media`).
    pub fn media(mut self, media: InputPollOptionMedia) -> Self {
        self.media = Some(media);
        self
    }
}

impl From<String> for InputPollOption {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for InputPollOption {
    fn from(value: &str) -> Self {
        Self::new(value.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{CustomEmojiId, MessageEntityKind};

    use super::*;

    #[test]
    fn duplicate_and_conflicting_formatting_keys_are_rejected() {
        // Audit hunt S02: flattened Option silently dropped duplicate
        // formatting keys and malformed entities (formatting=None).
        for payload in [
            // duplicate text_entities key (bold kept, italic silently dropped before)
            r#"{"text":"Yay","text_entities":[{"type":"bold","offset":0,"length":1}],"text_entities":[{"type":"italic","offset":0,"length":1}]}"#,
            // both formatting keys present
            r#"{"text":"Yay","text_parse_mode":"MarkdownV2","text_entities":[]}"#,
            // duplicate field inside an entity
            r#"{"text":"Yay","text_entities":[{"type":"bold","offset":0,"offset":1,"length":1}]}"#,
        ] {
            let err = serde_json::from_str::<InputPollOption>(payload)
                .expect_err(&format!("payload must fail: {payload}"));
            assert!(
                err.to_string().contains("duplicate")
                    || err.to_string().contains("mutually exclusive"),
                "{payload}: {err}"
            );
        }
        // Valid single formatting still decodes.
        let option: InputPollOption =
            serde_json::from_str(r#"{"text":"Yay","text_parse_mode":"MarkdownV2"}"#).unwrap();
        assert!(matches!(
            option.formatting,
            Some(InputPollOptionFormatting::TextParseMode(ParseMode::MarkdownV2))
        ));
    }

    #[test]
    fn deserialize_without_media() {
        let option: InputPollOption = serde_json::from_str(r#"{"text":"Yay"}"#).unwrap();

        assert_eq!(option.text, "Yay");
        assert!(option.formatting.is_none());
        assert!(option.media.is_none());
    }

    #[test]
    fn deserialize_with_media_fails() {
        let error =
            serde_json::from_str::<InputPollOption>(r#"{"text":"Yay","media":{}}"#).unwrap_err();

        assert!(error.to_string().contains("deserializing InputPollOption media is not supported"));
    }

    #[test]
    fn builder_media_serializes_but_deserialization_rejects() {
        // Pinned contract (#547): builder-produced JSON containing
        // `media` is rejected on read (send-only field; file-based
        // media cannot be reconstructed), with a clear diagnostic.
        use crate::types::InputMediaLink;

        let option =
            InputPollOption::new("Yay").media(InputPollOptionMedia::Link(InputMediaLink {
                url: "https://example.com".to_owned(),
            }));
        let json = serde_json::to_string(&option).unwrap();
        assert!(json.contains("\"media\":"), "{json}");

        let error = serde_json::from_str::<InputPollOption>(&json).unwrap_err();
        assert!(
            error.to_string().contains("deserializing InputPollOption media is not supported"),
            "{error}"
        );
    }

    #[test]
    fn serialize_text_parse_mode() {
        let expected = r#"{"text":"Yay","text_parse_mode":"MarkdownV2"}"#;
        let actual = serde_json::to_string(
            &InputPollOption::new("Yay").text_parse_mode(ParseMode::MarkdownV2),
        )
        .unwrap();

        assert_eq!(expected, actual);
    }

    #[test]
    fn serialize_text_entities() {
        let expected = r#"{"text":"Yay🐧","text_entities":[{"type":"custom_emoji","custom_emoji_id":"5852631516261125005","offset":3,"length":2}]}"#;
        let actual = serde_json::to_string(&InputPollOption::new("Yay🐧").text_entities(vec![
            MessageEntity::new(
                MessageEntityKind::CustomEmoji {
                    custom_emoji_id: CustomEmojiId("5852631516261125005".to_owned()),
                },
                3,
                2,
            ),
        ]))
        .unwrap();

        assert_eq!(expected, actual);
    }
}
