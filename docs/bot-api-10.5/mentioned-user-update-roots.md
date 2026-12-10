# Mentioned-user traversal: Update roots

The [schema inventory](mentioned-user-coverage.json) covers the listed Message
and ChatFullInfo paths. It does not check the Update-level dispatcher. The
following table records the roots in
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
