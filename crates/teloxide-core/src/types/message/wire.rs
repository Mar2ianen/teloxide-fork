//! The wire depth meter runs before typed message content is replayed. It is
//! not a bound on the enclosing format parser or on opaque extension values.

use std::{cell::Cell, num::NonZeroUsize};

use chrono::{DateTime, Utc};
use serde::{de, Deserialize, Deserializer};

use super::{Message, MessageDepthError, MessageKind};
use crate::types::{
    inaccessible_message_policy, Chat, DirectMessagesTopic, InaccessibleMessage,
    MaybeInaccessibleMessage, MessageId, SuggestedPostInfo, ThreadId, UniqueJsonValue, User,
};

// Draft until the common production bound is approved. The configurable
// limit exists only in unit tests; no caller can raise the eventual bound.
const RELEASE_LIMIT: Option<NonZeroUsize> = Some(super::CANDIDATE_MESSAGE_DEPTH);

thread_local! {
    static ACTIVE_DEPTH: Cell<usize> = const { Cell::new(0) };
    static DEPTH_CAPTURE: Cell<CaptureState> = const { Cell::new(CaptureState::Disabled) };
    #[cfg(test)]
    static TEST_LIMIT: Cell<Option<NonZeroUsize>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
enum CaptureState {
    Disabled,
    Active(Option<MessageDepthError>),
}

struct DepthFrame(usize);

impl Drop for DepthFrame {
    fn drop(&mut self) {
        ACTIVE_DEPTH.set(self.0);
    }
}

struct CaptureFrame(CaptureState);

impl Drop for CaptureFrame {
    fn drop(&mut self) {
        DEPTH_CAPTURE.set(self.0);
    }
}

pub(in crate::types) enum DecodeFailure<E> {
    Depth(MessageDepthError),
    Other(E),
}

fn record_depth_error(error: MessageDepthError) {
    if let CaptureState::Active(None) = DEPTH_CAPTURE.get() {
        DEPTH_CAPTURE.set(CaptureState::Active(Some(error)));
    }
}

/// Serde exposes a format-specific error, so the typed depth result takes
/// this scoped path across the internal replay. It is used only for an
/// actual failing decode; a successful decode never poisons later records.
pub(in crate::types) fn capture_depth_error<T, E>(
    decode: impl FnOnce() -> Result<T, E>,
) -> Result<T, DecodeFailure<E>> {
    let frame = CaptureFrame(DEPTH_CAPTURE.replace(CaptureState::Active(None)));
    let decoded = decode();
    let observed = DEPTH_CAPTURE.get();
    drop(frame);
    match (decoded, observed) {
        (Ok(value), _) => Ok(value),
        (Err(_), CaptureState::Active(Some(error))) => Err(DecodeFailure::Depth(error)),
        (Err(error), _) => Err(DecodeFailure::Other(error)),
    }
}

/// Convert a returning typed error at a Serde boundary. Explicit relaying
/// here (rather than on capture drop) keeps a handled nested rejection out
/// of an enclosing or later malformed record.
pub(in crate::types) fn depth_as_serde_error<E: de::Error>(error: MessageDepthError) -> E {
    record_depth_error(error);
    E::custom(error)
}

#[cfg(test)]
pub(crate) fn with_test_limit<R>(limit: NonZeroUsize, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<NonZeroUsize>);

    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_LIMIT.set(self.0);
        }
    }

    let _reset = Reset(TEST_LIMIT.replace(Some(limit)));
    f()
}

fn configured_limit() -> Option<NonZeroUsize> {
    #[cfg(test)]
    if let Some(limit) = TEST_LIMIT.get() {
        return Some(limit);
    }
    RELEASE_LIMIT
}

fn decode_message_kind<E: de::Error>(
    value: UniqueJsonValue,
    charge_node: bool,
) -> Result<MessageKind, E> {
    let Some(limit) = configured_limit().filter(|_| charge_node) else {
        return MessageKind::decode_wire_value(value.0);
    };
    let previous = ACTIVE_DEPTH.get();
    if previous >= limit.get() {
        return Err(depth_as_serde_error(MessageDepthError::new(limit)));
    }
    ACTIVE_DEPTH.set(previous + 1);
    let _frame = DepthFrame(previous);
    MessageKind::decode_wire_value(value.0)
}

// Keep all original wire names, defaults and timestamp handling. The only
// difference from direct derive is moving the existing content buffer out
// of MessageKind so the typed header can tell us whether a Maybe envelope is
// the date-zero leaf before we enter the Message budget.
#[derive(Deserialize)]
struct WireMessage {
    #[serde(flatten)]
    id: MessageId,
    #[serde(rename = "message_thread_id")]
    thread_id: Option<ThreadId>,
    direct_messages_topic: Option<DirectMessagesTopic>,
    from: Option<User>,
    sender_chat: Option<Chat>,
    sender_tag: Option<String>,
    #[serde(with = "crate::types::serde_date_from_unix_timestamp")]
    date: DateTime<Utc>,
    chat: Chat,
    #[serde(default)]
    is_topic_message: bool,
    suggested_post_info: Option<SuggestedPostInfo>,
    #[serde(default)]
    is_paid_post: bool,
    via_bot: Option<User>,
    sender_business_bot: Option<User>,
    receiver_user: Option<User>,
    ephemeral_message_id: Option<i32>,
    #[serde(flatten)]
    kind: UniqueJsonValue,
}

impl WireMessage {
    fn decode<E: de::Error>(self, charge_node: bool) -> Result<Message, E> {
        let Self {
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
            kind,
        } = self;
        // This private path constructs the value only after its typed
        // descendants have traversed the same depth gate during replay.
        Ok(Message {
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
            kind: decode_message_kind(kind, charge_node)?,
        })
    }
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Message, D::Error> {
    stacker::maybe_grow(1024 * 1024, 4 * 1024 * 1024, || {
        WireMessage::deserialize(deserializer)?.decode(true)
    })
}

pub(in crate::types) fn deserialize_maybe<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<MaybeInaccessibleMessage, D::Error> {
    stacker::maybe_grow(1024 * 1024, 4 * 1024 * 1024, || {
        let parts = WireMessage::deserialize(deserializer)?;
        let inaccessible = inaccessible_message_policy::is_inaccessible(parts.date.timestamp());
        // After the same validation previously performed by Message
        // deserialization, an inaccessible wrapper retains only ID and chat.
        // Its temporary shell is not a retained typed Message node.
        let message = parts.decode(!inaccessible)?;
        Ok(if inaccessible {
            MaybeInaccessibleMessage::Inaccessible(InaccessibleMessage {
                chat: message.chat,
                message_id: message.id,
            })
        } else {
            MaybeInaccessibleMessage::Regular(Box::new(message))
        })
    })
}

#[cfg(test)]
mod tests;
