use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum PollType {
    Quiz,
    Regular,
}

/// Poll type reported by Telegram. Unlike outgoing [`PollType`], this
/// retains unfamiliar wire tags without dropping the surrounding poll.
///
/// An assignment that previously assumed the outgoing type no longer compiles:
///
/// ```compile_fail,E0308
/// use teloxide_core::types::{Poll, PollType};
/// fn old(poll: Poll) -> PollType { poll.poll_type }
/// ```
///
/// Explicitly handle unknown tags before reusing a type in an outgoing request:
///
/// ```
/// use teloxide_core::types::{Poll, PollType};
/// fn known_for_send(poll: &Poll) -> Option<PollType> {
///     poll.poll_type.known()
/// }
/// ```
///
/// ```compile_fail,E0308
/// use teloxide_core::{payloads::{SendPoll, SendPollSetters}, types::ReportedPollType};
/// fn cannot_send_reported(poll: SendPoll, reported: ReportedPollType) {
///     let _ = poll.type_(reported);
/// }
/// ```
#[derive(Clone, Debug, Eq, Hash, PartialEq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "String"))]
#[serde(from = "String")]
pub enum ReportedPollType {
    Quiz,
    Regular,
    /// An unfamiliar tag, kept verbatim for storage and inspection.
    Unknown(String),
}

impl ReportedPollType {
    /// Returns the Bot API tag.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Quiz => "quiz",
            Self::Regular => "regular",
            Self::Unknown(tag) => tag,
        }
    }

    /// Converts only recognized tags into the closed outgoing type.
    pub fn known(&self) -> Option<PollType> {
        match self {
            Self::Quiz => Some(PollType::Quiz),
            Self::Regular => Some(PollType::Regular),
            Self::Unknown(_) => None,
        }
    }
}

impl From<String> for ReportedPollType {
    fn from(tag: String) -> Self {
        match tag.as_str() {
            "quiz" => Self::Quiz,
            "regular" => Self::Regular,
            _ => Self::Unknown(tag),
        }
    }
}

impl From<PollType> for ReportedPollType {
    fn from(kind: PollType) -> Self {
        match kind {
            PollType::Quiz => Self::Quiz,
            PollType::Regular => Self::Regular,
        }
    }
}

impl Serialize for ReportedPollType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}
