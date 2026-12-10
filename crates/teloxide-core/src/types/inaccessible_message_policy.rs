//! Wire rule distinguishing inaccessible messages from regular ones.
//!
//! Telegram describes a deleted or otherwise inaccessible message with the same
//! object shape as a regular message whose `date` is zero, so the discriminator
//! is part of the encoded message rather than a separate field set. Both the
//! decoder and the encoder consult this policy so they cannot drift apart.

/// The `date` value Telegram uses for an inaccessible message.
pub(crate) const INACCESSIBLE_DATE: i64 = 0;

/// Returns whether a message `date` denotes an inaccessible message.
#[must_use]
pub(crate) fn is_inaccessible(timestamp: i64) -> bool {
    timestamp == INACCESSIBLE_DATE
}
