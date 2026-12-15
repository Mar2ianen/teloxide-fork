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
        // dptree's `InterestSet::merge_branch` computes
        // `observed = l.observed ∪ (l.filtered ∩ r.observed)`: the right
        // branch is only credited with kinds the left side's filter lets
        // through. That matches chain semantics, but branch semantics in
        // dptree are "try the next branch when the left one does not
        // consume the event" (a filter returning `None`/`Continue` falls
        // through to the following branch), so the right branch IS
        // reachable with kinds outside `l.filtered` — e.g. a tree headed
        // by `filter_message()` with a `filter_callback_query` branch.
        // For `allowed_updates` an over-approximation is safe (it only
        // widens the hint sent to Telegram), so credit both sides:
        // `observed = l.observed ∪ r.observed`. The `filtered` field
        // keeps dptree's branch value (`l.filtered` unchanged: whatever
        // the left side lets through is what a handler chained after
        // this branch can still observe).
        let mut observed = self.allowed.observed.clone();
        observed.extend(other.allowed.observed.iter().copied());
        Self { allowed: InterestSet { observed, filtered: self.allowed.filtered.clone() } }
    }

    fn endpoint() -> Self {
        // InterestSet's endpoint observes everything and lets nothing
        // pass through — unlike the trait default (`user_defined`, which
        // also lets everything pass, corrupting later chain merges).
        Self { allowed: HandlerDescription::endpoint() }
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
    // Filter-headed branch: the right branch is reachable even though the
    // head filter (`filter_message`) does not let callback queries
    // through, because a miss continues to the next branch. The hint must
    // therefore include CallbackQuery as well as Message (dptree's
    // `merge_branch` drops it).
    #[test]
    fn filter_headed_branch_includes_right_branch_kinds() {
        use crate::{
            dispatching::UpdateFilterExt,
            types::{AllowedUpdate, Update},
        };
        let handler = Update::filter_message()
            .branch(dptree::entry().endpoint(|| async {}))
            .branch(Update::filter_callback_query().endpoint(|| async {}));
        let observed = handler.description().allowed_updates();
        assert!(
            observed.contains(&AllowedUpdate::Message),
            "Message missing from hint: {observed:?}"
        );
        assert!(
            observed.contains(&AllowedUpdate::CallbackQuery),
            "CallbackQuery missing from hint: {observed:?}"
        );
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
}
