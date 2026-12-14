use serde::{Deserialize, Serialize};

/// Represents the rights of an administrator in a chat.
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
    use crate::types::ChatMember;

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
    fn representations_agree_on_story_requiredness() {
        // ChatMemberKind::Administrator must agree with
        // ChatAdministratorRights on requiredness: story rights are
        // IR-required in both representations, while
        // `can_manage_direct_messages` is decode-optional in both
        // (`Option<bool>` here vs `bool` + `#[serde(default)]` there;
        // the representations still differ in serialization presence
        // for that field, a pre-existing dual pattern).
        let missing_story = ir_required_only_json().replace(r#""can_post_stories": false, "#, "");
        assert!(!missing_story.contains("can_post_stories"));
        assert!(serde_json::from_str::<ChatAdministratorRights>(&missing_story).is_err());

        let member_json = format!(
            r#"{{"user":{{"id":1,"is_bot":false,"first_name":"A"}},"status":"administrator","can_be_edited":false,{}}}"#,
            ir_required_only_json().trim_start_matches('{').trim_end_matches('}')
        );
        let member: ChatMember = serde_json::from_str(&member_json).unwrap();
        let crate::types::ChatMemberKind::Administrator(admin) = member.kind else {
            panic!("expected administrator");
        };
        assert!(!admin.can_post_stories);
        assert!(!admin.can_manage_direct_messages);

        let member_missing_story = format!(
            r#"{{"user":{{"id":1,"is_bot":false,"first_name":"A"}},"status":"administrator","can_be_edited":false,{}}}"#,
            missing_story.trim_start_matches('{').trim_end_matches('}')
        );
        assert!(serde_json::from_str::<ChatMember>(&member_missing_story).is_err());
    }
}
