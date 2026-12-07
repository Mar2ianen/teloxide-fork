//! Typed dependency injection for a replied-to message.

use crate::types::Message;

/// The message that the current [`Message`] replies to, injected by
/// [`Message::filter_reply_to_message_typed`] under its own type.
///
/// `dptree`'s dependency map stores values by type. Injecting the replied
/// message as a bare [`Message`] silently overwrites the original message in
/// the map (`DependencyMap::insert` replaces an existing key). The legacy
/// filter retains that behavior for existing handlers. This wrapper keeps both
/// objects injectable at once: the original message stays under [`Message`],
/// and the replied one is available under [`ReplyToMessage`].
///
/// ```
/// # use teloxide::dispatching::{MessageFilterExt, ReplyToMessage, UpdateFilterExt};
/// # use teloxide::dptree;
/// # use teloxide::types::{Message, Update};
/// let handler = dptree::entry()
///     .chain(Update::filter_message())
///     .chain(Message::filter_reply_to_message_typed())
///     .endpoint(|message: Message, reply: ReplyToMessage| async move {
///         // `message` is the update's own message; `reply` is the replied one.
///         let _ = (message, reply);
///     });
/// ```
///
/// [`Message::filter_reply_to_message_typed`]: crate::dispatching::MessageFilterExt::filter_reply_to_message_typed
#[derive(Clone, Debug, PartialEq)]
pub struct ReplyToMessage(pub Message);

impl From<ReplyToMessage> for Message {
    fn from(reply: ReplyToMessage) -> Self {
        reply.0
    }
}
