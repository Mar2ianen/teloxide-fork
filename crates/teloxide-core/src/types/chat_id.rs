use serde::{Deserialize, Serialize};

use crate::types::UserId;

/// Identifier of a chat.
///
/// Note that "a chat" here means any of group, supergroup, channel or user PM.
///
/// Degenerate value: `ChatId(0)` is unclassified, mirroring TDLib's
/// `DialogId(0)` `None` type (aligned in #176): the `is_*` predicates
/// return `false` and [`ChatId::as_user`] returns `None` for it, even
/// though the value still deserializes and round-trips as `0`. Downstream
/// code that used `ChatId(0)` as a sentinel for "no user" keeps working
/// under the new classification; code that relied on
/// `ChatId(0).is_user() == true` must be updated.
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
    ///
    /// `ChatId(0)` returns `false` (TDLib `None` alignment, #176).
    #[must_use]
    pub fn is_user(self) -> bool {
        self.0 != 0 && matches!(self.to_bare(), BareChatId::User(_))
    }

    /// Returns `true` if this is an id of a group.
    ///
    /// Note: supergroup is **not** considered a group.
    #[must_use]
    pub fn is_group(self) -> bool {
        self.0 != 0 && matches!(self.to_bare(), BareChatId::Group(_))
    }

    /// Returns `true` if this is an id of a channel.
    #[must_use]
    pub fn is_channel_or_supergroup(self) -> bool {
        self.0 != 0 && matches!(self.to_bare(), BareChatId::Channel(_))
    }

    /// Returns user id, if this is an id of a user.
    ///
    /// Returns `None` for `ChatId(0)` (TDLib `None` alignment, #176).
    #[must_use]
    pub fn as_user(self) -> Option<UserId> {
        if self.0 == 0 {
            return None;
        }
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
            id => Channel((MAX_MARKED_CHANNEL_ID - id) as _),
        }
    }
}

/// A user identifier cannot be represented as a signed chat identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("user identifier {0} does not fit in a chat identifier")]
pub struct UserIdOutOfChatRange(pub UserId);

impl TryFrom<UserId> for ChatId {
    type Error = UserIdOutOfChatRange;

    /// Convert without changing the user identifier. Values above `i64::MAX`
    /// cannot be represented; this conversion does not validate membership in
    /// Telegram's currently assigned ID range.
    ///
    /// ```compile_fail,E0277
    /// use teloxide_core::types::{ChatId, UserId};
    /// let _: ChatId = UserId(42).into();
    /// ```
    ///
    /// ```
    /// use teloxide_core::types::{ChatId, UserId, UserIdOutOfChatRange};
    /// # fn main() -> Result<(), UserIdOutOfChatRange> {
    /// let chat = ChatId::try_from(UserId(42))?;
    /// assert_eq!(chat.as_user(), Some(UserId(42)));
    /// # Ok(()) }
    /// ```
    fn try_from(user: UserId) -> Result<Self, Self::Error> {
        i64::try_from(user.0).map(Self).map_err(|_| UserIdOutOfChatRange(user))
    }
}

impl PartialEq<UserId> for ChatId {
    fn eq(&self, other: &UserId) -> bool {
        self.as_user() == Some(*other)
    }
}

#[cfg(test)]
impl BareChatId {
    fn to_bot_api(self) -> Option<ChatId> {
        use BareChatId::*;

        match self {
            User(user) => ChatId::try_from(user).ok(),
            Group(id) => i64::try_from(id).ok()?.checked_neg().map(ChatId),
            Channel(id) => MAX_MARKED_CHANNEL_ID.checked_sub(i64::try_from(id).ok()?).map(ChatId),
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

            assert_eq!(User(UserId(x)), User(UserId(x)).to_bot_api().unwrap().to_bare());
            assert_eq!(Group(x), Group(x).to_bot_api().unwrap().to_bare());
            assert_eq!(Channel(x), Channel(x).to_bot_api().unwrap().to_bare());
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
    fn zero_chat_id_aligns_with_tdlib_none() {
        // #176 contract decision (maintainer-approved alignment): pinned
        // TDLib DialogId(0) is the None type, so ChatId(0) is unclassified
        // in the public predicates. The value itself still round-trips
        // through serde (see the `deser` test shape) and the internal
        // `to_bare` mapping is unchanged.
        let zero = ChatId(0);
        assert!(!zero.is_user());
        assert!(!zero.is_group());
        assert!(!zero.is_channel_or_supergroup());
        assert_eq!(zero.as_user(), None);
        assert_ne!(zero, UserId(0));
        assert_eq!(serde_json::to_string(&zero).unwrap(), "0");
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
            assert_eq!(chat.to_bare().to_bot_api(), Some(chat), "{id} must roundtrip");
        }
    }
}
