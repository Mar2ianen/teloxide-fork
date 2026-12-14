use std::{
    future::Future,
    pin::Pin,
    task::{
        self,
        Poll::{self, Ready},
    },
    time::Duration,
    vec,
};

use futures::{ready, stream::Stream};
use tokio::time::{sleep, Sleep};

use teloxide_core::errors::AsResponseParameters;

use crate::{
    backoff::{exponential_backoff_strategy, BackoffStrategy},
    requests::{HasPayload, Request, Requester},
    stop::{mk_stop_token, StopFlag, StopToken},
    types::{AllowedUpdate, Update},
    update_listeners::{assert_update_listener, AsUpdateStream, UpdateListener},
};

mod subscription;

/// Invalid long polling configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum PollingConfigError {
    /// The request limit cannot be zero.
    #[error("limit can't be 0")]
    ZeroLimit,
    /// The request limit exceeds Telegram's maximum of 100.
    #[error("maximum limit is 100, can't set limit to `{limit}`")]
    LimitTooLarge {
        /// The supplied limit.
        limit: u8,
    },
    /// The whole-second value exceeds the Bot API request field.
    #[error(
        "polling timeout is too big: {timeout:?} exceeds the maximum representable polling \
         timeout of {} seconds",
        u32::MAX
    )]
    TimeoutTooLarge {
        /// The supplied timeout.
        timeout: Duration,
    },
}

/// Builder for polling update listener.
///
/// Can be created by [`Polling::builder`].
#[non_exhaustive]
#[must_use = "`PollingBuilder` is a builder and does nothing unless used"]
pub struct PollingBuilder<R> {
    pub bot: R,
    pub timeout: Option<Duration>,
    pub limit: Option<u8>,
    pub allowed_updates: Option<Vec<AllowedUpdate>>,
    pub drop_pending_updates: bool,
    pub backoff_strategy: BackoffStrategy,
}

impl<R> PollingBuilder<R>
where
    R: Requester + Send + 'static,
    <R as Requester>::GetUpdates: Send,
{
    /// A timeout in seconds for polling.
    ///
    /// ## Note
    ///
    /// `timeout` should not be bigger than http client timeout, see
    /// [`default_reqwest_settings`] for default http client settings.
    ///
    /// [`default_reqwest_settings`]: crate::net::default_reqwest_settings
    ///
    /// ## Panics
    ///
    /// If the whole-second part of `timeout` does not fit in the Bot API
    /// `timeout` parameter (`u32::MAX` seconds). The value is rejected here
    /// (and in [`build`](Self::build) for direct field assignment) rather than
    /// in `as_stream` after a dispatcher has started (#539).
    #[track_caller]
    pub fn timeout(self, timeout: Duration) -> Self {
        if let Err(error) = validate_polling_timeout(timeout) {
            panic!("{error}");
        }
        Self { timeout: Some(timeout), ..self }
    }

    /// Limit the number of updates to be retrieved at once. Values between
    /// 1—100 are accepted.
    ///
    /// ## Panics
    ///
    /// If `limit` is 0 or greater than 100.
    #[track_caller]
    pub fn limit(self, limit: u8) -> Self {
        if let Err(error) = validate_polling_limit(limit) {
            panic!("{error}");
        }
        Self { limit: Some(limit), ..self }
    }

    /// A list of the types of updates you want to receive.
    ///
    /// ## Note
    ///
    /// `teloxide` normally (when using [`Dispatcher`] or [`repl`]s) sets this
    /// automatically via [`hint_allowed_updates`], so you rarely need to use
    /// `allowed_updates` explicitly.
    ///
    /// The stream repeats the list until it receives a successful response.
    /// After that, it omits the field so Telegram keeps the existing setting.
    /// An error does not tell us whether Telegram applied the setting.
    ///
    /// [`Dispatcher`]: crate::dispatching::Dispatcher
    /// [`repl`]: fn@crate::repl
    /// [`hint_allowed_updates`]: crate::update_listeners::UpdateListener::hint_allowed_updates
    pub fn allowed_updates(self, allowed_updates: Vec<AllowedUpdate>) -> Self {
        Self { allowed_updates: Some(allowed_updates), ..self }
    }

    /// Drops pending updates.
    ///
    /// A successful initial `get_updates(offset = -1)` is not repeated
    /// across stream recreations. If its result is unknown (transport
    /// error or cancellation after dispatch), polling resumes with
    /// ordinary requests, so pending updates may be delivered instead
    /// of dropped. Only an explicit API rejection allows another attempt.
    pub fn drop_pending_updates(self) -> Self {
        Self { drop_pending_updates: true, ..self }
    }

    /// The backoff strategy that will be used for delay calculation between
    /// reconnections caused by network errors.
    ///
    /// By default, the [`exponential_backoff_strategy`] is used.
    pub fn backoff_strategy(
        self,
        backoff_strategy: impl 'static + Send + Fn(u32) -> Duration,
    ) -> Self {
        Self { backoff_strategy: Box::new(backoff_strategy), ..self }
    }

    /// Deletes webhook if it was set up.
    pub async fn delete_webhook(self) -> Self {
        delete_webhook_if_setup(&self.bot).await;

        self
    }

    /// Returns a long polling update listener with configuration from the
    /// builder.
    ///
    /// See also: [`polling_default`], [`Polling`].
    ///
    /// # Panics
    ///
    /// If the limit is outside `1..=100` or the whole-second part of the
    /// timeout exceeds `u32::MAX`, including direct assignments to the
    /// public fields.
    #[track_caller]
    pub fn build(self) -> Polling<R> {
        match self.try_build() {
            Ok(polling) => polling,
            Err(error) => panic!("{error}"),
        }
    }

    /// Validates the current configuration, including directly assigned fields.
    ///
    /// # Errors
    ///
    /// Returns an error for a limit outside `1..=100` or a timeout whose
    /// whole-second value exceeds `u32::MAX`.
    pub fn validate(&self) -> Result<(), PollingConfigError> {
        if let Some(limit) = self.limit {
            validate_polling_limit(limit)?;
        }
        if let Some(timeout) = self.timeout {
            validate_polling_timeout(timeout)?;
        }
        Ok(())
    }

    /// Builds the polling listener without panicking on invalid configuration.
    ///
    /// # Errors
    ///
    /// Returns the same configuration error as [`Self::validate`].
    pub fn try_build(self) -> Result<Polling<R>, PollingConfigError> {
        self.validate()?;
        let Self { bot, timeout, limit, allowed_updates, drop_pending_updates, backoff_strategy } =
            self;
        let (token, flag) = mk_stop_token();
        let polling = Polling {
            bot,
            timeout,
            limit,
            allowed_updates,
            drop_pending_updates,
            flag: Some(flag),
            token,
            last_issued_offset: 0,
            initial_drop_done: false,
            backoff_strategy,
        };

        Ok(assert_update_listener(polling))
    }
}

/// Returns a long polling update listener with `timeout` of 10 seconds.
///
/// See also: [`Polling::builder`].
///
/// ## Notes
///
/// This function will automatically delete a webhook if it was set up.
pub async fn polling_default<R>(bot: R) -> Polling<R>
where
    R: Requester + Send + 'static,
    <R as Requester>::GetUpdates: Send,
{
    let polling =
        Polling::builder(bot).timeout(Duration::from_secs(10)).delete_webhook().await.build();

    assert_update_listener(polling)
}

fn validate_polling_limit(limit: u8) -> Result<(), PollingConfigError> {
    if crate::config_limits::polling_limit_valid(limit) {
        Ok(())
    } else if limit == 0 {
        Err(PollingConfigError::ZeroLimit)
    } else {
        Err(PollingConfigError::LimitTooLarge { limit })
    }
}

fn validate_polling_timeout(timeout: Duration) -> Result<(), PollingConfigError> {
    if crate::config_limits::polling_timeout_valid(timeout.as_secs()) {
        Ok(())
    } else {
        Err(PollingConfigError::TimeoutTooLarge { timeout })
    }
}

async fn delete_webhook_if_setup<R>(requester: &R)
where
    R: Requester,
{
    let webhook_info = match requester.get_webhook_info().send().await {
        Ok(ok) => ok,
        Err(e) => {
            log::error!("Failed to get webhook info: {e:?}");
            return;
        }
    };

    let is_webhook_setup = webhook_info.url.is_some();

    if is_webhook_setup {
        if let Err(e) = requester.delete_webhook().send().await {
            log::error!("Failed to delete a webhook: {e:?}");
        }
    }
}

/// A polling update listener.
///
/// ## How it works
///
/// Long polling works by repeatedly calling
/// [`Bot::get_updates`][get_updates]. If telegram has any updates, it
/// returns them immediately, otherwise it waits until either it has any
/// updates or `timeout` expires.
///
/// Each [`get_updates`][get_updates] call includes an `offset` parameter
/// equal to the latest update id + one, that allows to only receive
/// updates that has not been received before.
///
/// When telegram receives a [`get_updates`][get_updates] request with
/// `offset = N` it forgets any updates with id < `N`. When `polling`
/// listener is stopped, it sends [`get_updates`][get_updates] with
/// `timeout = 0, limit = 1` and appropriate `offset`, so future bot
/// restarts won't see updates that were already seen.
///
/// The update stream may be dropped and recreated from the same
/// [`Polling`] value: polling then resumes at `last issued update id + 1`
/// (updates still buffered in a dropped stream were never acknowledged
/// and will be delivered again), and the one-time initial
/// [`drop_pending_updates`] drop is not repeated. Obtain a fresh stop
/// token via [`UpdateListener::stop_token`] for each stream generation —
/// a token from an earlier generation does not stop a later stream
/// (#214).
///
/// [`drop_pending_updates`]: PollingBuilder::drop_pending_updates
/// [`UpdateListener::stop_token`]: UpdateListener::stop_token
///
/// Consumers of a [`Polling`] update listener then need to repeatedly call
/// [`futures::StreamExt::next`] to get the updates.
///
/// Here is an example diagram that shows these interactions between
/// consumers like [`Dispatcher`], [`Polling`] update listener and
/// telegram.
///
/// ```mermaid
/// sequenceDiagram
///     participant C as Consumer
///     participant P as Polling
///     participant T as Telegram
///
///     link C: Dispatcher @ ../struct.Dispatcher.html
///     link C: repl @ ../../fn.repl.html
///
///     C->>P: next
///
///     P->>+T: Updates? (offset = 0)
///     Note right of T: timeout
///     T->>-P: None
///
///     P->>+T: Updates? (offset = 0)
///     Note right of T: <= timeout
///     T->>-P: updates with ids [3, 4]
///
///     P->>C: update(3)
///
///     C->>P: next
///     P->>C: update(4)
///
///     C->>P: next
///
///     P->>+T: Updates? (offset = 5)
///     Note right of T: <= timeout
///     T->>-P: updates with ids [5]
///
///     C->>P: stop signal
///
///     P->>C: update(5)
///
///     C->>P: next
///
///     P->>T: *Acknowledgement of update(5)*
///     T->>P: ok
///
///     P->>C: None
/// ```
///
/// [get_updates]: crate::requests::Requester::get_updates
/// [`Dispatcher`]: crate::dispatching::Dispatcher
#[must_use = "`Polling` is an update listener and does nothing unless used"]
pub struct Polling<B: Requester> {
    bot: B,
    timeout: Option<Duration>,
    limit: Option<u8>,
    allowed_updates: Option<Vec<AllowedUpdate>>,
    drop_pending_updates: bool,
    flag: Option<StopFlag>,
    token: StopToken,
    /// Watermark: `last issued update id + 1` across stream generations.
    /// Advanced only when an update is actually yielded to the consumer
    /// (or discarded by a successful initial drop), never on receipt
    /// into the buffer — unissued buffered updates are not acknowledged.
    last_issued_offset: i64,
    /// Consumed before dispatch, so cancellation cannot re-arm a drop
    /// that might already have run on the server. An explicit rejection
    /// may re-arm it; success and unknown outcomes never do.
    initial_drop_done: bool,
    backoff_strategy: BackoffStrategy,
}

impl<R> Polling<R>
where
    R: Requester,
{
    /// Returns a builder for polling update listener.
    pub fn builder(bot: R) -> PollingBuilder<R>
    where
        R: Send + 'static,
        <R as Requester>::GetUpdates: Send,
    {
        PollingBuilder {
            bot,
            timeout: None,
            limit: None,
            allowed_updates: None,
            drop_pending_updates: false,
            backoff_strategy: Box::new(exponential_backoff_strategy),
        }
    }

    /// Prepares the stop token/flag pair for the next stream generation
    /// if none is currently prepared (#214).
    ///
    /// `as_stream` *consumes* the prepared pair; `stop_token` after a
    /// stream was dropped (or before the first stream) prepares the
    /// next pair. Tokens from earlier generations hold that generation's
    /// flag and therefore cannot stop a later stream — generation
    /// isolation by construction, with no panic path.
    fn reinit_stop_flag_if_needed(&mut self) {
        if self.flag.is_some() {
            return;
        }
        let (token, flag) = mk_stop_token();
        self.token = token;
        self.flag = Some(flag);
    }
}

#[pin_project::pin_project]
pub struct PollingStream<'a, B: Requester> {
    /// Parent structure
    polling: &'a mut Polling<B>,

    /// Whether the in-flight request is an initial destructive drop.
    in_flight_initial_drop: bool,

    /// Timeout parameter for normal `get_updates()` calls.
    timeout: Option<u32>,
    /// Configured allowed updates, retained until a successful response.
    allowed_updates: Option<Vec<AllowedUpdate>>,

    /// If this is set, return `None` from `poll_next` immediately.
    force_stop: bool,
    /// If true we've sent last `get_updates()` call for graceful shutdown.
    stopping: bool,

    /// Buffer of updates to be yielded.
    buffer: vec::IntoIter<Update>,

    /// In-flight `get_updates()` call.
    #[pin]
    in_flight: Option<<B::GetUpdates as Request>::Send>,

    /// The flag that notifies polling to stop polling.
    #[pin]
    flag: StopFlag,

    /// How long it takes to make next reconnection attempt
    #[pin]
    eepy: Option<Sleep>,

    /// Counter for network errors occured during the current series of
    /// reconnections
    error_count: u32,
}

impl<B: Requester + Send + 'static> UpdateListener for Polling<B> {
    type Err = B::Err;

    fn stop_token(&mut self) -> StopToken {
        self.reinit_stop_flag_if_needed();
        self.token.clone()
    }

    fn hint_allowed_updates(&mut self, hint: &mut dyn Iterator<Item = AllowedUpdate>) {
        // TODO: we should probably warn if there already were different allowed updates
        // before
        self.allowed_updates = Some(hint.collect());
    }
}

impl<'a, B: Requester + Send + 'a> AsUpdateStream<'a> for Polling<B> {
    type StreamErr = B::Err;
    type Stream = PollingStream<'a, B>;

    fn as_stream(&'a mut self) -> Self::Stream {
        // Validated at builder/build time (#539); saturating here as
        // a defensive fallback so this path can never panic.
        let timeout = self.timeout.map(|t| u32::try_from(t.as_secs()).unwrap_or(u32::MAX));
        let allowed_updates = self.allowed_updates.clone();

        self.reinit_stop_flag_if_needed();

        // Consume the prepared pair for this generation. A token obtained
        // earlier for this same pair remains valid for this stream; tokens
        // from previous generations hold their own flags and cannot stop
        // this stream. Callers who want to stop the new generation must
        // obtain its token via `stop_token` again (#214).
        let flag = self.flag.take().unwrap();
        PollingStream {
            polling: self,
            in_flight_initial_drop: false,
            timeout,
            allowed_updates,
            force_stop: false,
            stopping: false,
            buffer: Vec::new().into_iter(),
            in_flight: None,
            flag,
            eepy: None,
            error_count: 0,
        }
    }
}

impl<B: Requester> Stream for PollingStream<'_, B> {
    type Item = Result<Update, B::Err>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<Option<Self::Item>> {
        log::trace!("polling polling stream");
        let mut this = self.as_mut().project();

        if *this.force_stop {
            return Ready(None);
        }

        // If there are any buffered updates, return one. Issuing an
        // update advances the parent watermark (last issued id + 1);
        // buffered-but-unissued updates are never acknowledged (#214).
        if let Some(upd) = this.buffer.next() {
            this.polling.last_issued_offset = upd.id.as_offset();
            return Ready(Some(Ok(upd)));
        }

        // Check if we should stop and if so — drop in flight request,
        // we don't care about updates that happened *after* we started stopping
        //
        // N.B.: it's important to use `poll` and not `is_stopped` here,
        //       so that *this stream* is polled when the flag is set to stop
        if !*this.stopping && matches!(this.flag.poll(cx), Poll::Ready(())) {
            *this.stopping = true;

            log::trace!("dropping in-flight request");
            this.in_flight.set(None);
        }
        // Poll in-flight future until completion
        else if let Some(in_flight) = this.in_flight.as_mut().as_pin_mut() {
            let res = ready!(in_flight.poll(cx));
            log::trace!("in-flight request completed");
            let initial_drop = std::mem::take(this.in_flight_initial_drop);
            this.in_flight.set(None);
            *this.allowed_updates = subscription::after_response(
                this.allowed_updates.take(),
                res.is_ok(),
                *this.stopping,
            );

            match res {
                Ok(_) if *this.stopping => {
                    // Graceful termination is sticky, exactly like the
                    // stopping-error arm below: a consumer polling again
                    // after None must not re-issue acknowledgement
                    // requests on the wire (hunt candidate 2).
                    *this.force_stop = true;
                    return Ready(None);
                }
                Err(err) if *this.stopping => {
                    // Prevents infinite retries, see https://github.com/teloxide/teloxide/issues/496
                    *this.force_stop = true;

                    return Ready(Some(Err(err)));
                }
                Ok(updates) => {
                    // Once we got the update the backoff reconnection strategy worked
                    *this.error_count = 0;

                    if initial_drop {
                        // Successful destructive drop: discard the batch
                        // and acknowledge through its last update only
                        // (the drop's purpose), never re-derive the
                        // watermark from ordinary buffered receipts.
                        if let Some(upd) = updates.last() {
                            this.polling.last_issued_offset = upd.id.as_offset();
                        }
                    } else {
                        // Buffer only; watermark advances on yield above.
                        *this.buffer = updates.into_iter();
                    }

                    // Do not fall through to prefetch the next request
                    // here: `last_issued_offset` has not advanced past
                    // the buffered updates yet, so a request issued now
                    // would carry a stale offset and Telegram would
                    // redeliver the same batch (audit B6R-01). Yielding
                    // from the buffer first advances the watermark per
                    // update; the next request is created only once the
                    // buffer is drained, with the correct offset.
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
                }
                Err(err) => {
                    if initial_drop && err.is_api_error() {
                        // Only an explicit rejection may permit another drop.
                        this.polling.initial_drop_done = subscription::after_drop_attempt(
                            this.polling.initial_drop_done,
                            true,
                            true,
                        );
                    }
                    /*
                       In case of RetryAfter(..) error we pause the polling for the specified amount
                       of seconds.

                       Otherwise, in case of network connection lose (<https://github.com/teloxide/teloxide/issues/780>) we
                       use the backoff strategy to prevent the high CPU usage due to multiple instant reconnections
                    */
                    let delay = match err.retry_after() {
                        Some(seconds) => {
                            *this.error_count = 0;
                            seconds.duration()
                        }
                        None => {
                            let delay = (this.polling.backoff_strategy)(*this.error_count);
                            *this.error_count = this.error_count.saturating_add(1);
                            log::trace!("current error count: {}", *this.error_count);
                            delay
                        }
                    };
                    log::info!("retrying getting updates in {}s", delay.as_secs());
                    this.eepy.set(Some(sleep(delay)));

                    return Ready(Some(Err(err)));
                }
            }
        }
        // Poll eepy future until completion, needed for backoff strategy
        else if let Some(eepy) = this.eepy.as_mut().as_pin_mut() {
            ready!(eepy.poll(cx));
            log::trace!("backoff delay completed");
            this.eepy.as_mut().set(None);
        }

        let initial_drop =
            !*this.stopping && this.polling.drop_pending_updates && !this.polling.initial_drop_done;
        let (offset, limit, timeout) = match (this.stopping, initial_drop) {
            // Normal `get_updates()` call: offset is the parent watermark
            // (last issued update + 1), shared across generations.
            (false, false) => (this.polling.last_issued_offset, this.polling.limit, *this.timeout),
            // Graceful shutdown `get_updates()` call (shutdown takes priority over dropping pending
            // updates)
            //
            // When stopping we set `timeout = 0` and `limit = 1` so that `get_updates()`
            // set last seen update (offset) and return immediately
            (true, _) => {
                log::trace!("graceful shutdown `get_updates` call");
                (this.polling.last_issued_offset, Some(1), Some(0))
            }
            // Drop pending updates
            (_, true) => (-1, Some(1), Some(0)),
        };

        // Persist the attempt before calling Request::send, which may
        // dispatch eagerly in an implementation of Requester. Neither
        // dropping the stream nor cancelling its future can re-arm it.
        this.polling.initial_drop_done =
            subscription::after_drop_attempt(this.polling.initial_drop_done, initial_drop, false);
        *this.in_flight_initial_drop = initial_drop;

        let req = this
            .polling
            .bot
            .get_updates()
            .with_payload_mut(|pay| {
                pay.offset = Some(offset);
                pay.timeout = timeout;
                pay.limit = limit;
                pay.allowed_updates.clone_from(this.allowed_updates);
            })
            .send();
        this.in_flight.set(Some(req));

        // Immediately wake up to poll `self.in_flight`
        // (without this this stream becomes a zombie)
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

#[test]
#[should_panic(expected = "polling timeout is too big")]
fn huge_polling_timeout_is_rejected_by_setter() {
    let _ = Polling::builder(crate::Bot::new("TOKEN"))
        .timeout(Duration::from_secs(u64::from(u32::MAX) + 1));
}

#[test]
#[should_panic(expected = "polling timeout is too big")]
fn huge_polling_timeout_is_rejected_by_build_via_field() {
    let mut builder = Polling::builder(crate::Bot::new("TOKEN"));
    builder.timeout = Some(Duration::from_secs(u64::from(u32::MAX) + 1));
    let _ = builder.build();
}

#[test]
fn polling_is_send() {
    let bot = crate::Bot::new("TOKEN");

    let mut polling = Polling::builder(bot).build();

    assert_send(&polling);
    assert_send(&polling.as_stream());
    assert_send(&polling.stop_token());

    fn assert_send(_: &impl Send) {}
}

#[test]
#[should_panic(expected = "limit can't be 0")]
fn builder_build_rejects_directly_assigned_zero_limit() {
    let mut builder = Polling::builder(crate::Bot::new("TOKEN"));
    builder.limit = Some(0);
    let _ = builder.build();
}

#[test]
#[should_panic(expected = "maximum limit is 100")]
fn builder_build_rejects_directly_assigned_limit_above_100() {
    let mut builder = Polling::builder(crate::Bot::new("TOKEN"));
    builder.limit = Some(101);
    let _ = builder.build();
}

#[test]
#[should_panic(expected = "timeout is too big")]
fn builder_build_rejects_directly_assigned_oversized_timeout() {
    let mut builder = Polling::builder(crate::Bot::new("TOKEN"));
    builder.timeout = Some(Duration::from_secs(u32::MAX as u64 + 1));
    let _ = builder.build();
}

#[test]
fn builder_build_accepts_boundary_values() {
    let _ = Polling::builder(crate::Bot::new("TOKEN"))
        .limit(1)
        .timeout(Duration::from_secs(u32::MAX as u64))
        .build();
    let _ = Polling::builder(crate::Bot::new("TOKEN")).limit(100).build();
}
