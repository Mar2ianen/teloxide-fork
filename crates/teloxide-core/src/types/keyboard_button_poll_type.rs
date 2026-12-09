use serde::{Deserialize, Serialize};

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
        struct RawRequestPoll {
            #[serde(rename = "type")]
            poll_type: Option<String>,
        }

        let RawRequestPoll { poll_type } = RawRequestPoll::deserialize(deserializer)?;
        Ok(match poll_type.as_deref() {
            Some("quiz") => Self::Quiz,
            Some("regular") => Self::Regular,
            _ => Self::Any,
        })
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
            assert_eq!(button.request, Some(ButtonRequest::Poll(expected)), "{json}");
        }
    }
}
