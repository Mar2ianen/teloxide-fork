use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The type of a Telegram poll.
///
/// Add an explicit fallback when migrating an exhaustive match:
///
/// ```compile_fail,E0004
/// use teloxide_core::types::PollType;
/// fn old(kind: PollType) -> bool {
///     match kind { PollType::Quiz => true, PollType::Regular => false }
/// }
/// ```
/// ```
/// use teloxide_core::types::PollType;
/// fn migrated(kind: PollType) -> Option<bool> {
///     match kind {
///         PollType::Quiz => Some(true),
///         PollType::Regular => Some(false),
///         PollType::Unknown(_) => None,
///     }
/// }
/// ```
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "String"))]
pub enum PollType {
    Quiz,
    Regular,
    /// A poll type introduced by a newer Telegram Bot API version.
    ///
    /// Forward-compatibility fallback (#531): the original tag is
    /// preserved and re-serialized verbatim instead of failing the
    /// enclosing `Poll`/`Message` deserialization.
    Unknown(String),
}

impl Serialize for PollType {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let tag = match self {
            PollType::Quiz => "quiz",
            PollType::Regular => "regular",
            PollType::Unknown(tag) => tag,
        };
        serializer.serialize_str(tag)
    }
}

impl<'de> Deserialize<'de> for PollType {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let tag = String::deserialize(deserializer)?;
        Ok(match tag.as_str() {
            "quiz" => PollType::Quiz,
            "regular" => PollType::Regular,
            _ => PollType::Unknown(tag),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Message, Poll};

    #[test]
    fn known_tags_roundtrip() {
        for (value, expected) in [("quiz", PollType::Quiz), ("regular", PollType::Regular)] {
            let decoded: PollType = serde_json::from_str(&format!("\"{value}\"")).unwrap();
            assert_eq!(decoded, expected);
            assert_eq!(serde_json::to_string(&decoded).unwrap(), format!("\"{value}\""));
        }
    }

    #[test]
    fn unknown_tag_is_preserved() {
        let decoded: PollType = serde_json::from_str("\"future_poll_type\"").unwrap();
        assert_eq!(decoded, PollType::Unknown("future_poll_type".to_owned()));
        assert_eq!(serde_json::to_string(&decoded).unwrap(), "\"future_poll_type\"");
    }

    fn poll_json(poll_type: &str) -> String {
        format!(
            r#"{{"id":"p1","question":"Q?","options":[{{"text":"a","voter_count":0,"persistent_id":"1"}}],
            "is_closed":false,"total_voter_count":0,"is_anonymous":true,
            "type":"{poll_type}","allows_multiple_answers":false}}"#
        )
    }

    #[test]
    fn poll_with_future_type_decodes() {
        let poll: Poll = serde_json::from_str(&poll_json("future_poll_type")).unwrap();
        assert_eq!(poll.poll_type, PollType::Unknown("future_poll_type".to_owned()));
        let quiz: Poll = serde_json::from_str(&poll_json("quiz")).unwrap();
        assert_eq!(quiz.poll_type, PollType::Quiz);
    }

    #[test]
    fn message_with_future_poll_type_decodes() {
        let message_json = format!(
            r#"{{"message_id":1,"from":{{"id":123,"is_bot":true,"first_name":"Bot"}},
            "chat":{{"id":7,"type":"private","first_name":"A"}},"date":0,"poll":{}}}"#,
            poll_json("future_poll_type")
        );
        let message: Message = serde_json::from_str(&message_json).unwrap();
        let poll = message.poll().expect("poll payload");
        assert_eq!(poll.poll_type, PollType::Unknown("future_poll_type".to_owned()));
    }

    #[test]
    fn non_string_tag_is_rejected() {
        assert!(serde_json::from_str::<PollType>("5").is_err());
        assert!(serde_json::from_str::<PollType>("{}").is_err());
        assert!(serde_json::from_str::<PollType>("null").is_err());
    }
}

#[test]
fn old_ron_variant_requires_string_migration() {
    assert!(ron::from_str::<PollType>("quiz").is_err());
    assert_eq!(ron::from_str::<PollType>(r#""quiz""#).unwrap(), PollType::Quiz);
    let unknown = PollType::Unknown("future_poll".into());
    let saved = ron::to_string(&unknown).unwrap();
    assert_eq!(saved, r#""future_poll""#);
    assert_eq!(ron::from_str::<PollType>(&saved).unwrap(), unknown);
}
