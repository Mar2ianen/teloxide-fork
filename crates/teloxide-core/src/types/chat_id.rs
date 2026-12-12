use serde::{Deserialize, Serialize};

use crate::types::UserId;

/// Identifier of a chat.
///
/// Note that "a chat" here means any of group, supergroup, channel or user PM.
#[derive(Clone, Copy)]
#[derive(Debug, derive_more::Display)]
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ChatId(pub i64);

/// Bare chat id as represented in MTProto API.
///
/// In MTProto API peer ids can have different types, for example `User(1)` and
/// `Group(1)` are different chats. For bot API these peer ids are encoded in
/// such a way that they can be stored in a simple integer (ie bot API chat ids
/// have the type encoded in them). This type exposes the "bare" "peer id" of a
/// chat.
///
/// `BareChatId` can be created by [`ChatId::to_bare`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum BareChatId {
    User(UserId),
    Group(u64),
    /// Note: supergroups are considered channels.
    Channel(u64),
}

impl ChatId {
    /// Returns `true` if this is an id of a user.
    #[must_use]
    pub fn is_user(self) -> bool {
        matches!(self.to_bare(), BareChatId::User(_))
    }

    /// Returns `true` if this is an id of a group.
    ///
    /// Note: supergroup is **not** considered a group.
    #[must_use]
    pub fn is_group(self) -> bool {
        matches!(self.to_bare(), BareChatId::Group(_))
    }

    /// Returns `true` if this is an id of a channel.
    #[must_use]
    pub fn is_channel_or_supergroup(self) -> bool {
        matches!(self.to_bare(), BareChatId::Channel(_))
    }

    /// Returns user id, if this is an id of a user.
    #[must_use]
    pub fn as_user(self) -> Option<UserId> {
        match self.to_bare() {
            BareChatId::User(u) => Some(u),
            BareChatId::Group(_) | BareChatId::Channel(_) => None,
        }
    }

    /// Converts this id to "bare" MTProto peer id.
    ///
    /// See [`BareChatId`] for more.
    pub(crate) fn to_bare(self) -> BareChatId {
        use BareChatId::*;

        match self.0 {
            id @ MIN_MARKED_CHAT_ID..=MAX_MARKED_CHAT_ID => Group(-id as _),
            id @ MIN_MARKED_CHANNEL_ID..=MAX_MARKED_CHANNEL_ID => {
                Channel((MAX_MARKED_CHANNEL_ID - id) as _)
            }
            id @ MIN_USER_ID..=MAX_USER_ID => User(UserId(id as _)),
            // Preserve forward compatibility if Telegram extends the currently known ID ranges.
            id if id > MAX_USER_ID => User(UserId(id as _)),
            id => Channel(MAX_MARKED_CHANNEL_ID.saturating_sub(id) as _),
        }
    }
}

impl From<UserId> for ChatId {
    /// Converts a user id to the corresponding user chat id.
    ///
    /// Ids above `i64::MAX` saturate to `ChatId(i64::MAX)` instead of
    /// wrapping to negative values (which would reclassify the user
    /// as a group/channel): the saturated value still classifies as
    /// a user, but it no longer round-trips to the original id
    /// (`as_user` yields `UserId(i64::MAX as u64)`) and compares equal
    /// to that legitimate user — Telegram user ids above `i64::MAX`
    /// are not representable as `ChatId` (#542).
    fn from(UserId(id): UserId) -> Self {
        Self(i64::try_from(id).unwrap_or(i64::MAX))
    }
}

impl PartialEq<UserId> for ChatId {
    fn eq(&self, other: &UserId) -> bool {
        // Compare through `as_user` rather than the saturating
        // `From` conversion, so a saturated extreme id never
        // compares equal to the user it saturated from (#542).
        self.as_user() == Some(*other)
    }
}

impl BareChatId {
    /// Converts bare chat id back to normal bot API [`ChatId`].
    #[allow(unused)]
    pub(crate) fn to_bot_api(self) -> ChatId {
        use BareChatId::*;

        match self {
            // Saturating like `ChatId::from(UserId)` (#542): bare ids
            // derived from real `ChatId`s are far below these bounds;
            // saturation only guards hand-constructed extremes.
            User(UserId(id)) => ChatId(i64::try_from(id).unwrap_or(i64::MAX)),
            Group(id) => ChatId(-i64::try_from(id).unwrap_or(i64::MAX)),
            Channel(id) => {
                ChatId(MAX_MARKED_CHANNEL_ID.saturating_sub(i64::try_from(id).unwrap_or(i64::MAX)))
            }
        }
    }
}

// https://github.com/mtcute/mtcute/blob/6933ecc3f82dd2e9100f52b0afec128af564713b/packages/core/src/utils/peer-utils.ts#L4
const MIN_MARKED_CHANNEL_ID: i64 = -1997852516352;
const MAX_MARKED_CHANNEL_ID: i64 = -1000000000000;
const MIN_MARKED_CHAT_ID: i64 = MAX_MARKED_CHANNEL_ID + 1;
const MAX_MARKED_CHAT_ID: i64 = MIN_USER_ID - 1;
pub(crate) const MIN_USER_ID: i64 = 0;
pub(crate) const MAX_USER_ID: i64 = (1 << 40) - 1;

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use crate::types::{BareChatId, ChatId, UserId};

    /// Test that `ChatId` is serialized as the underlying integer
    #[test]
    fn deser() {
        let chat_id = S { chat_id: ChatId(0xAA) };
        let json = r#"{"chat_id":170}"#;

        #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
        struct S {
            chat_id: ChatId,
        }

        assert_eq!(serde_json::to_string(&chat_id).unwrap(), json);
        assert_eq!(chat_id, serde_json::from_str(json).unwrap());
    }

    #[test]
    fn chonky_user_id_to_bare() {
        assert!(matches!(ChatId(5298363099).to_bare(), BareChatId::User(UserId(5298363099))));
    }

    #[test]
    fn to_bare_to_bot_api_identity() {
        fn assert_identity(x: u64) {
            use BareChatId::*;

            assert_eq!(User(UserId(x)), User(UserId(x)).to_bot_api().to_bare());
            assert_eq!(Group(x), Group(x).to_bot_api().to_bare());
            assert_eq!(Channel(x), Channel(x).to_bot_api().to_bare());
        }

        // Somewhat random numbers
        let ids =
            [1, 4, 17, 34, 51, 777000, 1000000, 617136926, 1666111087, 1 << 20, (1 << 35) | 123456];

        // rust 2021 when :(
        ids.iter().copied().for_each(assert_identity);
    }

    #[test]
    fn extended_ranges_are_classified_without_panicking() {
        let future_user = ChatId(super::MAX_USER_ID + 1);
        assert!(future_user.is_user());
        assert_eq!(future_user.as_user(), Some(UserId((super::MAX_USER_ID + 1) as u64)));

        let future_channel = ChatId(i64::MIN);
        assert!(future_channel.is_channel_or_supergroup());
        assert!(!future_channel.is_user());
        assert!(!future_channel.is_group());
    }

    #[test]
    fn display() {
        assert_eq!(ChatId(1).to_string(), "1");
    }

    #[test]
    fn user_id_conversion_at_i64_boundary() {
        // Representable ids round-trip exactly (#542).
        for id in [0u64, 7, (super::MAX_USER_ID as u64) + 1, i64::MAX as u64] {
            let chat = ChatId::from(UserId(id));
            assert_eq!(chat.as_user(), Some(UserId(id)), "round-trip {id}");
            assert!(chat.is_user());
        }
        // Ids above i64::MAX saturate instead of wrapping negative
        // (which reclassified the user as Group(1)).
        for id in [(i64::MAX as u64) + 1, u64::MAX] {
            let chat = ChatId::from(UserId(id));
            assert_eq!(chat, ChatId(i64::MAX), "saturates for {id}");
            assert!(chat.is_user(), "saturated id stays a user for {id}");
            assert!(!chat.is_group());
            assert_eq!(chat.as_user(), Some(UserId(i64::MAX as u64)));
            assert_ne!(chat, UserId(id), "saturated chat must not equal the source user");
        }
        assert_ne!(ChatId::from(UserId(u64::MAX)), UserId(u64::MAX));
        assert_eq!(ChatId::from(UserId(u64::MAX)), ChatId(i64::MAX));
    }

    #[test]
    fn user_id_eq() {
        assert_eq!(ChatId(12), UserId(12));
        assert_eq!(ChatId(4652762), UserId(4652762));
        assert_ne!(ChatId(17), UserId(42));

        // The user id is not well formed, so even though `-1 == max` is true,
        // we don't want user id to match
        assert_eq!(-1i64, u64::MAX as i64);
        assert_ne!(ChatId(-1), UserId(u64::MAX));
    }

    // Regression tests from mutant testing (cargo-mutants on this file):
    // `is_group -> false` and `is_channel_or_supergroup -> true` survived the
    // previous suite because the positive classification cases and the
    // `as_user() -> None` branches were never asserted.
    #[test]
    fn group_ids_are_classified_as_group() {
        // Group range: MIN_MARKED_CHAT_ID..=MAX_MARKED_CHAT_ID (i.e.
        // -999_999_999_999..=-1).
        for id in [-1, -42, -999_999_999_999] {
            let chat = ChatId(id);
            assert!(chat.is_group(), "{id} must be a group");
            assert!(!chat.is_user(), "{id} must not be a user");
            assert!(!chat.is_channel_or_supergroup(), "{id} must not be a channel");
            assert_eq!(chat.as_user(), None, "{id} must have no user id");
        }
    }

    #[test]
    fn channel_ids_are_classified_as_channel() {
        // Marked channel range: MIN_MARKED_CHANNEL_ID..=MAX_MARKED_CHANNEL_ID.
        for id in [-1_000_000_000_000, -1_997_852_516_352] {
            let chat = ChatId(id);
            assert!(chat.is_channel_or_supergroup(), "{id} must be a channel");
            assert!(!chat.is_group(), "{id} must not be a group");
            assert!(!chat.is_user(), "{id} must not be a user");
            assert_eq!(chat.as_user(), None, "{id} must have no user id");
        }
    }

    #[test]
    fn max_user_id_boundary_is_a_user() {
        // `to_bare` has an explicit inclusive range arm
        // `MIN_USER_ID..=MAX_USER_ID => User` (chat_id.rs:74) before the
        // forward-compat guard `id > MAX_USER_ID` (:76), so MAX_USER_ID
        // itself is a user. (This also makes the `>` -> `>=` mutant on :76
        // an equivalent mutant — the range arm fires first.)
        let at_max = ChatId(super::MAX_USER_ID);
        assert!(at_max.is_user());
        assert!(!at_max.is_group());
        assert!(!at_max.is_channel_or_supergroup());
        assert_eq!(at_max.as_user(), Some(UserId(super::MAX_USER_ID as u64)));

        let above_max = ChatId(super::MAX_USER_ID + 1);
        assert!(above_max.is_user());
        assert!(!above_max.is_group());
        assert!(!above_max.is_channel_or_supergroup());
    }

    #[test]
    fn bare_roundtrip_preserves_classification() {
        // Kills arithmetic mutants in `to_bot_api` (- -> /, - -> +): the
        // roundtrip must be the identity on classification and raw id for
        // representative ids of every class, not only `< 2^40`.
        for id in [5298363099, -1, -999_999_999_999, -1_000_000_000_000, -1_997_852_516_352] {
            let chat = ChatId(id);
            assert_eq!(chat.to_bare().to_bot_api(), chat, "{id} must roundtrip");
        }
    }
}
