use std::fmt;

use serde::{de, Deserialize, Serialize};

/// This object represents type of a poll, which is allowed to be created and
/// sent when the corresponding button is pressed.
///
/// The Bot API documents `type` as optional: when it is omitted — or carries a
/// value the client does not know — any poll type is allowed. The pinned server
/// resolves both cases to the unrestricted poll button.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[serde(tag = "type")]
pub enum KeyboardButtonPollType {
    /// If `Quiz` is passed, the user will be allowed to create only polls in
    /// the quiz mode.
    Quiz,
    /// If `Regular` is passed, only regular polls will be allowed.
    Regular,
    /// If `Any` is passed, the user will be allowed to create a poll of any
    /// type.
    #[serde(rename = "")]
    Any,
}

impl<'de> Deserialize<'de> for KeyboardButtonPollType {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Field<'a> {
            Text(#[serde(borrow)] std::borrow::Cow<'a, str>),
            Other(de::IgnoredAny),
        }

        fn parse_tag(tag: &str) -> Option<KeyboardButtonPollType> {
            match tag {
                "quiz" => Some(KeyboardButtonPollType::Quiz),
                "regular" => Some(KeyboardButtonPollType::Regular),
                "" => Some(KeyboardButtonPollType::Any),
                _ => None,
            }
        }

        struct PollTypeVisitor;

        impl<'de> de::Visitor<'de> for PollTypeVisitor {
            type Value = KeyboardButtonPollType;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a poll type object")
            }

            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut poll_type = None;
                while let Some(field) = map.next_key()? {
                    if matches!(field, Field::Text(name) if name == "type") {
                        if poll_type.is_some() {
                            return Err(de::Error::duplicate_field("type"));
                        }
                        // The key may be omitted, but an explicit value must be a string.
                        poll_type = Some(map.next_value::<String>()?);
                    } else {
                        map.next_value::<de::IgnoredAny>()?;
                    }
                }
                Ok(poll_type.as_deref().and_then(parse_tag).unwrap_or(Self::Value::Any))
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                // Keep the historical single-tag positional form without
                // extending it to the omitted/unknown object-field cases.
                let tag: String =
                    seq.next_element()?.ok_or_else(|| de::Error::missing_field("type"))?;
                if seq.next_element::<de::IgnoredAny>()?.is_some() {
                    return Err(de::Error::invalid_length(2, &"exactly one poll type tag"));
                }
                parse_tag(&tag)
                    .ok_or_else(|| de::Error::unknown_variant(&tag, &["quiz", "regular", ""]))
            }
        }

        deserializer.deserialize_any(PollTypeVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ButtonRequest, KeyboardButton};

    #[test]
    fn documented_values_decode_to_their_variants() {
        let cases = [
            (r#"{"type":"quiz"}"#, KeyboardButtonPollType::Quiz),
            (r#"{"type":"regular"}"#, KeyboardButtonPollType::Regular),
            (r#"{"type":""}"#, KeyboardButtonPollType::Any),
            (r#"{}"#, KeyboardButtonPollType::Any),
            (r#"{"type":"future_poll_type"}"#, KeyboardButtonPollType::Any),
            (r#"{"type":"quiz","unknown":true}"#, KeyboardButtonPollType::Quiz),
        ];

        for (json, expected) in cases {
            assert_eq!(serde_json::from_str::<KeyboardButtonPollType>(json).unwrap(), expected);
        }
    }

    #[test]
    fn only_a_missing_type_may_replace_a_string() {
        for json in [
            r#"{"type":null}"#,
            r#"{"type":7}"#,
            r#"{"type":"quiz","type":"regular"}"#,
            r#"[]"#,
            r#"[null]"#,
            r#"["quiz",null]"#,
            r#"["future"]"#,
        ] {
            assert!(serde_json::from_str::<KeyboardButtonPollType>(json).is_err(), "{json}");
        }

        for (json, expected) in [
            (r#"["quiz"]"#, KeyboardButtonPollType::Quiz),
            (r#"["regular"]"#, KeyboardButtonPollType::Regular),
            (r#"[""]"#, KeyboardButtonPollType::Any),
        ] {
            assert_eq!(serde_json::from_str::<KeyboardButtonPollType>(json).unwrap(), expected);
        }
    }

    #[test]
    fn existing_ron_encodings_round_trip() {
        for (wire, value) in [
            (r#"(type:"quiz")"#, KeyboardButtonPollType::Quiz),
            (r#"(type:"regular")"#, KeyboardButtonPollType::Regular),
            (r#"(type:"")"#, KeyboardButtonPollType::Any),
        ] {
            assert_eq!(ron::from_str::<KeyboardButtonPollType>(wire).unwrap(), value);
            let map = wire.replace("(type:", r#"{"type":"#).replace(')', "}");
            assert_eq!(ron::from_str::<KeyboardButtonPollType>(&map).unwrap(), value);
            assert_eq!(ron::to_string(&value).unwrap(), wire);
            let named = ron::ser::to_string_pretty(
                &value,
                ron::ser::PrettyConfig::new().struct_names(true),
            )
            .unwrap();
            assert_eq!(ron::from_str::<KeyboardButtonPollType>(&named).unwrap(), value);
        }
    }

    #[test]
    fn serialization_keeps_the_existing_wire_output() {
        assert_eq!(
            serde_json::to_string(&KeyboardButtonPollType::Quiz).unwrap(),
            r#"{"type":"quiz"}"#
        );
        assert_eq!(
            serde_json::to_string(&KeyboardButtonPollType::Regular).unwrap(),
            r#"{"type":"regular"}"#
        );
        assert_eq!(serde_json::to_string(&KeyboardButtonPollType::Any).unwrap(), r#"{"type":""}"#);
    }

    #[test]
    fn nested_keyboard_buttons_decode_omitted_and_unknown_poll_types() {
        for (json, expected) in [
            (r#"{"text":"Poll","request_poll":{}}"#, KeyboardButtonPollType::Any),
            (r#"{"text":"Quiz","request_poll":{"type":"quiz"}}"#, KeyboardButtonPollType::Quiz),
            (
                r#"{"text":"Regular","request_poll":{"type":"regular"}}"#,
                KeyboardButtonPollType::Regular,
            ),
            (r#"{"text":"Future","request_poll":{"type":"future"}}"#, KeyboardButtonPollType::Any),
        ] {
            let button: KeyboardButton = serde_json::from_str(json).unwrap();
            assert_eq!(button.request, Some(Box::new(ButtonRequest::Poll(expected))), "{json}");
        }
    }
}
