use serde::{Deserialize, Serialize};

use crate::types::{RequestId, User, UserId};

/// This object contains information about the bot that was created to be
/// managed by the current bot.
///
/// [The official docs](https://core.telegram.org/bots/api#managedbotcreated).
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ManagedBotCreated {
    pub bot: User,
}

/// This object contains information about creation, token update, or owner
/// update of a bot managed by the current bot.
///
/// [The official docs](https://core.telegram.org/bots/api#managedbotupdated).
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ManagedBotUpdated {
    pub user: User,
    pub bot: User,
}

/// This object describes the access settings of a bot.
///
/// [The official docs](https://core.telegram.org/bots/api#botaccesssettings).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BotAccessSettings {
    pub is_access_restricted: bool,
    pub added_users: Option<Vec<User>>,
}

/// Parameters for the creation of a managed bot from a keyboard button.
///
/// [The official docs](https://core.telegram.org/bots/api#keyboardbuttonrequestmanagedbot).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct KeyboardButtonRequestManagedBot {
    pub request_id: RequestId,
    pub suggested_name: Option<String>,
    /// Suggested username. Premium owners may assign secondary usernames ending
    /// in `agent`, `ai`, `app`, `game` or `gay` to up to two owned bots.
    pub suggested_username: Option<String>,
}

/// Prepared keyboard button that can be used by a Mini App user.
///
/// [The official docs](https://core.telegram.org/bots/api#preparedkeyboardbutton).
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PreparedKeyboardButton {
    pub id: String,
}

/// Describes an inline message sent by a guest bot.
///
/// [The official docs](https://core.telegram.org/bots/api#sentguestmessage).
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SentGuestMessage {
    pub inline_message_id: String,
}

/// Audios displayed on a user's profile.
///
/// [The official docs](https://core.telegram.org/bots/api#userprofileaudios).
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct UserProfileAudios {
    pub total_count: u32,
    pub audios: Vec<crate::types::Audio>,
}

/// Rating of a user based on Telegram Star spending.
///
/// [The official docs](https://core.telegram.org/bots/api#userrating).
///
/// ```compile_fail,E0308
/// use teloxide_core::types::UserRating;
/// fn old(value: UserRating) -> (u32, u32, Option<u32>) {
///     (value.rating, value.current_level_rating, value.next_level_rating)
/// }
/// ```
/// ```
/// use teloxide_core::types::UserRating;
/// fn migrate(a: u32, b: u32, c: Option<u32>) -> UserRating {
///     UserRating {
///         level: 0,
///         rating: i64::from(a),
///         current_level_rating: i64::from(b),
///         next_level_rating: c.map(i64::from),
///     }
/// }
/// ```
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct UserRating {
    pub level: i32,
    /// Total rating. TDLib declares the rating fields as signed int53,
    /// so they are stored as `i64` (see #365); values are not validated
    /// against any narrower server range on decode.
    pub rating: i64,
    pub current_level_rating: i64,
    pub next_level_rating: Option<i64>,
}

/// Service message about the chat owner leaving the chat.
///
/// [The official docs](https://core.telegram.org/bots/api#chatownerleft).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChatOwnerLeft {
    pub new_owner: Option<User>,
}

/// Service message about an ownership change in the chat.
///
/// [The official docs](https://core.telegram.org/bots/api#chatownerchanged).
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChatOwnerChanged {
    pub new_owner: User,
}

pub type AddedUserId = UserId;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_bot_request_id_uses_newtype_without_changing_json() {
        let request = KeyboardButtonRequestManagedBot {
            request_id: RequestId(42),
            suggested_name: None,
            suggested_username: None,
        };
        let json = serde_json::to_value(request).unwrap();
        assert_eq!(json["request_id"], 42);
    }
    #[test]
    fn user_rating_covers_signed_int53_domain() {
        // TDLib declares the rating fields as signed int53: negative
        // values and values above u32::MAX must decode and re-serialize
        // exactly. `next_level_rating` omission (max level) stays absent.
        let rating: UserRating = serde_json::from_value(serde_json::json!({
            "level": -1,
            "rating": -5,
            "current_level_rating": (1_i64 << 32) + 7,
            "next_level_rating": (1_i64 << 52) - 1
        }))
        .unwrap();
        assert_eq!(rating.level, -1);
        assert_eq!(rating.rating, -5);
        assert_eq!(rating.current_level_rating, (1_i64 << 32) + 7);
        assert_eq!(rating.next_level_rating, Some((1_i64 << 52) - 1));
        assert_eq!(
            serde_json::to_value(&rating).unwrap(),
            serde_json::json!({
                "level": -1,
                "rating": -5,
                "current_level_rating": (1_i64 << 32) + 7,
                "next_level_rating": (1_i64 << 52) - 1
            })
        );

        let max_level: UserRating = serde_json::from_value(serde_json::json!({
            "level": 10,
            "rating": 0,
            "current_level_rating": i64::from(u32::MAX)
        }))
        .unwrap();
        assert_eq!(max_level.next_level_rating, None);
        let encoded = serde_json::to_value(&max_level).unwrap();
        assert!(encoded.get("next_level_rating").is_none(), "{encoded}");
    }

    #[test]
    fn user_rating_wide_values_decode_in_chat_full_info() {
        use crate::types::{ChatFullInfo, ChatFullInfoKind};

        let chat: ChatFullInfo = serde_json::from_value(serde_json::json!({
            "id": 7,
            "type": "private",
            "first_name": "Chat",
            "max_reaction_count": 0,
            "accepted_gift_types": {
                "unlimited_gifts": true, "limited_gifts": true,
                "unique_gifts": true, "premium_subscription": true
            },
            "rating": {
                "level": 3,
                "rating": (1_i64 << 40) + 1,
                "current_level_rating": 2
            }
        }))
        .unwrap();
        let ChatFullInfoKind::Private(private) = &chat.kind else { panic!("private chat") };
        assert_eq!(private.rating.as_ref().unwrap().rating, (1_i64 << 40) + 1);
    }
}
