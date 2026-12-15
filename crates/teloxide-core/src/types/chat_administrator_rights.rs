use serde::{Deserialize, Serialize};

/// Represents the rights of an administrator in a chat.
///
/// The `Option<bool>` story fields stay optional to preserve wire presence
/// for the contexts that return this object. Callers building a
/// `SetMyDefaultAdministratorRights` payload should still set every field
/// the Bot API requires for that method explicitly: omitted optional
/// fields are not serialized, and the payload's `rights` field itself is
/// optional (omitting it clears the default rights).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChatAdministratorRights {
    /// `true`, if the user's presence in the chat is hidden
    pub is_anonymous: bool,

    /// `true`, if the administrator can access the chat event log, chat
    /// statistics, message statistics in channels, see channel members, see
    /// anonymous administrators in supergroups and ignore slow mode. Implied by
    /// any other administrator privilege
    pub can_manage_chat: bool,

    /// `true`, if the administrator can delete messages of other users
    pub can_delete_messages: bool,

    /// `true`, if the administrator can manage video chats
    pub can_manage_video_chats: bool,

    /// `true`, if the administrator can restrict, ban or unban chat members
    pub can_restrict_members: bool,

    /// `true`, if the administrator can add new administrators with a subset of
    /// their own privileges or demote administrators that he has promoted,
    /// directly or indirectly (promoted by administrators that were appointed
    /// by the user)
    pub can_promote_members: bool,

    /// `true`, if the user is allowed to change the chat title, photo and other
    /// settings
    pub can_change_info: bool,

    /// `true`, if the user is allowed to invite new users to the chat
    pub can_invite_users: bool,

    /// `true`, if the administrator can post in the channel; channels
    /// only
    pub can_post_messages: Option<bool>,

    /// `true`, if the administrator can edit messages of other users
    /// and can pin messages; channels only
    pub can_edit_messages: Option<bool>,

    /// `true`, if the user is allowed to pin messages; groups and
    /// supergroups only
    pub can_pin_messages: Option<bool>,

    /// `true`, if the administrator can post stories to the chat
    pub can_post_stories: Option<bool>,

    /// `true`, if the administrator can edit stories posted by other users
    pub can_edit_stories: Option<bool>,

    /// `true`, if the administrator can delete stories posted by other users
    pub can_delete_stories: Option<bool>,

    /// `true`, if the user is allowed to create, rename, close, and reopen
    /// forum topics; supergroups only
    pub can_manage_topics: Option<bool>,

    /// `true`, if the administrator can edit the tags of regular members; for
    /// groups and supergroups only.
    pub can_manage_tags: Option<bool>,

    /// `true`, if the administrator can manage direct messages of the channel
    /// and decline suggested posts; for channels only
    #[serde(default)]
    pub can_manage_direct_messages: bool,

    /// `true`, if the administrator can send welcome messages; groups and
    /// supergroups only.
    #[serde(default)]
    pub can_send_welcome_messages: bool,
}

#[cfg(test)]
mod tests {
    use super::ChatAdministratorRights;

    #[test]
    fn missing_can_manage_direct_messages_defaults_to_false() {
        // `can_manage_direct_messages` is channels-only, so Telegram omits
        // it for groups/supergroups (mirrors `ChatMemberAdministrator`).
        let rights: ChatAdministratorRights = serde_json::from_str(
            r#"{"is_anonymous":false,"can_manage_chat":true,"can_delete_messages":false,"can_manage_video_chats":false,"can_restrict_members":false,"can_promote_members":false,"can_change_info":false,"can_invite_users":true}"#,
        )
        .unwrap();

        assert!(!rights.can_manage_direct_messages);
        assert!(!rights.can_send_welcome_messages);
        assert!(rights.can_manage_chat);
        assert_eq!(rights.can_post_stories, None);
    }
}
