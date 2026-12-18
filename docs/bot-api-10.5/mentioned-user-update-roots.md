# Mentioned-user traversal

The [schema inventory](mentioned-user-coverage.json) reviews Message paths
reachable through the pinned Bot API schema. Reachability alone is not a promise
that the public iterator visits a path.

## Message and ChatFullInfo

[`Message::mentioned_users`](../../crates/teloxide-core/src/types/message.rs)
yields the optional direct fields in order: `from`, `via_bot`,
`sender_business_bot`, `receiver_user`, `direct_messages_topic.user`.
It then visits ordinary replies before each message's remaining sources.
Those sources are typed user forward origins, supported service events (new
or left members, the write-access inviter, proximity traveler and watcher,
and invited video-chat participants), and users from supported text and
caption entities, games and polls. The iterator is lazy and retains
duplicates.

Guest callers, checklist completion users, external replies, quote and rich
content, and nested message or user fields in skipped service events are
outside this traversal. A chat actor, bare ID, or opaque JSON value is not a
typed `User`. Following more schema paths would change observable output and
requires separate review.

[`ChatFullInfo::mentioned_users`](../../crates/teloxide-core/src/types/chat_full_info.rs)
yields the pinned message's supported users first and then `guard_bot`,
when present. This does not imply following a nested pinned-message service
event from the Message iterator.

## Update roots

The following table records the roots in
[`Update::mentioned_users`](../../crates/teloxide-core/src/types/update.rs).

| Update kind | Source before any delegated traversal |
| --- | --- |
| Message, EditedMessage, ChannelPost, EditedChannelPost, GuestMessage, BusinessMessage, EditedBusinessMessage | Message traversal |
| CallbackQuery | Query traversal |
| Poll | Poll traversal |
| MyChatMember, ChatMember | Chat-member update traversal |
| InlineQuery, WidgetQuery, SharedWidgetQuery, ChosenInlineResult, ShippingQuery, PreCheckoutQuery, PurchasedPaidMedia | `from` |
| MessageReaction, PollAnswer | Typed User actor or voter, when present |
| ChatBoost, RemovedChatBoost | Typed User in the boost source, when present |
| ChatJoinRequest | `from`, then `invite_link.creator` if the link is present |
| BusinessConnection, Subscription | `user` |
| ManagedBot | `user`, then `bot` |
| MessageReactionCount, DeletedBusinessMessages, StoppedMessageGeneration, Error, Malformed | No user yielded by this root |

This is a manual inventory, not generated coverage or a claim that every
nested service payload is traversed. A chat actor or bare ID is not a User.
For a join request, `Update::from()` still returns the requester; the traversal
preserves both occurrences when requester and creator are the same user.
