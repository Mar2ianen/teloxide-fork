use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::types::{Chat, ChatInviteLink, ChatMember, User};

/// This object represents changes in the status of a chat member.
///
/// [The official docs](https://core.telegram.org/bots/api#chatmemberupdated).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChatMemberUpdated {
    /// Chat the user belongs to
    pub chat: Chat,

    /// Performer of the action, which resulted in the change
    pub from: User,

    /// Date the change was done
    #[serde(with = "crate::types::serde_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "i64"))]
    pub date: DateTime<Utc>,

    /// Previous information about the chat member
    pub old_chat_member: ChatMember,

    /// New information about the chat member
    pub new_chat_member: ChatMember,

    /// Chat invite link, which was used by the user to join the chat; for
    /// joining by invite link events only.
    pub invite_link: Option<Box<ChatInviteLink>>,

    /// `true`, if the user joined the chat after sending a direct join request
    /// without using an invite link and being approved by an administrator
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_join_request: bool,

    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// True, if the user joined the chat via a chat folder invite link
    pub via_chat_folder_invite_link: bool,
}

impl ChatMemberUpdated {
    /// Returns all users that are "contained" in this `ChatMemberUpdated`
    /// structure: the performer of the change, the new chat member, and the
    /// creator of the invite link when the update carries one.
    ///
    /// This might be useful to track information about users.
    ///
    /// Note that this function can return duplicate users.
    ///
    /// In earlier versions of the `teloixde-core`, this function
    /// returned mentioned users in [`chat`] e.g. from pinned messages in
    /// the chat. This functionality was lost with the TBA 7.3 update.
    ///
    /// [`chat`]: Self::chat
    pub fn mentioned_users(&self) -> impl Iterator<Item = &User> {
        [
            &self.from,
            /* ignore `old_chat_member.user`, it should always be the same as the new one */
            &self.new_chat_member.user,
        ]
        .into_iter()
        .chain(self.invite_link.iter().map(|invite_link| &invite_link.creator))
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{ChatMemberUpdated, UserId};

    fn chat_member_updated(invite_creator: Option<u64>) -> ChatMemberUpdated {
        let invite_link = match invite_creator {
            Some(id) => format!(
                r#","invite_link": {{
                    "invite_link": "https://t.me/+invite",
                    "creator": {{"id": {id}, "is_bot": false, "first_name": "creator"}},
                    "creates_join_request": false,
                    "is_primary": false,
                    "is_revoked": false
                }}"#
            ),
            None => String::new(),
        };

        serde_json::from_str(&format!(
            r#"{{
                "chat": {{"id": -100, "title": "group", "type": "supergroup"}},
                "from": {{"id": 1, "is_bot": false, "first_name": "performer"}},
                "date": 1,
                "old_chat_member": {{
                    "user": {{"id": 2, "is_bot": false, "first_name": "old"}},
                    "status": "member"
                }},
                "new_chat_member": {{
                    "user": {{"id": 3, "is_bot": false, "first_name": "new"}},
                    "status": "member"
                }}
                {invite_link}
            }}"#
        ))
        .unwrap()
    }

    fn mentioned_user_ids(update: &ChatMemberUpdated) -> Vec<UserId> {
        update.mentioned_users().map(|user| user.id).collect()
    }

    #[test]
    fn mentioned_users_includes_performer_new_member_and_invite_creator() {
        let update = chat_member_updated(Some(4));

        assert_eq!(mentioned_user_ids(&update), [UserId(1), UserId(3), UserId(4)]);
    }

    #[test]
    fn mentioned_users_without_invite_link_skips_the_creator() {
        let update = chat_member_updated(None);

        assert_eq!(mentioned_user_ids(&update), [UserId(1), UserId(3)]);
    }

    #[test]
    fn mentioned_users_ignores_the_old_member_and_preserves_duplicate_ids() {
        let update = chat_member_updated(Some(3));

        assert_eq!(mentioned_user_ids(&update), [UserId(1), UserId(3), UserId(3)]);
    }
}
