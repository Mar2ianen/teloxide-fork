use std::{
    future::IntoFuture,
    pin::Pin,
    sync::{Arc, RwLock},
};

use futures::{
    future,
    future::{ok, Ready},
    lock::{Mutex, OwnedMutexGuard, OwnedMutexLockFuture},
    task::{Context, Poll},
    Future,
};
use once_cell::sync::OnceCell;
use url::Url;

use crate::{
    payloads::GetMe,
    requests::{HasPayload, Request, Requester},
    types::*,
};

mod policy;

use policy::{drop_disposition, invalidates_cache, MutationDisposition};

#[derive(Debug)]
struct Generation<T> {
    ready: OnceCell<T>,
    initializer: Arc<Mutex<()>>,
}

impl<T> Generation<T> {
    fn new() -> Self {
        Self { ready: OnceCell::new(), initializer: Arc::new(Mutex::new(())) }
    }

    fn get(&self) -> Option<&T> {
        self.ready.get()
    }
}

/// `get_me` cache.
///
/// Bot's user is hardly ever changed, so sometimes it's reasonable to cache
/// response from `get_me` method. Concurrent cold requests share one successful
/// fetch per cache generation. A failed or cancelled fetch leaves the cache
/// empty.
///
/// Self-mutating methods invalidate the cache on every outcome that does not
/// definitively answer whether the mutation was applied — and on every error
/// outcome in general: the adaptor must stay usable with arbitrary user
/// error types it cannot classify (see [`InvalidateOnSuccess`]), so any
/// error, including a definitive Telegram refusal, is treated as
/// potentially-applied. The cost is at most one extra `getMe` after a
/// refused mutation; correctness is unaffected.
#[derive(Clone, Debug)]
pub struct CacheMe<B> {
    bot: B,
    me: Arc<RwLock<Arc<Generation<Me>>>>,
}

impl<B> CacheMe<B> {
    /// Creates new cache.
    ///
    /// Note: it's recommended to use [`RequesterExt::cache_me`] instead.
    ///
    /// [`RequesterExt::cache_me`]: crate::requests::RequesterExt::cache_me
    pub fn new(bot: B) -> CacheMe<B> {
        Self { bot, me: Arc::new(RwLock::new(Arc::new(Generation::new()))) }
    }

    /// Allows to access inner bot
    pub fn inner(&self) -> &B {
        &self.bot
    }

    /// Unwraps inner bot
    pub fn into_inner(self) -> B {
        self.bot
    }

    /// Clears the cached `get_me` result for **all clones**.
    ///
    /// In-flight `get_me` responses can still resolve for their original
    /// caller, but cannot populate the new cache generation.
    ///
    /// Returns the previous cached response, if present.
    pub fn clear(&self) -> Option<Me> {
        let mut current = self.me.write().unwrap();
        let previous = current.get().cloned();
        *current = Arc::new(Generation::new());
        previous
    }
}

macro_rules! f {
    ($m:ident $this:ident ($($arg:ident : $T:ty),*)) => {
        $this.inner().$m($($arg),*)
    };
}

macro_rules! fty {
    ($T:ident) => {
        B::$T
    };
}

impl<B> Requester for CacheMe<B>
where
    B: Requester,
{
    type Err = B::Err;

    type GetMe = CachedMeRequest<B::GetMe>;

    fn get_me(&self) -> Self::GetMe {
        CachedMeRequest(self.bot.get_me(), Arc::clone(&self.me), GetMe::new())
    }

    type SetMySettings = InvalidateMeRequest<B::SetMySettings>;

    fn set_my_settings(&self) -> Self::SetMySettings {
        InvalidateMeRequest(self.bot.set_my_settings(), Arc::clone(&self.me))
    }

    type SetMyName = InvalidateMeRequest<B::SetMyName>;

    fn set_my_name(&self) -> Self::SetMyName {
        InvalidateMeRequest(self.bot.set_my_name(), Arc::clone(&self.me))
    }

    requester_forward! {
        log_out,
        close,
        get_updates,
        set_webhook,
        delete_webhook,
        get_webhook_info,
        forward_message,
        forward_messages,
        copy_message,
        copy_messages,
        send_message,
        send_photo,
        send_live_photo,
        send_audio,
        send_document,
        send_video,
        send_animation,
        send_voice,
        send_video_note,
        send_paid_media,
        send_media_group,
        send_location,
        edit_message_live_location,
        edit_message_live_location_inline,
        stop_message_live_location,
        stop_message_live_location_inline,
        edit_message_checklist,
        send_venue,
        send_contact,
        send_poll,
        send_checklist,
        send_dice,
        send_chat_action,
        set_message_reaction,
        get_user_profile_photos,
        set_user_emoji_status,
        get_file,
        kick_chat_member,
        ban_chat_member,
        unban_chat_member,
        restrict_chat_member,
        promote_chat_member,
        set_chat_administrator_custom_title,
        ban_chat_sender_chat,
        unban_chat_sender_chat,
        set_chat_permissions,
        export_chat_invite_link,
        create_chat_invite_link,
        edit_chat_invite_link,
        create_chat_subscription_invite_link,
        edit_chat_subscription_invite_link,
        revoke_chat_invite_link,
        set_chat_photo,
        delete_chat_photo,
        set_chat_title,
        set_chat_description,
        pin_chat_message,
        unpin_chat_message,
        unpin_all_chat_messages,
        leave_chat,
        get_chat,
        get_chat_administrators,
        get_chat_members_count,
        get_chat_member_count,
        get_chat_member,
        set_chat_sticker_set,
        delete_chat_sticker_set,
        get_forum_topic_icon_stickers,
        create_forum_topic,
        edit_forum_topic,
        close_forum_topic,
        reopen_forum_topic,
        delete_forum_topic,
        unpin_all_forum_topic_messages,
        edit_general_forum_topic,
        close_general_forum_topic,
        reopen_general_forum_topic,
        hide_general_forum_topic,
        unhide_general_forum_topic,
        unpin_all_general_forum_topic_messages,
        answer_callback_query,
        get_user_chat_boosts,
        set_my_commands,
        get_business_connection,
        get_my_commands,
        get_my_name,
        set_my_description,
        get_my_description,
        set_my_short_description,
        get_my_short_description,
        set_chat_menu_button,
        get_chat_menu_button,
        set_my_default_administrator_rights,
        get_my_default_administrator_rights,
        delete_my_commands,
        answer_inline_query,
        answer_web_app_query,
        save_prepared_inline_message,
        edit_message_text,
        edit_message_text_inline,
        edit_message_caption,
        edit_message_caption_inline,
        edit_message_media,
        edit_message_media_inline,
        edit_message_reply_markup,
        edit_message_reply_markup_inline,
        stop_poll,
        approve_suggested_post,
        decline_suggested_post,
        delete_message,
        delete_messages,
        send_sticker,
        get_sticker_set,
        get_custom_emoji_stickers,
        upload_sticker_file,
        create_new_sticker_set,
        add_sticker_to_set,
        set_sticker_position_in_set,
        delete_sticker_from_set,
        replace_sticker_in_set,
        set_sticker_set_thumbnail,
        set_custom_emoji_sticker_set_thumbnail,
        set_sticker_set_title,
        delete_sticker_set,
        set_sticker_emoji_list,
        set_sticker_keywords,
        set_sticker_mask_position,
        get_available_gifts,
        send_gift,
        send_gift_chat,
        gift_premium_subscription,
        verify_user,
        verify_chat,
        remove_user_verification,
        remove_chat_verification,
        read_business_message,
        delete_business_messages,
        set_business_account_name,
        set_business_account_username,
        set_business_account_bio,
        set_business_account_profile_photo,
        remove_business_account_profile_photo,
        set_business_account_gift_settings,
        get_business_account_star_balance,
        transfer_business_account_stars,
        get_business_account_gifts,
        convert_gift_to_stars,
        upgrade_gift,
        transfer_gift,
        post_story,
        edit_story,
        delete_story,
        send_message_draft,
        get_user_profile_audios,
        set_chat_member_tag,
        get_user_personal_chat_messages,
        answer_guest_query,
        get_managed_bot_token,
        replace_managed_bot_token,
        get_managed_bot_access_settings,
        set_managed_bot_access_settings,
        set_my_profile_photo,
        remove_my_profile_photo,
        get_user_gifts,
        get_chat_gifts,
        repost_story,
        save_prepared_keyboard_button,
        delete_message_reaction,
        delete_all_message_reactions,
        send_invoice,
        create_invoice_link,
        answer_shipping_query,
        answer_pre_checkout_query,
        get_my_star_balance,
        get_star_transactions,
        refund_star_payment,
        edit_user_star_subscription,
        set_passport_data_errors,
        send_game,
        set_game_score,
        set_game_score_inline,
        get_game_high_scores,
        answer_chat_join_request_query,
        send_chat_join_request_web_app,
        edit_ephemeral_message_text,
        edit_ephemeral_message_media,
        edit_ephemeral_message_caption,
        edit_ephemeral_message_reply_markup,
        delete_ephemeral_message,
        send_rich_message,
                send_widget,
                send_shared_widget,
                answer_widget_query,
                edit_message_widget_data,
                edit_message_widget_data_inline,
                edit_shared_widget_data,
                get_chat_share_theme_backdrops,
                get_unique_gift,
                delete_business_account_gift,
        send_rich_message_draft,
        approve_chat_join_request,
        decline_chat_join_request
        => f, fty
    }
}

download_forward! {
    B
    CacheMe<B>
    { this => this.inner() }
}

#[must_use = "Requests are lazy and do nothing unless sent"]
pub struct CachedMeRequest<R: Request<Payload = GetMe>>(R, Arc<RwLock<Arc<Generation<Me>>>>, GetMe);

impl<R> Request for CachedMeRequest<R>
where
    R: Request<Payload = GetMe>,
{
    type Err = R::Err;
    type Send = Send<R>;
    type SendRef = SendRef<R>;

    fn send(self) -> Self::Send {
        // Resolve the cache generation at send time, not when constructing
        // the lazy request. This also handles requests made before clear().
        let cell = self.1.read().unwrap().clone();
        let fut = match cell.get() {
            Some(me) => future::Either::Left(ok(me.clone())),
            None => future::Either::Right(Init::new(self.0.send(), cell)),
        };
        Send(fut)
    }

    fn send_ref(&self) -> Self::SendRef {
        let cell = self.1.read().unwrap().clone();
        let fut = match cell.get() {
            Some(me) => future::Either::Left(ok(me.clone())),
            None => future::Either::Right(Init::new(self.0.send_ref(), cell)),
        };
        SendRef(fut)
    }
}

impl<R: Request<Payload = GetMe>> HasPayload for CachedMeRequest<R> {
    type Payload = GetMe;

    fn payload_mut(&mut self) -> &mut Self::Payload {
        &mut self.2
    }

    fn payload_ref(&self) -> &Self::Payload {
        &self.2
    }
}

impl<R: Request<Payload = GetMe>> IntoFuture for CachedMeRequest<R> {
    type Output = Result<Me, R::Err>;
    type IntoFuture = Send<R>;

    fn into_future(self) -> Self::IntoFuture {
        self.send()
    }
}

/// Forwards a self-mutating method and invalidates the shared cache on every
/// non-definitive outcome.
///
/// The cache is never *refreshed* from a mutation response: these methods
/// return `True`, not `Me`, so there is nothing to refresh with. Instead the
/// cached generation is dropped and the next `getMe` repopulates it from the
/// server. The cache is dropped when the mutation was confirmed applied and
/// on every error outcome — including definitive refusals, which the adaptor
/// cannot recognize without a trait bound on the bot's arbitrary error type
/// (see [`CacheMe`]). It is kept only when nothing was sent at all: a future
/// dropped before its first poll never reached the wire.
///
/// Note on cancellation: dropping the future in flight invalidates the
/// cache, but the underlying request may still complete server-side after
/// the drop. A `getMe` issued later may then observe and cache the
/// pre-mutation bot state, which stays cached until the next invalidation.
/// The adaptor cannot observe such late completions, so freshness after a
/// cancelled mutation is best-effort, not guaranteed.
#[must_use = "Requests are lazy and do nothing unless sent"]
pub struct InvalidateMeRequest<R: Request>(R, Arc<RwLock<Arc<Generation<Me>>>>);

impl<R> Request for InvalidateMeRequest<R>
where
    R: Request,
{
    type Err = R::Err;
    type Send = InvalidateOnSuccess<R::Send>;
    type SendRef = InvalidateOnSuccess<R::SendRef>;

    fn send(self) -> Self::Send {
        InvalidateOnSuccess { inner: self.0.send(), cache: self.1, started: false, resolved: false }
    }

    fn send_ref(&self) -> Self::SendRef {
        InvalidateOnSuccess {
            inner: self.0.send_ref(),
            cache: Arc::clone(&self.1),
            started: false,
            resolved: false,
        }
    }
}

impl<R: Request> HasPayload for InvalidateMeRequest<R> {
    type Payload = R::Payload;

    fn payload_mut(&mut self) -> &mut Self::Payload {
        self.0.payload_mut()
    }

    fn payload_ref(&self) -> &Self::Payload {
        self.0.payload_ref()
    }
}

impl<R> IntoFuture for InvalidateMeRequest<R>
where
    R: Request,
{
    type Output = Result<crate::requests::Output<R>, R::Err>;
    type IntoFuture = InvalidateOnSuccess<R::Send>;

    fn into_future(self) -> Self::IntoFuture {
        self.send()
    }
}

#[pin_project::pin_project(PinnedDrop)]
pub struct InvalidateOnSuccess<F> {
    #[pin]
    inner: F,
    cache: Arc<RwLock<Arc<Generation<Me>>>>,
    // Plain bools, not Cell<bool>: Cell is not Sync, which would remove Sync
    // from this publicly named future where the inner future was Sync. The
    // fields are only accessed through the pin projection, which yields
    // exclusive &mut access in poll and drop.
    started: bool,
    resolved: bool,
}

impl<F, T, E> Future for InvalidateOnSuccess<F>
where
    F: Future<Output = Result<T, E>>,
{
    type Output = Result<T, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        *this.started = true;
        match this.inner.poll(cx) {
            Poll::Ready(Ok(result)) => {
                *this.resolved = true;
                if invalidates_cache(MutationDisposition::Applied) {
                    swap_generation(this.cache);
                }
                Poll::Ready(Ok(result))
            }
            Poll::Ready(Err(error)) => {
                *this.resolved = true;
                // The future's error type is the bot's arbitrary `Err`, which
                // the adaptor cannot classify without a trait bound on every
                // `Requester` user (an API break). Every error outcome is
                // therefore treated as potentially-applied: correctness is
                // preserved universally, at the cost of one extra `getMe`
                // after a definitively refused mutation.
                if invalidates_cache(MutationDisposition::Indeterminate) {
                    swap_generation(this.cache);
                }
                Poll::Ready(Err(error))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Replaces the shared cache generation, dropping all cached responses.
fn swap_generation(cache: &RwLock<Arc<Generation<Me>>>) {
    *cache.write().unwrap() = Arc::new(Generation::new());
}

#[pin_project::pinned_drop]
impl<F> PinnedDrop for InvalidateOnSuccess<F> {
    fn drop(self: Pin<&mut Self>) {
        let this = self.project();
        if invalidates_cache(drop_disposition(*this.started, *this.resolved)) {
            swap_generation(this.cache);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `InvalidateOnSuccess` must not lose `Sync` where the inner future has
    /// it: the started/resolved flags are plain bools behind the pin
    /// projection, not `Cell<bool>` (which is not `Sync`).
    #[test]
    fn invalidate_on_success_stays_sync() {
        fn assert_sync<T: Sync>() {}
        assert_sync::<InvalidateOnSuccess<std::future::Ready<Result<u8, std::io::Error>>>>();
    }

    #[test]
    fn error_outcomes_are_treated_as_indeterminate() {
        // The adaptor cannot classify arbitrary user error types without a
        // trait bound on every `Requester` user, so any error outcome maps to
        // `Indeterminate` and invalidates the cache.
        assert!(invalidates_cache(MutationDisposition::Indeterminate));
    }
}

type ReadyMe<Err> = Ready<Result<Me, Err>>;

#[pin_project::pin_project]
pub struct Send<R: Request<Payload = GetMe>>(
    #[pin] future::Either<ReadyMe<R::Err>, Init<R::Send, Me>>,
);

impl<R: Request<Payload = GetMe>> Future for Send<R> {
    type Output = Result<Me, R::Err>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        this.0.poll(cx)
    }
}

#[pin_project::pin_project]
pub struct SendRef<R: Request<Payload = GetMe>>(
    #[pin] future::Either<ReadyMe<R::Err>, Init<R::SendRef, Me>>,
);

impl<R: Request<Payload = GetMe>> Future for SendRef<R> {
    type Output = Result<Me, R::Err>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        this.0.poll(cx)
    }
}

#[pin_project::pin_project]
struct Init<F, T> {
    // Drop the transport future before releasing the initializer slot.
    #[pin]
    request: F,
    generation: Arc<Generation<T>>,
    waiting: Option<OwnedMutexLockFuture<()>>,
    leader: Option<OwnedMutexGuard<()>>,
}

impl<F, T> Init<F, T> {
    fn new(request: F, generation: Arc<Generation<T>>) -> Self {
        let waiting = Some(Arc::clone(&generation.initializer).lock_owned());
        Self { request, generation, waiting, leader: None }
    }
}

impl<F: Future<Output = Result<T, E>>, T: Clone, E> Future for Init<F, T> {
    type Output = Result<T, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        if let Some(value) = this.generation.get() {
            // Cancel our queued lock attempt on the cached fast path.
            *this.waiting = None;
            return Poll::Ready(Ok(value.clone()));
        }
        if this.leader.is_none() {
            let waiting = this.waiting.as_mut().expect("polled after completion");
            let guard = std::task::ready!(Pin::new(waiting).poll(cx));
            *this.waiting = None;
            // A previous leader may have completed while we were queued.
            if let Some(value) = this.generation.get() {
                drop(guard);
                return Poll::Ready(Ok(value.clone()));
            }
            *this.leader = Some(guard);
        }
        let result = std::task::ready!(this.request.poll(cx))
            .map(|ok| this.generation.ready.get_or_init(|| ok).clone());
        // On error the cell remains empty. Dropping the active future also
        // returns the slot by RAII, so another waiter can run its own fetch.
        *this.leader = None;
        Poll::Ready(result)
    }
}

#[cfg(test)]
mod single_flight_tests {
    use super::*;

    #[test]
    fn cancel_releases_generation_before_waiter_polls_its_transport() {
        use std::{
            cell::Cell,
            future::{pending, poll_fn},
        };
        let generation = Arc::new(Generation::new());
        let mut leader = Box::pin(Init::new(pending::<Result<u8, ()>>(), Arc::clone(&generation)));
        let polls = Cell::new(0);
        let mut waiter = Box::pin(Init::new(
            poll_fn(|_| {
                polls.set(polls.get() + 1);
                Poll::Ready(Ok::<_, ()>(7))
            }),
            Arc::clone(&generation),
        ));
        let mut context = Context::from_waker(std::task::Waker::noop());
        assert!(leader.as_mut().poll(&mut context).is_pending());
        assert!(waiter.as_mut().poll(&mut context).is_pending());
        assert_eq!(polls.get(), 0);
        drop(leader);
        assert_eq!(waiter.as_mut().poll(&mut context), Poll::Ready(Ok(7)));
        assert_eq!(polls.get(), 1);
        assert_eq!(generation.get(), Some(&7));
    }

    #[test]
    fn cold_future_preserves_sync_when_transport_is_sync() {
        fn assert_sync<T: Sync>() {}
        assert_sync::<Init<std::future::Ready<Result<u8, ()>>, u8>>();
    }
}
