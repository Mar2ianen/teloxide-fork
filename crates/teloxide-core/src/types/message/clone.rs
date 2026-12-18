//! Iterative traversal of typed Message edges during Clone. Serialization,
//! opaque extension values and destruction retain their existing behavior.
use super::*;

impl Clone for Message {
    fn clone(&self) -> Self {
        let Some(mut leaf) = typed_child(&self.kind) else {
            return self.clone_with_kind(self.kind.clone());
        };
        // Don't allocate a worklist for the ordinary zero- or one-child case.
        let mut parents = Vec::new();
        while let Some(child) = typed_child(&leaf.kind) {
            parents.push(leaf);
            leaf = child;
        }
        let mut cloned = leaf.clone_with_kind(leaf.kind.clone());
        while let Some(parent) = parents.pop() {
            cloned = parent.clone_with_kind(clone_kind_with_child(&parent.kind, cloned));
        }
        self.clone_with_kind(clone_kind_with_child(&self.kind, cloned))
    }
}

impl Message {
    fn clone_with_kind(&self, kind: MessageKind) -> Self {
        let Message {
            id,
            thread_id,
            direct_messages_topic,
            from,
            sender_chat,
            sender_tag,
            date,
            chat,
            is_topic_message,
            suggested_post_info,
            is_paid_post,
            via_bot,
            sender_business_bot,
            receiver_user,
            ephemeral_message_id,
            kind: _,
        } = self;
        Message {
            id: *id,
            thread_id: *thread_id,
            direct_messages_topic: direct_messages_topic.clone(),
            from: from.clone(),
            sender_chat: sender_chat.clone(),
            sender_tag: sender_tag.clone(),
            date: *date,
            chat: chat.clone(),
            is_topic_message: *is_topic_message,
            suggested_post_info: suggested_post_info.clone(),
            is_paid_post: *is_paid_post,
            via_bot: via_bot.clone(),
            sender_business_bot: sender_business_bot.clone(),
            receiver_user: receiver_user.clone(),
            ephemeral_message_id: *ephemeral_message_id,
            kind,
        }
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

fn clone_kind_with_child(kind: &MessageKind, child: Message) -> MessageKind {
    use MessageKind::*;
    match kind {
        Common(common) => Common({
            let MessageCommon {
                author_signature,
                paid_star_count,
                effect_id,
                forward_origin,
                reply_to_message: _,
                external_reply,
                quote,
                reply_to_story,
                reply_to_checklist_task_id,
                reply_to_poll_option_id,
                guest_query_id,
                guest_bot_caller_user,
                guest_bot_caller_chat,
                sender_boost_count,
                edit_date,
                media_kind,
                reply_markup,
                is_automatic_forward,
                has_protected_content,
                is_from_offline,
                business_connection_id,
                api_kwargs,
            } = common;
            MessageCommon {
                author_signature: author_signature.clone(),
                paid_star_count: *paid_star_count,
                effect_id: effect_id.clone(),
                forward_origin: forward_origin.clone(),
                reply_to_message: Some(Box::new(child)),
                external_reply: external_reply.clone(),
                quote: quote.clone(),
                reply_to_story: reply_to_story.clone(),
                reply_to_checklist_task_id: *reply_to_checklist_task_id,
                reply_to_poll_option_id: reply_to_poll_option_id.clone(),
                guest_query_id: guest_query_id.clone(),
                guest_bot_caller_user: guest_bot_caller_user.clone(),
                guest_bot_caller_chat: guest_bot_caller_chat.clone(),
                sender_boost_count: *sender_boost_count,
                edit_date: *edit_date,
                media_kind: media_kind.clone(),
                reply_markup: reply_markup.clone(),
                is_automatic_forward: *is_automatic_forward,
                has_protected_content: *has_protected_content,
                is_from_offline: *is_from_offline,
                business_connection_id: business_connection_id.clone(),
                api_kwargs: api_kwargs.clone(),
            }
        }),
        Unknown(content) => Unknown(UnknownMessageContent {
            content: content.content.clone(),
            metadata: {
                let MessageCommonMetadata {
                    author_signature,
                    paid_star_count,
                    effect_id,
                    forward_origin,
                    reply_to_message: _,
                    external_reply,
                    quote,
                    reply_to_story,
                    reply_to_checklist_task_id,
                    reply_to_poll_option_id,
                    guest_query_id,
                    guest_bot_caller_user,
                    guest_bot_caller_chat,
                    sender_boost_count,
                    edit_date,
                    reply_markup,
                    is_automatic_forward,
                    has_protected_content,
                    is_from_offline,
                    business_connection_id,
                } = &content.metadata;
                MessageCommonMetadata {
                    author_signature: author_signature.clone(),
                    paid_star_count: *paid_star_count,
                    effect_id: effect_id.clone(),
                    forward_origin: forward_origin.clone(),
                    reply_to_message: Some(Box::new(child)),
                    external_reply: external_reply.clone(),
                    quote: quote.clone(),
                    reply_to_story: reply_to_story.clone(),
                    reply_to_checklist_task_id: *reply_to_checklist_task_id,
                    reply_to_poll_option_id: reply_to_poll_option_id.clone(),
                    guest_query_id: guest_query_id.clone(),
                    guest_bot_caller_user: guest_bot_caller_user.clone(),
                    guest_bot_caller_chat: guest_bot_caller_chat.clone(),
                    sender_boost_count: *sender_boost_count,
                    edit_date: *edit_date,
                    reply_markup: reply_markup.clone(),
                    is_automatic_forward: *is_automatic_forward,
                    has_protected_content: *has_protected_content,
                    is_from_offline: *is_from_offline,
                    business_connection_id: business_connection_id.clone(),
                }
            },
        }),
        Pinned(_) => Pinned(MessagePinned {
            pinned: Box::new(MaybeInaccessibleMessage::Regular(Box::new(child))),
        }),
        GiveawayCompleted(value) => GiveawayCompleted(MessageGiveawayCompleted {
            giveaway_completed: {
                let crate::types::GiveawayCompleted {
                    winner_count,
                    unclaimed_prize_count,
                    giveaway_message: _,
                    is_star_giveaway,
                } = &value.giveaway_completed;
                crate::types::GiveawayCompleted {
                    winner_count: *winner_count,
                    unclaimed_prize_count: *unclaimed_prize_count,
                    giveaway_message: Some(Box::new(child)),
                    is_star_giveaway: *is_star_giveaway,
                }
            },
        }),
        ChecklistTasksDone(value) => ChecklistTasksDone(MessageChecklistTasksDone {
            checklist_tasks_done: {
                let crate::types::ChecklistTasksDone {
                    checklist_message: _,
                    marked_as_done_task_ids,
                    marked_as_not_done_task_ids,
                } = &value.checklist_tasks_done;
                crate::types::ChecklistTasksDone {
                    checklist_message: Some(Box::new(child)),
                    marked_as_done_task_ids: marked_as_done_task_ids.clone(),
                    marked_as_not_done_task_ids: marked_as_not_done_task_ids.clone(),
                }
            },
        }),
        ChecklistTasksAdded(value) => ChecklistTasksAdded(MessageChecklistTasksAdded {
            checklist_tasks_added: {
                let crate::types::ChecklistTasksAdded { checklist_message: _, tasks } =
                    &value.checklist_tasks_added;
                crate::types::ChecklistTasksAdded {
                    checklist_message: Some(Box::new(child)),
                    tasks: tasks.clone(),
                }
            },
        }),
        SuggestedPostApproved(value) => SuggestedPostApproved(MessageSuggestedPostApproved {
            suggested_post_approved: {
                let crate::types::SuggestedPostApproved {
                    suggested_post_message: _,
                    price,
                    send_date,
                } = &value.suggested_post_approved;
                crate::types::SuggestedPostApproved {
                    suggested_post_message: Some(Box::new(child)),
                    price: price.clone(),
                    send_date: *send_date,
                }
            },
        }),
        SuggestedPostApprovalFailed(value) => {
            SuggestedPostApprovalFailed(MessageSuggestedPostApprovalFailed {
                suggested_post_approval_failed: {
                    let crate::types::SuggestedPostApprovalFailed {
                        suggested_post_message: _,
                        price,
                    } = &value.suggested_post_approval_failed;
                    crate::types::SuggestedPostApprovalFailed {
                        suggested_post_message: Some(Box::new(child)),
                        price: price.clone(),
                    }
                },
            })
        }
        SuggestedPostDeclined(value) => SuggestedPostDeclined(MessageSuggestedPostDeclined {
            suggested_post_declined: {
                let crate::types::SuggestedPostDeclined { suggested_post_message: _, comment } =
                    &value.suggested_post_declined;
                crate::types::SuggestedPostDeclined {
                    suggested_post_message: Some(Box::new(child)),
                    comment: comment.clone(),
                }
            },
        }),
        SuggestedPostPaid(value) => SuggestedPostPaid(MessageSuggestedPostPaid {
            suggested_post_paid: {
                let crate::types::SuggestedPostPaid {
                    suggested_post_message: _,
                    currency,
                    amount,
                    star_amount,
                } = &value.suggested_post_paid;
                crate::types::SuggestedPostPaid {
                    suggested_post_message: Some(Box::new(child)),
                    currency: currency.clone(),
                    amount: *amount,
                    star_amount: star_amount.clone(),
                }
            },
        }),
        SuggestedPostRefunded(value) => SuggestedPostRefunded(MessageSuggestedPostRefunded {
            suggested_post_refunded: {
                let crate::types::SuggestedPostRefunded { suggested_post_message: _, reason } =
                    &value.suggested_post_refunded;
                crate::types::SuggestedPostRefunded {
                    suggested_post_message: Some(Box::new(child)),
                    reason: reason.clone(),
                }
            },
        }),
        PollOptionAdded(value) => PollOptionAdded(MessagePollOptionAdded {
            poll_option_added: {
                let crate::types::PollOptionAdded {
                    poll_message: _,
                    option_persistent_id,
                    option_text,
                    option_text_entities,
                } = &value.poll_option_added;
                crate::types::PollOptionAdded {
                    poll_message: Some(MaybeInaccessibleMessage::Regular(Box::new(child))),
                    option_persistent_id: option_persistent_id.clone(),
                    option_text: option_text.clone(),
                    option_text_entities: option_text_entities.clone(),
                }
            },
        }),
        PollOptionDeleted(value) => PollOptionDeleted(MessagePollOptionDeleted {
            poll_option_deleted: {
                let crate::types::PollOptionDeleted {
                    poll_message: _,
                    option_persistent_id,
                    option_text,
                    option_text_entities,
                } = &value.poll_option_deleted;
                crate::types::PollOptionDeleted {
                    poll_message: Some(MaybeInaccessibleMessage::Regular(Box::new(child))),
                    option_persistent_id: option_persistent_id.clone(),
                    option_text: option_text.clone(),
                    option_text_entities: option_text_entities.clone(),
                }
            },
        }),
        _ => unreachable!("typed child must have a owning MessageKind variant"),
    }
}
