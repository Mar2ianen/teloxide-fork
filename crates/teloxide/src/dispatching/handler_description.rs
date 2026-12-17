use std::collections::HashSet;

use dptree::{
    description::{EventKind, InterestSet},
    HandlerDescription,
};
use teloxide_core::types::AllowedUpdate;

/// Handler description that is used by [`Dispatcher`].
///
/// [`Dispatcher`]: crate::dispatching::Dispatcher
#[derive(Debug, Clone)]
pub struct DpHandlerDescription {
    allowed: InterestSet<Kind>,
}

impl DpHandlerDescription {
    pub(crate) fn of(allowed: AllowedUpdate) -> Self {
        let mut set = HashSet::with_capacity(1);
        set.insert(Kind(allowed));
        Self { allowed: InterestSet::new_filter(set) }
    }

    pub(crate) fn allowed_updates(&self) -> Vec<AllowedUpdate> {
        self.allowed.observed.iter().map(|&Kind(x)| x).collect()
    }
}

impl HandlerDescription for DpHandlerDescription {
    fn entry() -> Self {
        Self { allowed: HandlerDescription::entry() }
    }

    fn user_defined() -> Self {
        Self { allowed: HandlerDescription::user_defined() }
    }

    fn merge_chain(&self, other: &Self) -> Self {
        Self { allowed: self.allowed.merge_chain(&other.allowed) }
    }

    fn merge_branch(&self, other: &Self) -> Self {
        Self { allowed: self.allowed.merge_branch(&other.allowed) }
    }
}

#[derive(Debug, Copy, Clone, Hash, PartialEq, Eq)]
struct Kind(AllowedUpdate);

impl EventKind for Kind {
    fn full_set() -> HashSet<Self> {
        use AllowedUpdate::*;

        // NB: We need to specify all update kinds by hand, because telegram doesn't
        //     enable `ChatMember` by default:
        //
        //     > A JSON-serialized list of the update types you want your bot to
        //     > receive. For example, specify [“message”, “edited_channel_post”,
        //     > “callback_query”] to only receive updates of these types. See Update
        //     > for a complete list of available update types. Specify an empty list
        //     > to receive all update types except chat_member (default). If not
        //     > specified, the previous setting will be used.

        [
            Message,
            EditedMessage,
            ChannelPost,
            EditedChannelPost,
            BusinessConnection,
            BusinessMessage,
            EditedBusinessMessage,
            DeletedBusinessMessages,
            MessageReaction,
            MessageReactionCount,
            GuestMessage,
            ManagedBot,
            Subscription,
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
        ]
        .into_iter()
        .map(Kind)
        .collect()
    }

    fn empty_set() -> HashSet<Self> {
        HashSet::new()
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "macros")]
    use crate::{
        dispatching::{handler_description::Kind, HandlerExt, UpdateFilterExt},
        types::{AllowedUpdate::*, Update},
        utils::command::BotCommands,
    };
    #[cfg(feature = "macros")]
    use dptree::description::EventKind;

    #[cfg(feature = "macros")]
    #[derive(BotCommands, Clone)]
    #[command(rename_rule = "lowercase")]
    enum Cmd {
        B,
    }

    // <https://github.com/teloxide/teloxide/discussions/648>
    #[test]
    #[cfg(feature = "macros")]
    fn discussion_648() {
        let h =
            dptree::entry().branch(Update::filter_my_chat_member().endpoint(|| async {})).branch(
                Update::filter_message()
                    .branch(dptree::entry().filter_command::<Cmd>().endpoint(|| async {}))
                    .endpoint(|| async {}),
            );

        let mut v = h.description().allowed_updates();

        // Hash set randomizes element order, so to compare we need to sort
        v.sort_by_key(|&a| a as u8);

        assert_eq!(v, [Message, MyChatMember])
    }

    #[test]
    #[ignore = "this test requires `macros` feature"]
    #[cfg(not(feature = "macros"))]
    fn discussion_648() {
        panic!("this test requires `macros` feature")
    }

    // Test that all possible updates are specified in `Kind::full_set()`
    #[test]
    #[cfg(feature = "macros")]
    fn allowed_updates_full_set() {
        let full_set = Kind::full_set();
        let allowed_updates_reference = vec![
            Message,
            EditedMessage,
            ChannelPost,
            EditedChannelPost,
            MessageReaction,
            MessageReactionCount,
            InlineQuery,
            ChosenInlineResult,
            CallbackQuery,
            WidgetQuery,
            SharedWidgetQuery,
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
        ];

        for update in allowed_updates_reference {
            match update {
                // CAUTION: Don't forget to add new `UpdateKind` to `allowed_updates_reference`!
                Message
                | EditedMessage
                | ChannelPost
                | EditedChannelPost
                | MessageReaction
                | MessageReactionCount
                | GuestMessage
                | ManagedBot
                | Subscription
                | InlineQuery
                | ChosenInlineResult
                | CallbackQuery
                | ShippingQuery
                | PreCheckoutQuery
                | PurchasedPaidMedia
                | Poll
                | PollAnswer
                | MyChatMember
                | ChatMember
                | ChatJoinRequest
                | ChatBoost
                | RemovedChatBoost
                | WidgetQuery
                | SharedWidgetQuery
                | StoppedMessageGeneration
                | BusinessMessage
                | BusinessConnection
                | EditedBusinessMessage
                | DeletedBusinessMessages => {
                    assert!(full_set.contains(&Kind(update)))
                }
            }
        }
    }
    #[test]
    fn widget_filters_subscribe_to_both_query_kinds() {
        use crate::{
            dispatching::UpdateFilterExt,
            types::{AllowedUpdate, Update},
        };
        let handler = dptree::entry()
            .branch(Update::filter_widget_query().endpoint(|| async {}))
            .branch(Update::filter_shared_widget_query().endpoint(|| async {}));
        let observed = handler.description().allowed_updates();
        assert_eq!(observed.len(), 2);
        assert!(observed.contains(&AllowedUpdate::WidgetQuery));
        assert!(observed.contains(&AllowedUpdate::SharedWidgetQuery));
    }

    #[tokio::test]
    async fn reported_branch_interest_matches_runtime_reachability() {
        use std::ops::ControlFlow;

        use crate::{
            dispatching::UpdateFilterExt,
            types::{AllowedUpdate, Update},
        };

        let callback: Update = serde_json::from_str(
            r#"{"update_id":1,"callback_query":{"id":"fixture",
                "from":{"id":7,"is_bot":false,"first_name":"Example"},
                "chat_instance":"fixture","data":"press"}}"#,
        )
        .unwrap();
        let message: Update = serde_json::from_str(
            r#"{"update_id":2,"message":{"message_id":1,"date":1700000000,
                "chat":{"type":"private","id":7,"first_name":"Example"},"text":"hello"}}"#,
        )
        .unwrap();

        // A branch below a filter runs only if that filter invokes its
        // continuation. A filter miss returns from the whole subtree.
        let nested = Update::filter_message()
            .branch(dptree::entry().endpoint(|| async { "message" }))
            .branch(Update::filter_callback_query().endpoint(|| async { "callback" }));
        assert_eq!(nested.description().allowed_updates(), [AllowedUpdate::Message]);
        assert!(matches!(
            nested.dispatch(dptree::deps![message.clone()]).await,
            ControlFlow::Break("message")
        ));
        assert!(matches!(
            nested.dispatch(dptree::deps![callback.clone()]).await,
            ControlFlow::Continue(_)
        ));

        // Sibling filters under an unfiltered entry do permit fallback.
        let siblings = dptree::entry()
            .branch(Update::filter_message().endpoint(|| async { "message" }))
            .branch(Update::filter_callback_query().endpoint(|| async { "callback" }));
        let observed = siblings.description().allowed_updates();
        assert_eq!(observed.len(), 2);
        assert!(observed.contains(&AllowedUpdate::Message));
        assert!(observed.contains(&AllowedUpdate::CallbackQuery));
        assert!(matches!(
            siblings.dispatch(dptree::deps![message]).await,
            ControlFlow::Break("message")
        ));
        assert!(matches!(
            siblings.dispatch(dptree::deps![callback]).await,
            ControlFlow::Break("callback")
        ));
    }
}
