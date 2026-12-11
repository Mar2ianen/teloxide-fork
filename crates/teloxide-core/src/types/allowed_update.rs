use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "String"))]
pub enum AllowedUpdate {
    Message,
    EditedMessage,
    ChannelPost,
    EditedChannelPost,
    GuestMessage,
    BusinessConnection,
    BusinessMessage,
    EditedBusinessMessage,
    DeletedBusinessMessages,
    ManagedBot,
    Subscription,
    MessageReaction,
    MessageReactionCount,
    InlineQuery,
    ChosenInlineResult,
    CallbackQuery,
    ShippingQuery,
    PreCheckoutQuery,
    PurchasedPaidMedia,
    Poll,
    PollAnswer,
    MyChatMember,
    ChatMember,
    ChatJoinRequest,
    ChatBoost,
    RemovedChatBoost,
    StoppedMessageGeneration,
    WidgetQuery,
    SharedWidgetQuery,
    /// An update type introduced by a newer Telegram Bot API version
    /// (#532). The original tag is preserved: it re-serializes
    /// verbatim, so an unknown entry reported by `getWebhookInfo`
    /// round-trips instead of failing decode. Note that sending an
    /// `Unknown` entry back in `setWebhook`/`getUpdates` forwards the
    /// (possibly unsupported) tag to the server.
    Unknown(String),
}

impl AllowedUpdate {
    fn tag(&self) -> &str {
        match self {
            AllowedUpdate::Message => "message",
            AllowedUpdate::EditedMessage => "edited_message",
            AllowedUpdate::ChannelPost => "channel_post",
            AllowedUpdate::EditedChannelPost => "edited_channel_post",
            AllowedUpdate::GuestMessage => "guest_message",
            AllowedUpdate::BusinessConnection => "business_connection",
            AllowedUpdate::BusinessMessage => "business_message",
            AllowedUpdate::EditedBusinessMessage => "edited_business_message",
            AllowedUpdate::DeletedBusinessMessages => "deleted_business_messages",
            AllowedUpdate::ManagedBot => "managed_bot",
            AllowedUpdate::Subscription => "subscription",
            AllowedUpdate::MessageReaction => "message_reaction",
            AllowedUpdate::MessageReactionCount => "message_reaction_count",
            AllowedUpdate::InlineQuery => "inline_query",
            AllowedUpdate::ChosenInlineResult => "chosen_inline_result",
            AllowedUpdate::CallbackQuery => "callback_query",
            AllowedUpdate::ShippingQuery => "shipping_query",
            AllowedUpdate::PreCheckoutQuery => "pre_checkout_query",
            AllowedUpdate::PurchasedPaidMedia => "purchased_paid_media",
            AllowedUpdate::Poll => "poll",
            AllowedUpdate::PollAnswer => "poll_answer",
            AllowedUpdate::MyChatMember => "my_chat_member",
            AllowedUpdate::ChatMember => "chat_member",
            AllowedUpdate::ChatJoinRequest => "chat_join_request",
            AllowedUpdate::ChatBoost => "chat_boost",
            AllowedUpdate::RemovedChatBoost => "removed_chat_boost",
            AllowedUpdate::StoppedMessageGeneration => "stopped_message_generation",
            AllowedUpdate::WidgetQuery => "widget_query",
            AllowedUpdate::SharedWidgetQuery => "shared_widget_query",
            AllowedUpdate::Unknown(tag) => tag,
        }
    }

    fn from_tag(tag: &str) -> Self {
        match tag {
            "message" => AllowedUpdate::Message,
            "edited_message" => AllowedUpdate::EditedMessage,
            "channel_post" => AllowedUpdate::ChannelPost,
            "edited_channel_post" => AllowedUpdate::EditedChannelPost,
            "guest_message" => AllowedUpdate::GuestMessage,
            "business_connection" => AllowedUpdate::BusinessConnection,
            "business_message" => AllowedUpdate::BusinessMessage,
            "edited_business_message" => AllowedUpdate::EditedBusinessMessage,
            "deleted_business_messages" => AllowedUpdate::DeletedBusinessMessages,
            "managed_bot" => AllowedUpdate::ManagedBot,
            "subscription" => AllowedUpdate::Subscription,
            "message_reaction" => AllowedUpdate::MessageReaction,
            "message_reaction_count" => AllowedUpdate::MessageReactionCount,
            "inline_query" => AllowedUpdate::InlineQuery,
            "chosen_inline_result" => AllowedUpdate::ChosenInlineResult,
            "callback_query" => AllowedUpdate::CallbackQuery,
            "shipping_query" => AllowedUpdate::ShippingQuery,
            "pre_checkout_query" => AllowedUpdate::PreCheckoutQuery,
            "purchased_paid_media" => AllowedUpdate::PurchasedPaidMedia,
            "poll" => AllowedUpdate::Poll,
            "poll_answer" => AllowedUpdate::PollAnswer,
            "my_chat_member" => AllowedUpdate::MyChatMember,
            "chat_member" => AllowedUpdate::ChatMember,
            "chat_join_request" => AllowedUpdate::ChatJoinRequest,
            "chat_boost" => AllowedUpdate::ChatBoost,
            "removed_chat_boost" => AllowedUpdate::RemovedChatBoost,
            "stopped_message_generation" => AllowedUpdate::StoppedMessageGeneration,
            "widget_query" => AllowedUpdate::WidgetQuery,
            "shared_widget_query" => AllowedUpdate::SharedWidgetQuery,
            other => AllowedUpdate::Unknown(other.to_owned()),
        }
    }
}

impl Serialize for AllowedUpdate {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.tag())
    }
}

impl<'de> Deserialize<'de> for AllowedUpdate {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let tag = String::deserialize(deserializer)?;
        Ok(Self::from_tag(&tag))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::WebhookInfo;

    #[test]
    fn known_tags_roundtrip() {
        for expected in
            [AllowedUpdate::Message, AllowedUpdate::PollAnswer, AllowedUpdate::SharedWidgetQuery]
        {
            let encoded = serde_json::to_string(&expected).unwrap();
            let decoded: AllowedUpdate = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, expected);
        }
        let decoded: AllowedUpdate = serde_json::from_str("\"edited_business_message\"").unwrap();
        assert_eq!(decoded, AllowedUpdate::EditedBusinessMessage);
        assert_eq!(
            serde_json::to_string(&AllowedUpdate::EditedBusinessMessage).unwrap(),
            "\"edited_business_message\""
        );
    }

    #[test]
    fn unknown_tag_is_preserved_and_reemitted() {
        let decoded: AllowedUpdate = serde_json::from_str("\"future_update_type\"").unwrap();
        assert_eq!(decoded, AllowedUpdate::Unknown("future_update_type".to_owned()));
        assert_eq!(serde_json::to_string(&decoded).unwrap(), "\"future_update_type\"");
    }

    #[test]
    fn webhook_info_with_future_allowed_update_decodes() {
        let json = r#"{"url":"","has_custom_certificate":false,"pending_update_count":0,
            "allowed_updates":["message","future_update_type"]}"#;
        let info: WebhookInfo = serde_json::from_str(json).unwrap();
        assert_eq!(
            info.allowed_updates,
            Some(vec![
                AllowedUpdate::Message,
                AllowedUpdate::Unknown("future_update_type".to_owned())
            ])
        );
        let encoded = serde_json::to_value(&info).unwrap();
        assert_eq!(
            encoded["allowed_updates"],
            serde_json::json!(["message", "future_update_type"])
        );
    }
}
