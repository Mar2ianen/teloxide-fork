use teloxide_core::types::{ChatId, Update};

/// Default distribution key for dispatching.
#[derive(Debug, Hash, PartialEq, Eq, Clone)]
pub struct DefaultKey(ChatId);

pub(crate) fn default_distribution_function(update: &Update) -> Option<DefaultKey> {
    // Id-only accessor (#255): BusinessConnection updates route by
    // their explicit user_chat_id, equal to the key of an ordinary
    // update in that private chat. See `Update::chat_id` for the
    // business-context isolation caveat.
    update.chat_id().map(DefaultKey)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn business_connection_update() -> Update {
        serde_json::from_str(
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
        .unwrap()
    }

    fn private_message_update() -> Update {
        serde_json::from_str(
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
        .unwrap()
    }

    #[test]
    fn business_connection_routes_to_same_key_as_private_chat() {
        assert_eq!(
            default_distribution_function(&business_connection_update()),
            default_distribution_function(&private_message_update())
        );
    }

    #[test]
    fn no_chat_updates_stay_unkeyed() {
        let inline: Update = serde_json::from_str(
            r#"{
                "update_id": 3,
                "inline_query": {
                    "id": "q",
                    "from": {"id": 10, "is_bot": false, "first_name": "owner"},
                    "query": "",
                    "offset": "",
                    "chat_type": "sender"
                }
            }"#,
        )
        .unwrap();
        assert_eq!(default_distribution_function(&inline), None);
    }
}
