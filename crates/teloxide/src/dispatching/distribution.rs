use teloxide_core::types::{ChatId, Update};

/// Default distribution key for dispatching.
#[derive(Debug, Hash, PartialEq, Eq, Clone)]
pub struct DefaultKey(ChatId);

pub(crate) fn default_distribution_function(update: &Update) -> Option<DefaultKey> {
    update.chat().map(|c| c.id).map(DefaultKey)
}

/// Opt-in dispatcher key that groups business-connection updates with
/// ordinary updates for the corresponding chat.
///
/// Pass this function to the dispatcher's `distribution_function` builder
/// only when those updates are meant to be ordered together. This does not
/// change dialogue storage keys or the default dispatcher policy.
///
/// ```
/// use telorite::{
///     dispatching::{chat_key_with_business_connections, Dispatcher},
///     dptree, Bot,
/// };
/// let bot = Bot::new("TOKEN");
/// let handler = dptree::entry();
/// let _dispatcher: Dispatcher<_, (), _> = Dispatcher::builder(bot, handler)
///     .distribution_function(chat_key_with_business_connections)
///     .build();
/// ```
pub fn chat_key_with_business_connections(update: &Update) -> Option<ChatId> {
    update.chat_id_with_business()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    use crate::{dispatching::dialogue::GetChatId, types::UpdateKind};

    #[test]
    fn business_connections_do_not_share_the_private_chat_queue() {
        let business: Update = serde_json::from_value(json!({
            "update_id": 1,
            "business_connection": {
                "id": "business", "user": {"id": 99, "is_bot": false, "first_name": "owner"},
                "user_chat_id": 42, "date": 1, "is_enabled": true
            }
        }))
        .unwrap();
        let private: Update = serde_json::from_value(json!({
            "update_id": 2, "message": {
                "message_id": 7, "date": 1, "text": "ordinary",
                "chat": {"id": 42, "type": "private", "first_name": "owner"}
            }
        }))
        .unwrap();

        assert!(business.chat().is_none());
        assert_eq!(GetChatId::chat_id(&business), None);
        assert_eq!(GetChatId::chat_id(&private), Some(ChatId(42)));
        assert_eq!(business.chat_id_with_business(), Some(ChatId(42)));
        assert_eq!(chat_key_with_business_connections(&business), Some(ChatId(42)));
        assert_eq!(
            chat_key_with_business_connections(&business),
            chat_key_with_business_connections(&private),
        );

        assert_eq!(default_distribution_function(&business), None);
        assert_eq!(default_distribution_function(&private), Some(DefaultKey(ChatId(42))));
    }

    #[test]
    fn inline_updates_without_chat_do_not_acquire_dispatch_or_dialogue_keys() {
        let callback: Update = serde_json::from_value(json!({
            "update_id": 3,
            "callback_query": {
                "id": "callback",
                "from": {"id": 42, "is_bot": false, "first_name": "owner"},
                "inline_message_id": "inline",
                "chat_instance": "123456",
                "data": "d"
            }
        }))
        .unwrap();
        let UpdateKind::CallbackQuery(query) = &callback.kind else {
            panic!("expected an inline callback query");
        };
        assert_eq!(GetChatId::chat_id(query), None);

        let inline: Update = serde_json::from_value(json!({
            "update_id": 4,
            "inline_query": {
                "id": "query",
                "from": {"id": 42, "is_bot": false, "first_name": "owner"},
                "query": "",
                "offset": "",
                "chat_type": "sender"
            }
        }))
        .unwrap();
        assert!(matches!(inline.kind, UpdateKind::InlineQuery(_)));

        // Neither the sender nor chat_instance/inline_message_id is a
        // dialogue identity or a default/opt-in dispatcher key.
        for update in [&callback, &inline] {
            assert!(update.chat().is_none());
            assert_eq!(GetChatId::chat_id(update), None);
            assert_eq!(default_distribution_function(update), None);
            assert_eq!(chat_key_with_business_connections(update), None);
        }
    }
}
