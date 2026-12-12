use std::{fmt::Debug, sync::Arc};

use futures::future::BoxFuture;
use teloxide_core::types::ChatId;

use crate::dispatching::dialogue::Storage;

/// A dialogue storage wrapper which logs all actions performed on an underlying
/// storage.
///
/// Reports about any dialogue action via [`log::Level::Trace`].
///
/// Logging semantics are execution-based, matching the lazy futures of
/// [`Storage`]: nothing is logged (and no formatting work is done) until
/// the returned future is first polled, so a dropped unpolled future
/// leaves no trace. `get_dialogue`/`remove_dialogue` log the *attempt*
/// when polling starts; `update_dialogue` and atomic insertion log only
/// after successful completion (with the outcome), so cancellation or
/// failure never claims success. These outcome differences are
/// intentional and preserved.
pub struct TraceStorage<S> {
    inner: Arc<S>,
}

impl<S> TraceStorage<S> {
    #[must_use = "This function is pure, that is does nothing unless its output is used"]
    pub fn new(inner: Arc<S>) -> Arc<Self> {
        Arc::new(Self { inner })
    }

    #[must_use = "This function is pure, that is does nothing unless its output is used"]
    pub fn into_inner(self) -> Arc<S> {
        self.inner
    }
}

impl<S, D> Storage<D> for TraceStorage<S>
where
    D: Debug,
    S: Storage<D> + Send + Sync + 'static,
{
    type Error = <S as Storage<D>>::Error;

    fn remove_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            log::trace!("Removing dialogue #{chat_id}");
            <S as Storage<D>>::remove_dialogue(self.inner.clone(), chat_id).await
        })
    }

    fn update_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
        dialogue: D,
    ) -> BoxFuture<'static, Result<(), Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            let rendered = log::log_enabled!(log::Level::Trace).then(|| format!("{dialogue:#?}"));
            <S as Storage<D>>::update_dialogue(self.inner.clone(), chat_id, dialogue).await?;
            if let Some(rendered) = rendered {
                log::trace!("Updated a dialogue #{chat_id}: {rendered}");
            }
            Ok(())
        })
    }

    fn get_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<Option<D>, Self::Error>> {
        Box::pin(async move {
            log::trace!("Requested a dialogue #{chat_id}");
            <S as Storage<D>>::get_dialogue(self.inner.clone(), chat_id).await
        })
    }

    fn is_decode_error(&self, error: &Self::Error) -> bool {
        self.inner.is_decode_error(error)
    }

    fn observe_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
    ) -> BoxFuture<'static, Result<super::ObservedDialogue<D>, Self::Error>>
    where
        Self: Send + Sync + 'static,
        D: Send + 'static,
    {
        <S as Storage<D>>::observe_dialogue(self.inner.clone(), chat_id)
    }

    fn recover_dialogue(
        self: Arc<Self>,
        chat_id: ChatId,
        fresh: D,
        observed: super::ObservedDialogue<D>,
    ) -> BoxFuture<'static, Result<super::DialogueRecovery<D>, Self::Error>>
    where
        D: Clone + Send + 'static,
    {
        <S as Storage<D>>::recover_dialogue(self.inner.clone(), chat_id, fresh, observed)
    }
}

#[cfg(feature = "atomic-dialogue-storage")]
impl<S, D> super::AtomicStorage<D> for TraceStorage<S>
where
    D: Debug,
    S: super::AtomicStorage<D> + Send + Sync + 'static,
{
    fn insert_dialogue_if_absent(
        self: Arc<Self>,
        chat_id: ChatId,
        dialogue: D,
    ) -> BoxFuture<'static, Result<bool, Self::Error>>
    where
        D: Send + 'static,
    {
        Box::pin(async move {
            let inserted = self.inner.clone().insert_dialogue_if_absent(chat_id, dialogue).await?;
            log::trace!("Conditional dialogue insertion #{chat_id}: inserted={inserted}");
            Ok(inserted)
        })
    }
}
