use serde::{Deserialize, Deserializer, Serialize};
use std::ops::Not;

#[path = "chat_permissions_inheritance.rs"]
mod chat_permissions_inheritance;

bitflags::bitflags! {
    /// Describes actions that a non-administrator user is allowed to take in a
    /// chat.
    ///
    /// [The official docs](https://core.telegram.org/bots/api#chatpermissions).
    ///
    /// ## Examples
    ///
    /// ```
    /// use teloxide_core::types::ChatPermissions;
    ///
    /// // No permissions, nothing is allowed
    /// let _ = ChatPermissions::empty();
    ///
    /// // All permissions, everything is allowed
    /// let _ = ChatPermissions::all();
    ///
    /// // One particular permission
    /// let permissions_v0 = ChatPermissions::INVITE_USERS;
    ///
    /// // Check what is permitted
    /// assert!(permissions_v0.contains(ChatPermissions::INVITE_USERS));
    /// assert!(!permissions_v0.contains(ChatPermissions::SEND_MESSAGES));
    ///
    /// // Union, add permissions
    /// let permissions_v1 = permissions_v0 | ChatPermissions::SEND_VIDEOS;
    /// assert!(permissions_v1.contains(ChatPermissions::INVITE_USERS));
    /// assert!(permissions_v1.contains(ChatPermissions::SEND_VIDEOS));
    ///
    /// // Difference, remove permissions
    /// let permissions_v2 = permissions_v1 - ChatPermissions::SEND_VIDEOS;
    /// assert!(!permissions_v2.contains(ChatPermissions::SEND_VIDEOS));
    /// ```
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(from = "ChatPermissionsRaw", into = "ChatPermissionsRaw")]
    #[cfg_attr(test, derive(schemars::JsonSchema))]
    pub struct ChatPermissions: u32 {
        /// Set if the user is allowed to send text messages, contacts,
        /// giveaways, giveaway winners, invoices, locations and venues
        const SEND_MESSAGES = 1;

        /// Set if the user is allowed to send polls
        const SEND_POLLS = 1 << 1;

        /// Set if the user is allowed to send animations, games, stickers, widgets and
        /// use inline bots.
        const SEND_OTHER_MESSAGES = 1 << 2;

        /// Set if the user is allowed to add web page previews to
        /// their messages.
        const ADD_WEB_PAGE_PREVIEWS = 1 << 3;

        /// Set if the user is allowed to change the chat title, photo and
        /// other settings. Ignored in public supergroups.
        const CHANGE_INFO = 1 << 4;

        /// Set if the user is allowed to invite new users to the chat.
        const INVITE_USERS = 1 << 5;

        /// Set if the user is allowed to pin messages. Ignored in public
        /// supergroups.
        const PIN_MESSAGES = 1 << 6;

        /// Set if the user is allowed to create, rename, close, and reopen forum topics.
        const MANAGE_TOPICS = 1 << 7;

        /// Set if the user is allowed to send audios.
        const SEND_AUDIOS = 1 << 8;

        /// Set if the user is allowed to send documents.
        const SEND_DOCUMENTS = 1 << 9;

        /// Set if the user is allowed to send photos.
        const SEND_PHOTOS = 1 << 10;

        /// Set if the user is allowed to send videos.
        const SEND_VIDEOS = 1 << 11;

        /// Set if the user is allowed to send video notes.
        const SEND_VIDEO_NOTES = 1 << 12;

        /// Set if the user is allowed to send voice notes. implies
        /// `SEND_MESSAGES`.
        const SEND_VOICE_NOTES = 1 << 13;

        /// Set if the user is allowed to react to messages.
        const REACT_TO_MESSAGES = 1 << 14;

        /// Set if the user is allowed to edit their own tag.
        const EDIT_TAG = 1 << 15;

        /// Set if the user is allowed to send audios, documents,
        /// photos, videos, video notes and voice notes, implies
        /// `SEND_AUDIOS`, `SEND_DOCUMENTS`, `SEND_PHOTOS`,
        /// `SEND_VIDEOS`, `SEND_VIDEO_NOTES` and `SEND_VOICE_NOTES`.
        /// Note: this is not a separate permission on it's own, this is just a alias for all the permissions mentioned.
        const SEND_MEDIA_MESSAGES = Self::SEND_AUDIOS.bits()
                                            | Self::SEND_DOCUMENTS.bits()
                                            | Self::SEND_PHOTOS.bits()
                                            | Self::SEND_VIDEOS.bits()
                                            | Self::SEND_VIDEO_NOTES.bits()
                                            | Self::SEND_VOICE_NOTES.bits();

    }
}

impl ChatPermissions {
    /// Checks for [`SEND_MESSAGES`] permission.
    ///
    /// [`SEND_MESSAGES`]: ChatPermissions::SEND_MESSAGES
    pub fn can_send_messages(&self) -> bool {
        self.contains(ChatPermissions::SEND_MESSAGES)
    }

    /// Checks for [`SEND_AUDIOS`] permission.
    ///
    /// [`SEND_AUDIOS`]: ChatPermissions::SEND_AUDIOS
    pub fn can_send_audios(&self) -> bool {
        self.contains(ChatPermissions::SEND_AUDIOS)
    }

    /// Checks for [`SEND_DOCUMENTS`] permission.
    ///
    /// [`SEND_DOCUMENTS`]: ChatPermissions::SEND_DOCUMENTS
    pub fn can_send_documents(&self) -> bool {
        self.contains(ChatPermissions::SEND_DOCUMENTS)
    }

    /// Checks for [`SEND_PHOTOS`] permission.
    ///
    /// [`SEND_PHOTOS`]: ChatPermissions::SEND_PHOTOS
    pub fn can_send_photos(&self) -> bool {
        self.contains(ChatPermissions::SEND_PHOTOS)
    }

    /// Checks for [`SEND_VIDEOS`] permission.
    ///
    /// [`SEND_VIDEOS`]: ChatPermissions::SEND_VIDEOS
    pub fn can_send_videos(&self) -> bool {
        self.contains(ChatPermissions::SEND_VIDEOS)
    }

    /// Checks for [`SEND_VIDEO_NOTES`] permission.
    ///
    /// [`SEND_VIDEO_NOTES`]: ChatPermissions::SEND_VIDEO_NOTES
    pub fn can_send_video_notes(&self) -> bool {
        self.contains(ChatPermissions::SEND_VIDEO_NOTES)
    }

    /// Checks for [`SEND_VOICE_NOTES`] permission.
    ///
    /// [`SEND_VOICE_NOTES`]: ChatPermissions::SEND_VOICE_NOTES
    pub fn can_send_voice_notes(&self) -> bool {
        self.contains(ChatPermissions::SEND_VOICE_NOTES)
    }

    /// Checks for [`SEND_MEDIA_MESSAGES`] permission.
    ///
    /// [`SEND_MEDIA_MESSAGES`]: ChatPermissions::SEND_MEDIA_MESSAGES
    pub fn can_send_media_messages(&self) -> bool {
        self.contains(ChatPermissions::SEND_MEDIA_MESSAGES)
    }

    /// Checks for [`SEND_POLLS`] permission.
    ///
    /// [`SEND_POLLS`]: ChatPermissions::SEND_POLLS
    pub fn can_send_polls(&self) -> bool {
        self.contains(ChatPermissions::SEND_POLLS)
    }

    /// Checks for [`SEND_OTHER_MESSAGES`] permission.
    ///
    /// [`SEND_OTHER_MESSAGES`]: ChatPermissions::SEND_OTHER_MESSAGES
    pub fn can_send_other_messages(&self) -> bool {
        self.contains(ChatPermissions::SEND_OTHER_MESSAGES)
    }

    /// Checks for [`ADD_WEB_PAGE_PREVIEWS`] permission.
    ///
    /// [`ADD_WEB_PAGE_PREVIEWS`]: ChatPermissions::ADD_WEB_PAGE_PREVIEWS
    pub fn can_add_web_page_previews(&self) -> bool {
        self.contains(ChatPermissions::ADD_WEB_PAGE_PREVIEWS)
    }

    /// Checks for [`CHANGE_INFO`] permission.
    ///
    /// [`CHANGE_INFO`]: ChatPermissions::CHANGE_INFO
    pub fn can_change_info(&self) -> bool {
        self.contains(ChatPermissions::CHANGE_INFO)
    }

    /// Checks for [`INVITE_USERS`] permission.
    ///
    /// [`INVITE_USERS`]: ChatPermissions::INVITE_USERS
    pub fn can_invite_users(&self) -> bool {
        self.contains(ChatPermissions::INVITE_USERS)
    }

    /// Checks for [`PIN_MESSAGES`] permission.
    ///
    /// [`PIN_MESSAGES`]: ChatPermissions::PIN_MESSAGES
    pub fn can_pin_messages(&self) -> bool {
        self.contains(ChatPermissions::PIN_MESSAGES)
    }

    /// Checks for [`MANAGE_TOPICS`] permission.
    ///
    /// [`MANAGE_TOPICS`]: ChatPermissions::MANAGE_TOPICS
    pub fn can_manage_topics(&self) -> bool {
        self.contains(ChatPermissions::MANAGE_TOPICS)
    }

    /// Checks for [`REACT_TO_MESSAGES`] permission.
    ///
    /// [`REACT_TO_MESSAGES`]: ChatPermissions::REACT_TO_MESSAGES
    pub fn can_react_to_messages(&self) -> bool {
        self.contains(ChatPermissions::REACT_TO_MESSAGES)
    }

    /// Checks for [`EDIT_TAG`] permission.
    ///
    /// [`EDIT_TAG`]: ChatPermissions::EDIT_TAG
    pub fn can_edit_tag(&self) -> bool {
        self.contains(ChatPermissions::EDIT_TAG)
    }
}

/// Helper for (de)serialization
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct ChatPermissionsRaw {
    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_messages: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_audios: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_documents: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_photos: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_videos: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_video_notes: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_voice_notes: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_polls: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_send_other_messages: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_add_web_page_previews: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_change_info: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_invite_users: bool,

    #[serde(default, skip_serializing_if = "Not::not")]
    can_pin_messages: bool,

    // Omission inherits the related permission; false overrides it.
    #[serde(default, deserialize_with = "present_bool", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "bool"))]
    can_manage_topics: Option<bool>,
    #[serde(default, deserialize_with = "present_bool", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "bool"))]
    can_react_to_messages: Option<bool>,
    #[serde(default, deserialize_with = "present_bool", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "bool"))]
    can_edit_tag: Option<bool>,
}

// Called only for present fields. An explicit null is not a wire boolean.
fn present_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    bool::deserialize(deserializer).map(Some)
}

impl From<ChatPermissions> for ChatPermissionsRaw {
    fn from(this: ChatPermissions) -> Self {
        // Keep the effective booleans explicit so Telegram cannot reapply defaults.
        Self {
            can_send_messages: this.can_send_messages(),
            can_send_audios: this.can_send_audios(),
            can_send_documents: this.can_send_documents(),
            can_send_photos: this.can_send_photos(),
            can_send_videos: this.can_send_videos(),
            can_send_video_notes: this.can_send_video_notes(),
            can_send_voice_notes: this.can_send_voice_notes(),
            can_send_polls: this.can_send_polls(),
            can_send_other_messages: this.can_send_other_messages(),
            can_add_web_page_previews: this.can_add_web_page_previews(),
            can_change_info: this.can_change_info(),
            can_invite_users: this.can_invite_users(),
            can_pin_messages: this.can_pin_messages(),
            can_manage_topics: Some(this.can_manage_topics()),
            can_react_to_messages: Some(this.can_react_to_messages()),
            can_edit_tag: Some(this.can_edit_tag()),
        }
    }
}

impl From<ChatPermissionsRaw> for ChatPermissions {
    fn from(
        ChatPermissionsRaw {
            can_send_messages,
            can_send_audios,
            can_send_documents,
            can_send_photos,
            can_send_videos,
            can_send_video_notes,
            can_send_voice_notes,
            can_send_polls,
            can_send_other_messages,
            can_add_web_page_previews,
            can_change_info,
            can_invite_users,
            can_pin_messages,
            can_manage_topics,
            can_react_to_messages,
            can_edit_tag,
        }: ChatPermissionsRaw,
    ) -> Self {
        let mut this = Self::empty();

        if can_send_messages {
            this |= Self::SEND_MESSAGES;
        }
        if can_send_audios {
            this |= Self::SEND_AUDIOS;
        }
        if can_send_documents {
            this |= Self::SEND_DOCUMENTS;
        }
        if can_send_photos {
            this |= Self::SEND_PHOTOS;
        }
        if can_send_videos {
            this |= Self::SEND_VIDEOS;
        }
        if can_send_video_notes {
            this |= Self::SEND_VIDEO_NOTES;
        }
        if can_send_voice_notes {
            this |= Self::SEND_VOICE_NOTES;
        }
        if can_send_polls {
            this |= Self::SEND_POLLS;
        }
        if can_send_other_messages {
            this |= Self::SEND_OTHER_MESSAGES;
        }
        if can_add_web_page_previews {
            this |= Self::ADD_WEB_PAGE_PREVIEWS;
        }
        if can_change_info {
            this |= Self::CHANGE_INFO;
        }
        if can_invite_users {
            this |= Self::INVITE_USERS;
        }
        if can_pin_messages {
            this |= Self::PIN_MESSAGES;
        }
        let (can_manage_topics, can_react_to_messages, can_edit_tag) =
            chat_permissions_inheritance::inherit_permissions(
                can_pin_messages,
                can_send_messages,
                can_manage_topics,
                can_react_to_messages,
                can_edit_tag,
            );
        if can_manage_topics {
            this |= Self::MANAGE_TOPICS
        }
        if can_react_to_messages {
            this |= Self::REACT_TO_MESSAGES
        }
        if can_edit_tag {
            this |= Self::EDIT_TAG
        }

        this
    }
}

#[cfg(test)]
mod tests {
    use super::ChatPermissions;

    #[test]
    fn serialization() {
        let permissions = ChatPermissions::SEND_MESSAGES
            | ChatPermissions::SEND_AUDIOS
            | ChatPermissions::PIN_MESSAGES;
        let expected = r#"{"can_send_messages":true,"can_send_audios":true,"can_pin_messages":true,"can_manage_topics":false,"can_react_to_messages":false,"can_edit_tag":false}"#;
        let actual = serde_json::to_string(&permissions).unwrap();
        assert_eq!(expected, actual);
    }

    #[test]
    fn omitted_permissions_inherit_and_explicit_values_win() {
        let options = [None, Some(false), Some(true)];
        for pin in [false, true] {
            for send in [false, true] {
                for (topics, tag, reactions) in options.into_iter().flat_map(|topics| {
                    options.into_iter().flat_map(move |tag| {
                        options.into_iter().map(move |reactions| (topics, tag, reactions))
                    })
                }) {
                    let mut wire = serde_json::json!({
                        "can_send_messages": send,
                        "can_pin_messages": pin,
                        "can_send_photos": true,
                    });
                    for (field, value) in [
                        ("can_manage_topics", topics),
                        ("can_edit_tag", tag),
                        ("can_react_to_messages", reactions),
                    ] {
                        if let Some(value) = value {
                            wire[field] = value.into();
                        }
                    }
                    let permissions: ChatPermissions =
                        serde_json::from_str(&wire.to_string()).unwrap();
                    assert_eq!(permissions.can_send_messages(), send);
                    assert_eq!(permissions.can_pin_messages(), pin);
                    assert!(permissions.can_send_photos());
                    assert_eq!(
                        [
                            permissions.can_manage_topics(),
                            permissions.can_edit_tag(),
                            permissions.can_react_to_messages(),
                        ],
                        [topics.unwrap_or(pin), tag.unwrap_or(pin), reactions.unwrap_or(send)],
                        "wire input: {wire}"
                    );

                    let stored = serde_json::to_value(&permissions).unwrap();
                    assert_eq!(stored["can_manage_topics"], permissions.can_manage_topics());
                    assert_eq!(stored["can_edit_tag"], permissions.can_edit_tag());
                    assert_eq!(
                        stored["can_react_to_messages"],
                        permissions.can_react_to_messages()
                    );
                    assert_eq!(
                        serde_json::from_value::<ChatPermissions>(stored).unwrap(),
                        permissions
                    );
                }
            }
        }
    }

    #[test]
    fn historical_omissions_cannot_preserve_explicit_denials() {
        // Old serialization omitted false reaction and tag bits. The same bytes
        // can also be a Telegram object where those permissions inherit.
        let historical =
            r#"{"can_send_messages":true,"can_pin_messages":true,"can_manage_topics":false}"#;
        let decoded: ChatPermissions = serde_json::from_str(historical).unwrap();
        assert!(!decoded.can_manage_topics());
        assert!(decoded.can_react_to_messages());
        assert!(decoded.can_edit_tag());

        let explicit = r#"{
            "can_send_messages":true,"can_pin_messages":true,
            "can_react_to_messages":false,"can_edit_tag":false
        }"#;
        let denied: ChatPermissions = serde_json::from_str(explicit).unwrap();
        assert!(!denied.can_react_to_messages());
        assert!(!denied.can_edit_tag());
        let serialized = serde_json::to_value(&denied).unwrap();
        assert_eq!(serialized["can_react_to_messages"], false);
        assert_eq!(serialized["can_edit_tag"], false);
        assert_eq!(serde_json::from_value::<ChatPermissions>(serialized).unwrap(), denied);
    }

    #[test]
    fn null_is_not_an_omitted_permission() {
        for field in ["can_manage_topics", "can_edit_tag", "can_react_to_messages"] {
            let wire = serde_json::json!({(field): null});
            assert!(serde_json::from_value::<ChatPermissions>(wire).is_err());
        }
    }

    #[test]
    fn inherited_permissions_schema_fields_are_optional_booleans() {
        let schema = serde_json::to_value(schemars::schema_for!(ChatPermissions)).unwrap();
        for field in ["can_manage_topics", "can_edit_tag", "can_react_to_messages"] {
            assert_eq!(schema["properties"][field]["type"], "boolean");
            assert!(schema["properties"][field].get("default").is_none());
            assert!(!schema["required"].as_array().into_iter().flatten().any(|name| name == field));
        }
    }

    #[test]
    fn modfiy_permission() {
        let before = ChatPermissions::SEND_MESSAGES
            | ChatPermissions::SEND_PHOTOS
            | ChatPermissions::SEND_AUDIOS;
        let after = before - ChatPermissions::SEND_MESSAGES;
        let expected = ChatPermissions::SEND_PHOTOS | ChatPermissions::SEND_AUDIOS;
        assert_eq!(after, expected);
    }
}
