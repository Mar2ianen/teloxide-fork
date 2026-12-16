use serde::{Deserialize, Serialize};

/// Represents the rights of an administrator in a chat.
///
/// ```compile_fail,E0308
/// use teloxide_core::types::ChatAdministratorRights;
/// fn old(r: &ChatAdministratorRights) -> (Option<bool>, bool) {
///     (r.can_post_stories, r.can_manage_direct_messages)
/// }
/// ```
/// ```
/// use teloxide_core::types::ChatAdministratorRights;
/// fn migrated(r: &ChatAdministratorRights) -> (bool, Option<bool>) {
///     (r.can_post_stories, r.can_manage_direct_messages)
/// }
/// ```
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
    pub can_post_stories: bool,

    /// `true`, if the administrator can edit stories posted by other users
    pub can_edit_stories: bool,

    /// `true`, if the administrator can delete stories posted by other users
    pub can_delete_stories: bool,

    /// `true`, if the user is allowed to create, rename, close, and reopen
    /// forum topics; supergroups only
    pub can_manage_topics: Option<bool>,

    /// `true`, if the administrator can edit the tags of regular members; for
    /// groups and supergroups only.
    pub can_manage_tags: Option<bool>,

    /// `true`, if the administrator can manage direct messages of the channel
    /// and decline suggested posts; for channels only
    pub can_manage_direct_messages: Option<bool>,

    /// `true`, if the administrator can send welcome messages; groups and
    /// supergroups only.
    #[serde(default)]
    pub can_send_welcome_messages: bool,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ir_required_only_json() -> String {
        // Exactly the IR-required fields (Bot API 10.5 IR): the
        // channel-only optional `can_manage_direct_messages` is absent.
        r#"{
            "is_anonymous": false, "can_manage_chat": true,
            "can_delete_messages": false, "can_manage_video_chats": false,
            "can_restrict_members": false, "can_promote_members": false,
            "can_change_info": false, "can_invite_users": false,
            "can_post_stories": false, "can_edit_stories": false,
            "can_delete_stories": false, "can_send_welcome_messages": false
        }"#
        .to_owned()
    }

    #[test]
    fn decode_ir_required_only_payload() {
        let rights: ChatAdministratorRights =
            serde_json::from_str(&ir_required_only_json()).unwrap();
        assert_eq!(rights.can_manage_direct_messages, None);
        assert!(!rights.can_post_stories);
        assert!(!rights.can_send_welcome_messages);
    }

    #[test]
    fn serialize_omits_no_required_field() {
        let rights = ChatAdministratorRights {
            is_anonymous: false,
            can_manage_chat: true,
            can_delete_messages: false,
            can_manage_video_chats: false,
            can_restrict_members: false,
            can_promote_members: false,
            can_change_info: false,
            can_invite_users: false,
            can_post_messages: None,
            can_edit_messages: None,
            can_pin_messages: None,
            can_post_stories: false,
            can_edit_stories: true,
            can_delete_stories: false,
            can_manage_topics: None,
            can_manage_tags: Some(true),
            can_manage_direct_messages: None,
            can_send_welcome_messages: true,
        };
        let value = serde_json::to_value(&rights).unwrap();
        for field in [
            "can_post_stories",
            "can_edit_stories",
            "can_delete_stories",
            "can_send_welcome_messages",
        ] {
            assert!(value.get(field).is_some(), "required field {field} omitted: {value}");
        }
        assert!(value.get("can_manage_direct_messages").is_none(), "{value}");
        assert!(value.get("can_post_messages").is_none(), "{value}");

        let with_direct =
            ChatAdministratorRights { can_manage_direct_messages: Some(true), ..rights };
        let value = serde_json::to_value(&with_direct).unwrap();
        assert_eq!(value["can_manage_direct_messages"], json!(true));
    }

    #[test]
    fn missing_story_right_is_not_inferred() {
        let missing_story = ir_required_only_json().replace(r#""can_post_stories": false, "#, "");
        assert!(!missing_story.contains("can_post_stories"));
        assert!(serde_json::from_str::<ChatAdministratorRights>(&missing_story).is_err());
    }

    #[test]
    fn administrator_representations_keep_distinct_story_defaults() {
        // Standalone rights require story fields; ChatMember preserves its
        // default for old payloads. Both distinguish an absent direct-message
        // permission from an explicit false.
        let missing_story = ir_required_only_json().replace(r#""can_post_stories": false, "#, "");
        assert!(!missing_story.contains("can_post_stories"));
        assert!(serde_json::from_str::<ChatAdministratorRights>(&missing_story).is_err());

        let member_json = format!(
            r#"{{"user":{{"id":1,"is_bot":false,"first_name":"A"}},"status":"administrator","can_be_edited":false,{}}}"#,
            ir_required_only_json().trim_start_matches('{').trim_end_matches('}')
        );
        let member: crate::types::ChatMember = serde_json::from_str(&member_json).unwrap();
        let crate::types::ChatMemberKind::Administrator(admin) = member.kind else {
            panic!("expected administrator");
        };
        assert!(!admin.can_post_stories);
        assert_eq!(admin.can_manage_direct_messages, None);

        let mut member_with_false: serde_json::Value = serde_json::from_str(&member_json).unwrap();
        member_with_false["can_manage_direct_messages"] = json!(false);
        let member: crate::types::ChatMember = serde_json::from_value(member_with_false).unwrap();
        let crate::types::ChatMemberKind::Administrator(admin) = member.kind else {
            panic!("expected administrator");
        };
        assert_eq!(admin.can_manage_direct_messages, Some(false));

        let member_missing_story = format!(
            r#"{{"user":{{"id":1,"is_bot":false,"first_name":"A"}},"status":"administrator","can_be_edited":false,{}}}"#,
            missing_story.trim_start_matches('{').trim_end_matches('}')
        );
        let member: crate::types::ChatMember = serde_json::from_str(&member_missing_story).unwrap();
        let crate::types::ChatMemberKind::Administrator(admin) = member.kind else {
            panic!("expected administrator");
        };
        assert!(!admin.can_post_stories);
        assert_eq!(admin.can_manage_direct_messages, None);
    }
}
