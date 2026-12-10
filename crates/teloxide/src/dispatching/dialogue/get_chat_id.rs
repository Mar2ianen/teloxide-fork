use crate::types::{
    CallbackQuery, Chat, ChatId, ChatJoinRequest, ChatMemberUpdated, Message, Update,
};

/// Something that may have a chat ID.
pub trait GetChatId {
    #[must_use]
    fn chat_id(&self) -> Option<ChatId>;
}

impl GetChatId for Message {
    fn chat_id(&self) -> Option<ChatId> {
        Some(self.chat.id)
    }
}

impl GetChatId for CallbackQuery {
    fn chat_id(&self) -> Option<ChatId> {
        self.message.as_ref().map(|mes| mes.chat().id)
    }
}

impl GetChatId for Update {
    fn chat_id(&self) -> Option<ChatId> {
        // Shared id-only accessor (#255), consistent with the default
        // distribution key: includes BusinessConnection user_chat_id.
        self.chat_id()
    }
}

impl GetChatId for Chat {
    fn chat_id(&self) -> Option<ChatId> {
        Some(self.id)
    }
}

impl GetChatId for ChatMemberUpdated {
    fn chat_id(&self) -> Option<ChatId> {
        Some(self.chat.id)
    }
}

impl GetChatId for ChatJoinRequest {
    fn chat_id(&self) -> Option<ChatId> {
        Some(self.chat.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_get_chat_id_matches_distribution_identity() {
        let business: Update = serde_json::from_str(
            r#"{
                "update_id": 1,
                "business_connection": {
                    "id": "business",
                    "user": {"id": 10, "is_bot": false, "first_name": "owner"},
                    "user_chat_id": 10,
                    "date": 1,
                    "is_enabled": true
                }
            }"#,
        )
        .unwrap();
        let message: Update = serde_json::from_str(
            r#"{
                "update_id": 2,
                "message": {
                    "message_id": 5,
                    "date": 1569518829,
                    "chat": {"id": 10, "type": "private", "first_name": "owner"},
                    "text": "hi"
                }
            }"#,
        )
        .unwrap();
        assert_eq!(business.chat_id(), Some(ChatId(10)));
        assert_eq!(business.chat_id(), message.chat_id());
    }

    #[test]
    fn callback_query_without_message_has_no_chat_id() {
        // chat_instance is not a ChatId; inline-mode queries without a
        // message stay unkeyed (no fabricated identity from the
        // inline id or chat_instance).
        let query: CallbackQuery = serde_json::from_str(
            r#"{
                "id": "q",
                "from": {"id": 10, "is_bot": false, "first_name": "owner"},
                "inline_message_id": "im",
                "chat_instance": "123456",
                "data": "d"
            }"#,
        )
        .unwrap();
        assert_eq!(query.chat_id(), None);
    }
}
