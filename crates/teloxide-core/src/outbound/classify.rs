//! Scope classification helpers used by the generated [`OutboundPayload`]
//! impls.
//!
//! These functions are the single source of truth for how a payload maps
//! to an [`OutboundScope`]. They are `pub(crate)`: the generated payload
//! code calls them; the public classification surface is the
//! [`OutboundPayload`] trait.

use crate::{
    outbound::{OutboundChatKey, OutboundScope},
    types::{ChatId, EphemeralSendMode, Recipient, TargetMessage, UserId},
};

/// Scope of a `Recipient` payload field (`chat_id`): numeric ids keep
/// their signed id, channel usernames become a textual canonical identity.
pub(crate) fn scope_of_recipient(recipient: &Recipient) -> OutboundScope {
    match recipient {
        Recipient::Id(chat_id) => OutboundScope::Chat(OutboundChatKey::id(chat_id.0)),
        Recipient::ChannelUsername(username) => {
            OutboundScope::Chat(OutboundChatKey::username(username))
        }
    }
}

/// Scope of a numeric `ChatId` payload field.
pub(crate) fn chat_id_scope(chat_id: ChatId) -> OutboundScope {
    OutboundScope::Chat(OutboundChatKey::id(chat_id.0))
}

/// Scope of a numeric `UserId` payload field (`user_id`, `sender_chat_id`,
/// ...). Users get their own per-id scope, so per-user windows and
/// penalties apply to exactly one user.
pub(crate) fn user_id_scope(user_id: UserId) -> OutboundScope {
    OutboundScope::Chat(OutboundChatKey::user(user_id))
}

/// Scope of the draft-payload `chat_id: UserId` field (`send_message_draft`
/// and siblings address the draft owner, not a chat).
pub(crate) fn draft_chat_id_scope(chat_id: &UserId) -> OutboundScope {
    user_id_scope(*chat_id)
}

/// Scope of a game target: a common chat addresses the chat, an inline
/// message has no chat identity and falls back to global.
pub(crate) fn target_message_scope(target: &TargetMessage) -> OutboundScope {
    match target {
        TargetMessage::Common { chat_id, .. } => scope_of_recipient(chat_id),
        TargetMessage::Inline { .. } => OutboundScope::Global,
    }
}

/// Scope of `set_game_score.chat_id` (the schema models it as a plain
/// `u32`).
pub(crate) fn game_chat_id_scope(chat_id: u32) -> OutboundScope {
    OutboundScope::Chat(OutboundChatKey::id(chat_id as i64))
}

/// Scope of `transfer_gift.new_owner_chat_id`.
pub(crate) fn new_owner_chat_id_scope(chat_id: &ChatId) -> OutboundScope {
    chat_id_scope(*chat_id)
}

/// Canonicalizes a channel username into the identity form: strips the
/// single optional leading `@` and lower-cases (Telegram usernames are
/// case-insensitive ASCII), so `@Foo`, `foo` and `@FOO` are one chat
/// identity.
pub(crate) fn canonical_username(username: &str) -> String {
    username.strip_prefix('@').unwrap_or(username).to_ascii_lowercase()
}

/// Callback-only replies ignore chat_id, even when callers supplied it.
pub(crate) fn ephemeral_recipient_scope(
    recipient: &Option<Recipient>,
    ephemeral: &Option<crate::types::EphemeralMessageParameters>,
) -> OutboundScope {
    match EphemeralSendMode::classify(ephemeral.as_ref()) {
        EphemeralSendMode::CallbackReply => OutboundScope::Global,
        EphemeralSendMode::Chat
        | EphemeralSendMode::EmptyParameters
        | EphemeralSendMode::Receiver => {
            recipient.as_ref().map_or(OutboundScope::Global, scope_of_recipient)
        }
    }
}

/// Message addresses are an isolated fallback, not a guessed shared identity.
pub(crate) fn widget_message_scope(
    chat: &Recipient,
    message_id: crate::types::MessageId,
) -> OutboundScope {
    let chat = match chat {
        Recipient::Id(id) => OutboundChatKey::id(id.0),
        Recipient::ChannelUsername(name) => OutboundChatKey::username(name),
    };
    OutboundScope::ResourceInChat {
        resource: crate::outbound::OutboundResourceKey::widget_message(chat.clone(), message_id.0),
        chat,
    }
}

pub(crate) fn inline_widget_message_scope(id: &str) -> OutboundScope {
    OutboundScope::Resource(crate::outbound::OutboundResourceKey::inline_widget_message(id))
}

pub(crate) fn shared_widget_scope(id: &str) -> OutboundScope {
    OutboundScope::Resource(crate::outbound::OutboundResourceKey::shared_widget(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        payloads::SendMessage,
        requests::validation::{
            validate_ephemeral_send_target, InvalidValueReason, RequestFieldPath,
            RequestValidationError,
        },
        types::EphemeralMessageParameters,
    };

    #[test]
    fn wide_user_scopes_do_not_alias_numeric_chats_or_usernames() {
        use crate::outbound::WindowChatKind;

        let edge = i64::MAX as u64;
        for id in [0, 7, (1 << 52) - 1, edge] {
            assert_eq!(
                user_id_scope(UserId(id)),
                chat_id_scope(ChatId::try_from(UserId(id)).unwrap())
            );
        }
        let mut keys = std::collections::HashSet::new();
        for id in [edge + 1, edge + 2, u64::MAX - 1, u64::MAX] {
            let key = OutboundChatKey::user(UserId(id));
            assert_eq!(key.window_chat_kind(), WindowChatKind::NonChannel);
            assert!(keys.insert(key.clone()));
            assert_ne!(key, OutboundChatKey::id(i64::MAX));
            assert_ne!(key, OutboundChatKey::id(i64::MIN));
            assert_ne!(key, OutboundChatKey::id(-1));
            assert_ne!(key, OutboundChatKey::username(format!("user:{id}")));
            assert_eq!(draft_chat_id_scope(&UserId(id)), OutboundScope::Chat(key));
        }
    }

    #[test]
    fn ephemeral_validation_and_scope_match_previous_rules() {
        let cases = std::iter::once(None).chain([false, true].into_iter().flat_map(|receiver| {
            [false, true].into_iter().flat_map(move |callback| {
                [None, Some(false), Some(true)].map(|replace| {
                    Some(EphemeralMessageParameters {
                        receiver_user_id: receiver.then_some(UserId(7)),
                        callback_query_id: callback.then(|| "callback".into()),
                        replace_callback_query_message: replace,
                    })
                })
            })
        }));
        for ephemeral in cases {
            for (chat, expected_chat_scope) in [
                (None, OutboundScope::Global),
                (Some(Recipient::Id(ChatId(11))), OutboundScope::Chat(OutboundChatKey::id(11))),
                (
                    Some(Recipient::ChannelUsername("@ExampleChannel".into())),
                    OutboundScope::Chat(OutboundChatKey::username("examplechannel")),
                ),
            ] {
                let empty = ephemeral
                    .as_ref()
                    .is_some_and(|p| p.receiver_user_id.is_none() && p.callback_query_id.is_none());
                let callback_only = ephemeral
                    .as_ref()
                    .is_some_and(|p| p.receiver_user_id.is_none() && p.callback_query_id.is_some());
                let expected_validation = if empty {
                    Err(RequestValidationError::InvalidValue {
                        path: RequestFieldPath::field("ephemeral_message_parameters"),
                        reason: InvalidValueReason::MustHaveReceiverOrCallback,
                    })
                } else if chat.is_none() && !callback_only {
                    Err(RequestValidationError::InvalidValue {
                        path: RequestFieldPath::field("chat_id"),
                        reason: InvalidValueReason::MustHaveChatOrCallbackReply,
                    })
                } else {
                    Ok(())
                };
                let expected_scope =
                    if callback_only { OutboundScope::Global } else { expected_chat_scope };

                let mut payload = SendMessage::new("text");
                payload.chat_id = chat;
                payload.ephemeral_message_parameters = ephemeral.clone();
                assert_eq!(validate_ephemeral_send_target(&payload), expected_validation);
                assert_eq!(
                    ephemeral_recipient_scope(
                        &payload.chat_id,
                        &payload.ephemeral_message_parameters
                    ),
                    expected_scope
                );
            }
        }
    }
}
