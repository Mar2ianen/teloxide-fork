//! Additions to [`Bot`].
//!
//! [`Bot`]: crate::Bot
use futures::{
    future,
    stream::{self, Stream, StreamExt},
};

use crate::{prelude::*, types::*};

/// An error while iterating over a bot's Telegram Star transactions.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StarTransactionStreamError<E> {
    /// A page could not be fetched.
    #[error("failed to fetch Star transactions: {0}")]
    Request(#[source] E),
    /// The next offset does not fit in the client's `u32` request field.
    #[error("Star transaction offset exceeds u32::MAX")]
    OffsetOverflow,
}

/// Syntax sugar for [`Message`] manipulations.
///
/// [`Message`]: crate::types::Message
pub trait BotMessagesExt: Requester {
    /// This function is the same as [`Bot::forward_message`],
    /// but can take in [`Message`] to forward it.
    ///
    /// [`Bot::forward_message`]: crate::Bot::forward_message
    /// [`Message`]: crate::types::Message
    fn forward<C>(&self, to_chat_id: C, message: &Message) -> Self::ForwardMessage
    where
        C: Into<Recipient>;

    /// This function is the same as [`Bot::edit_message_live_location`],
    /// but can take in [`Message`] to edit it.
    ///
    /// [`Bot::edit_message_live_location`]: crate::Bot::edit_message_live_location
    /// [`Message`]: crate::types::Message
    fn edit_live_location(
        &self,
        message: &Message,
        latitude: f64,
        longitude: f64,
    ) -> Self::EditMessageLiveLocation;

    /// This function is the same as [`Bot::stop_message_live_location`],
    /// but can take in [`Message`] to stop the live location in it.
    ///
    /// [`Bot::stop_message_live_location`]: crate::Bot::stop_message_live_location
    /// [`Message`]: crate::types::Message
    fn stop_live_location(&self, message: &Message) -> Self::StopMessageLiveLocation;

    /// This function is the same as [`Bot::set_message_reaction`],
    /// but can take in [`Message`] to set a reaction on it.
    ///
    /// [`Bot::set_message_reaction`]: crate::Bot::set_message_reaction
    /// [`Message`]: crate::types::Message
    fn set_reaction(&self, message: &Message) -> Self::SetMessageReaction;

    /// This function is the same as [`Bot::pin_chat_message`],
    /// but can take in [`Message`] to pin it.
    ///
    /// [`Bot::pin_chat_message`]: crate::Bot::pin_chat_message
    /// [`Message`]: crate::types::Message
    fn pin(&self, message: &Message) -> Self::PinChatMessage;

    /// This function is the same as [`Bot::unpin_chat_message`],
    /// but can take in [`Message`] to unpin it.
    ///
    /// [`Bot::unpin_chat_message`]: crate::Bot::unpin_chat_message
    /// [`Message`]: crate::types::Message
    fn unpin(&self, message: &Message) -> Self::UnpinChatMessage;

    /// This function is the same as [`Bot::edit_message_text`],
    /// but can take in [`Message`] to edit it.
    ///
    /// [`Bot::edit_message_text`]: crate::Bot::edit_message_text
    /// [`Message`]: crate::types::Message
    fn edit_text<T>(&self, message: &Message, text: T) -> Self::EditMessageText
    where
        T: Into<String>;

    /// This function is the same as [`Bot::edit_message_caption`],
    /// but can take in [`Message`] to edit it.
    ///
    /// [`Bot::edit_message_caption`]: crate::Bot::edit_message_caption
    /// [`Message`]: crate::types::Message
    fn edit_caption(&self, message: &Message) -> Self::EditMessageCaption;

    /// This function is the same as [`Bot::edit_message_media`],
    /// but can take in [`Message`] to edit it.
    ///
    /// [`Bot::edit_message_media`]: crate::Bot::edit_message_media
    /// [`Message`]: crate::types::Message
    fn edit_media(&self, message: &Message, media: InputMedia) -> Self::EditMessageMedia;

    /// This function is the same as [`Bot::edit_message_reply_markup`],
    /// but can take in [`Message`] to edit it.
    ///
    /// [`Bot::edit_message_reply_markup`]: crate::Bot::edit_message_reply_markup
    /// [`Message`]: crate::types::Message
    fn edit_reply_markup(&self, message: &Message) -> Self::EditMessageReplyMarkup;

    /// This function is the same as [`Bot::stop_poll`],
    /// but can take in [`Message`] to stop the poll in it.
    ///
    /// [`Bot::stop_poll`]: crate::Bot::stop_poll
    /// [`Message`]: crate::types::Message
    fn stop_poll_message(&self, message: &Message) -> Self::StopPoll;

    /// This function is the same as [`Bot::delete_message`],
    /// but can take in [`Message`] to delete it.
    ///
    /// [`Bot::delete_message`]: crate::Bot::delete_message
    /// [`Message`]: crate::types::Message
    fn delete(&self, message: &Message) -> Self::DeleteMessage;

    /// This function is the same as [`Bot::copy_message`],
    /// but can take in [`Message`] to copy it.
    ///
    /// [`Bot::copy_messages`]: crate::Bot::copy_message
    /// [`Message`]: crate::types::Message
    fn copy<C>(&self, to_chat_id: C, message: &Message) -> Self::CopyMessage
    where
        C: Into<Recipient>;

    /// Streams Star transactions in the order returned by Telegram.
    ///
    /// The stream stops at the first empty page or error, without reporting the
    /// error. Use [`Self::try_iter_star_transactions`] to distinguish an error
    /// from normal completion.
    fn iter_star_transactions(&self) -> impl Stream<Item = StarTransaction>;

    /// Streams Star transactions in the order returned by Telegram until an
    /// empty page.
    ///
    /// After yielding any transactions from the last successful page, reports a
    /// request error or offset overflow once and terminates without retrying.
    fn try_iter_star_transactions(
        &self,
    ) -> impl Stream<Item = Result<StarTransaction, StarTransactionStreamError<Self::Err>>>;
}

impl<R> BotMessagesExt for R
where
    R: Requester,
{
    fn forward<C>(&self, to_chat_id: C, message: &Message) -> Self::ForwardMessage
    where
        C: Into<Recipient>,
    {
        self.forward_message(to_chat_id, message.chat.id, message.id)
    }

    fn edit_live_location(
        &self,
        message: &Message,
        latitude: f64,
        longitude: f64,
    ) -> Self::EditMessageLiveLocation {
        self.edit_message_live_location(message.chat.id, message.id, latitude, longitude)
    }

    fn stop_live_location(&self, message: &Message) -> Self::StopMessageLiveLocation {
        self.stop_message_live_location(message.chat.id, message.id)
    }

    fn set_reaction(&self, message: &Message) -> Self::SetMessageReaction {
        self.set_message_reaction(message.chat.id, message.id)
    }

    fn pin(&self, message: &Message) -> Self::PinChatMessage {
        self.pin_chat_message(message.chat.id, message.id)
    }

    fn unpin(&self, message: &Message) -> Self::UnpinChatMessage {
        self.unpin_chat_message(message.chat.id).message_id(message.id)
    }

    fn edit_text<T>(&self, message: &Message, text: T) -> Self::EditMessageText
    where
        T: Into<String>,
    {
        self.edit_message_text(message.chat.id, message.id, text)
    }

    fn edit_caption(&self, message: &Message) -> Self::EditMessageCaption {
        self.edit_message_caption(message.chat.id, message.id)
    }

    fn edit_media(&self, message: &Message, media: InputMedia) -> Self::EditMessageMedia {
        self.edit_message_media(message.chat.id, message.id, media)
    }

    fn edit_reply_markup(&self, message: &Message) -> Self::EditMessageReplyMarkup {
        self.edit_message_reply_markup(message.chat.id, message.id)
    }

    fn stop_poll_message(&self, message: &Message) -> Self::StopPoll {
        self.stop_poll(message.chat.id, message.id)
    }

    fn delete(&self, message: &Message) -> Self::DeleteMessage {
        self.delete_message(message.chat.id, message.id)
    }

    fn copy<C>(&self, to_chat_id: C, message: &Message) -> Self::CopyMessage
    where
        C: Into<Recipient>,
    {
        self.copy_message(to_chat_id, message.chat.id, message.id)
    }

    fn iter_star_transactions(&self) -> impl Stream<Item = StarTransaction> {
        self.try_iter_star_transactions().filter_map(|result| future::ready(result.ok()))
    }

    fn try_iter_star_transactions(
        &self,
    ) -> impl Stream<Item = Result<StarTransaction, StarTransactionStreamError<Self::Err>>> {
        stream::unfold(Some(0), move |offset| async move {
            let offset = offset?;
            let (transactions, next_offset, error) =
                match self.get_star_transactions().offset(offset).await {
                    Ok(page) if page.transactions.is_empty() => return None,
                    Ok(page) => {
                        match advance_star_transaction_offset(offset, page.transactions.len()) {
                            Some(next) => (page.transactions, Some(next), None),
                            None => (
                                page.transactions,
                                None,
                                Some(StarTransactionStreamError::OffsetOverflow),
                            ),
                        }
                    }
                    Err(error) => {
                        (Vec::new(), None, Some(StarTransactionStreamError::Request(error)))
                    }
                };
            let items = transactions.into_iter().map(Ok).chain(error.map(Err));
            Some((stream::iter(items), next_offset))
        })
        .flatten()
        .fuse()
    }
}

fn advance_star_transaction_offset(offset: u32, page_len: usize) -> Option<u32> {
    offset.checked_add(u32::try_from(page_len).ok()?)
}

#[cfg(test)]
mod tests {
    use super::advance_star_transaction_offset;

    #[test]
    fn star_transaction_offset_advances_without_wrapping() {
        assert_eq!(advance_star_transaction_offset(0, 2), Some(2));
        assert_eq!(advance_star_transaction_offset(2, 1), Some(3));
        assert_eq!(advance_star_transaction_offset(u32::MAX - 1, 1), Some(u32::MAX));
        assert_eq!(advance_star_transaction_offset(u32::MAX - 1, 2), None);
        if let Ok(too_many) = usize::try_from(u64::from(u32::MAX) + 1) {
            assert_eq!(advance_star_transaction_offset(0, too_many), None);
        }
    }
}
