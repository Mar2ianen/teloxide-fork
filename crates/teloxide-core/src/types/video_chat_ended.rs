use serde::{Deserialize, Serialize};

use crate::types::Seconds;

/// This object represents a service message about a video chat ended in the
/// chat.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct VideoChatEnded {
    /// Video chat duration in seconds.
    duration: Seconds,
}

impl VideoChatEnded {
    /// Returns the video chat duration in seconds.
    pub const fn duration(&self) -> Seconds {
        self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_is_exposed_and_wire_format_is_unchanged() {
        for seconds in [0, 3600] {
            let wire = format!(r#"{{"duration":{seconds}}}"#);
            let ended: VideoChatEnded = serde_json::from_str(&wire).unwrap();
            assert_eq!(serde_json::to_string(&ended).unwrap(), wire);
            assert_eq!(ended.duration().seconds(), seconds);
        }
    }
}
