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
/// use teloxide::{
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

    #[test]
    fn business_connections_do_not_share_the_private_chat_queue() {
        let business: Update = serde_json::from_value(json!({
            "update_id": 1,
            "business_connection": {
                "id": "business", "user": {"id": 42, "is_bot": false, "first_name": "owner"},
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

        assert_eq!(business.chat_id_with_business(), Some(ChatId(42)));
        assert_eq!(chat_key_with_business_connections(&business), Some(ChatId(42)));
        assert_eq!(
            chat_key_with_business_connections(&business),
            chat_key_with_business_connections(&private),
        );

        assert_eq!(default_distribution_function(&business), None);
        assert_eq!(default_distribution_function(&private), Some(DefaultKey(ChatId(42))));
    }
}
