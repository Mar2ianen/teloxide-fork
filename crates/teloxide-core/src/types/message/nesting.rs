//! Shared depth model for typed Message children. Outer envelopes and opaque
//! extension values are not Message nodes.

use std::{fmt, num::NonZeroUsize};

use super::{Message, MessageKind};

/// An ordinary message-carrying edge would exceed the specified nesting limit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MessageDepthError {
    limit: NonZeroUsize,
}

impl MessageDepthError {
    pub(super) const fn new(limit: NonZeroUsize) -> Self {
        Self { limit }
    }

    /// Maximum number of typed messages allowed along one path, including the
    /// root.
    #[must_use]
    pub const fn limit(self) -> NonZeroUsize {
        self.limit
    }
}

impl fmt::Display for MessageDepthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "message nesting exceeds {} typed messages", self.limit)
    }
}

impl std::error::Error for MessageDepthError {}

/// A failed checked construction or replacement, with the original input
/// retained.
pub struct RejectedMessageValue<T> {
    reason: MessageDepthError,
    value: Box<T>,
}

impl<T> RejectedMessageValue<T> {
    pub(super) fn new(reason: MessageDepthError, value: T) -> Self {
        Self { reason, value: Box::new(value) }
    }

    /// Why the proposed value could not be attached.
    #[must_use]
    pub const fn reason(&self) -> MessageDepthError {
        self.reason
    }

    /// Recover the proposed value without cloning or discarding its contents.
    #[must_use]
    pub fn into_value(self) -> T {
        *self.value
    }
}

impl<T> fmt::Debug for RejectedMessageValue<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RejectedMessageValue")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

impl<T> fmt::Display for RejectedMessageValue<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.reason, formatter)
    }
}

impl<T> std::error::Error for RejectedMessageValue<T> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.reason)
    }
}

pub(super) fn check_kind(
    mut kind: &MessageKind,
    limit: NonZeroUsize,
) -> Result<(), MessageDepthError> {
    // All current variants expose at most one typed Message child. If a
    // future payload has several children, replace this loop with a worklist
    // rather than choosing a single path or summing sibling depths.
    for _ in 1..limit.get() {
        let Some(child) = typed_child(kind) else { return Ok(()) };
        kind = child.kind();
    }
    if typed_child(kind).is_some() {
        Err(MessageDepthError::new(limit))
    } else {
        Ok(())
    }
}

fn typed_child(kind: &MessageKind) -> Option<&Message> {
    use MessageKind::*;

    match kind {
        Common(value) => value.reply_to_message.as_deref(),
        Unknown(value) => value.common_metadata().reply_to_message.as_deref(),
        Pinned(value) => value.pinned.regular_message(),
        GiveawayCompleted(value) => value.giveaway_completed.giveaway_message.as_deref(),
        ChecklistTasksDone(value) => value.checklist_tasks_done.checklist_message.as_deref(),
        ChecklistTasksAdded(value) => value.checklist_tasks_added.checklist_message.as_deref(),
        SuggestedPostApproved(value) => {
            value.suggested_post_approved.suggested_post_message.as_deref()
        }
        SuggestedPostApprovalFailed(value) => {
            value.suggested_post_approval_failed.suggested_post_message.as_deref()
        }
        SuggestedPostDeclined(value) => {
            value.suggested_post_declined.suggested_post_message.as_deref()
        }
        SuggestedPostPaid(value) => value.suggested_post_paid.suggested_post_message.as_deref(),
        SuggestedPostRefunded(value) => {
            value.suggested_post_refunded.suggested_post_message.as_deref()
        }
        PollOptionAdded(value) => value.poll_option_added.poll_message.as_ref()?.regular_message(),
        PollOptionDeleted(value) => {
            value.poll_option_deleted.poll_message.as_ref()?.regular_message()
        }
        Giveaway(_)
        | GiveawayCreated(_)
        | GiveawayWinners(_)
        | NewChatMembers(_)
        | LeftChatMember(_)
        | NewChatTitle(_)
        | NewChatPhoto(_)
        | DeleteChatPhoto(_)
        | GroupChatCreated(_)
        | SupergroupChatCreated(_)
        | ChannelChatCreated(_)
        | MessageAutoDeleteTimerChanged(_)
        | ChatShared(_)
        | UsersShared(_)
        | Invoice(_)
        | SuccessfulPayment(_)
        | RefundedPayment(_)
        | ConnectedWebsite(_)
        | WriteAccessAllowed(_)
        | PassportData(_)
        | Dice(_)
        | ProximityAlertTriggered(_)
        | ChatBoostAdded(_)
        | ChatBackground(_)
        | CommunityChatAdded(_)
        | CommunityChatJoined(_)
        | TonWalletTransfer(_)
        | PaidMessagesWaived(_)
        | CommunityChatRemoved(_)
        | DirectMessagePriceChanged(_)
        | ForumTopicCreated(_)
        | ForumTopicEdited(_)
        | ForumTopicClosed(_)
        | ForumTopicReopened(_)
        | GeneralForumTopicHidden(_)
        | GeneralForumTopicUnhidden(_)
        | PaidMessagePriceChanged(_)
        | GiftInfo(_)
        | GiftUpgradeSent(_)
        | UniqueGiftInfo(_)
        | ChatOwnerLeft(_)
        | ChatOwnerChanged(_)
        | ManagedBotCreated(_)
        | VideoChatScheduled(_)
        | VideoChatStarted(_)
        | VideoChatEnded(_)
        | VideoChatParticipantsInvited(_)
        | WebAppData(_)
        | Empty {} => None,
    }
}
