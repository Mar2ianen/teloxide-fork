use futures::stream::{self, Stream, StreamExt};

use crate::{payloads::GetStarTransactionsSetters, requests::Requester, types::StarTransaction};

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

pub(super) fn iter<R: Requester>(
    requester: &R,
) -> impl Stream<Item = Result<StarTransaction, StarTransactionStreamError<R::Err>>> + use<'_, R> {
    stream::unfold(Some(0), move |offset| async move {
        let offset = offset?;
        let (transactions, next_offset, error) = match requester
            .get_star_transactions()
            .offset(offset)
            .await
        {
            Ok(page) if page.transactions.is_empty() => return None,
            Ok(page) => match advance_star_transaction_offset(offset, page.transactions.len()) {
                Some(next) => (page.transactions, Some(next), None),
                None => (page.transactions, None, Some(StarTransactionStreamError::OffsetOverflow)),
            },
            Err(error) => (Vec::new(), None, Some(StarTransactionStreamError::Request(error))),
        };
        let items = transactions.into_iter().map(Ok).chain(error.map(Err));
        Some((stream::iter(items), next_offset))
    })
    .flatten()
    .fuse()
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
