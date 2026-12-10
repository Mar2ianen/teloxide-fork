use serde::{Deserialize, Serialize};

use crate::types::{PhotoSize, UserId};

/// This object contains information about a user that was shared with the bot
/// using a [`KeyboardButtonRequestUsers`] button.
///
/// [`KeyboardButtonRequestUsers`]: crate::types::KeyboardButtonRequestUsers
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SharedUser {
    /// Identifier of the shared user
    pub user_id: UserId,

    /// First name of the user, if it was requested by the bot
    pub first_name: Option<String>,

    /// Last name of the user, if it was requested by the bot
    pub last_name: Option<String>,

    /// Username of the user, if it was requested by the bot
    pub username: Option<String>,

    /// Available sizes of the chat photo, if it was requested
    pub photo: Option<Vec<PhotoSize>>,
}

#[cfg(test)]
mod tests {
    use serde_json::{from_str, to_string};

    use super::*;
    use crate::types::{RequestId, UsersShared};

    fn absent() -> SharedUser {
        SharedUser {
            user_id: UserId(42),
            first_name: None,
            last_name: None,
            username: None,
            photo: None,
        }
    }

    /// Optional-field emission policy (#260): absent fields are omitted,
    /// present-but-empty collections are still emitted, and explicit
    /// nulls on input canonicalize to the omitted form on output.
    #[test]
    fn absent_optionals_are_omitted_not_null() {
        assert_eq!(to_string(&absent()).unwrap(), r#"{"user_id":42}"#);
    }

    #[test]
    fn present_optionals_are_emitted_exactly() {
        let present =
            SharedUser { first_name: Some("Anon".into()), photo: Some(Vec::new()), ..absent() };
        assert_eq!(
            to_string(&present).unwrap(),
            r#"{"user_id":42,"first_name":"Anon","photo":[]}"#
        );
    }

    #[test]
    fn explicit_nulls_canonicalize_and_nested_shape_is_omitted() {
        let parsed: SharedUser = from_str(
            r#"{"user_id":42,"first_name":null,"last_name":null,"username":null,"photo":null}"#,
        )
        .unwrap();
        assert_eq!(parsed, absent());

        let nested = UsersShared { request_id: RequestId(1), users: vec![absent()] };
        assert_eq!(to_string(&nested).unwrap(), r#"{"request_id":1,"users":[{"user_id":42}]}"#);
    }
}
