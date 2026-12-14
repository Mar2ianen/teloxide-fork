use crate::{
    dispatching::{
        distribution::default_distribution_function, DefaultKey, DpHandlerDescription,
        ShutdownToken,
    },
    error_handlers::{ErrorHandler, LoggingErrorHandler},
    requests::{Request, Requester},
    stop::StopToken,
    types::{Update, UpdateId, UpdateKind},
    update_listeners::{self, UpdateListener},
};

use dptree::di::DependencyMap;
use either::Either;
use futures::{
    future::{self, BoxFuture},
    stream::FuturesUnordered,
    FutureExt as _, StreamExt as _,
};
use std::{
    any::Any,
    collections::HashMap,
    fmt::Debug,
    future::Future,
    hash::Hash,
    ops::{ControlFlow, Deref},
    panic::AssertUnwindSafe,
    pin::pin,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
};
#[cfg(feature = "update-queue-limit")]
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// A per-worker queue size outside Tokio's supported capacity.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum WorkerQueueSizeError {
    /// A channel requires at least one slot.
    #[error("worker queue size must be at least 1")]
    Zero,
    /// The requested size exceeds Tokio's semaphore capacity.
    #[error("worker queue size exceeds the Tokio channel capacity limit")]
    TooLarge,
}

/// The builder for [`Dispatcher`].
///
/// See also: ["Dispatching or
/// REPLs?"](../dispatching/index.html#dispatching-or-repls)
pub struct DispatcherBuilder<R, Err, Key> {
    bot: R,
    dependencies: DependencyMap,
    handler: Arc<UpdateHandler<Err>>,
    default_handler: DefaultHandler,
    error_handler: Arc<dyn ErrorHandler<Err> + Send + Sync>,
    worker_error_handler: Arc<dyn ErrorHandler<WorkerError> + Send + Sync>,
    ctrlc_handler: bool,
    distribution_f: fn(&Update) -> Option<Key>,
    worker_queue_size: usize,
    #[cfg(feature = "update-queue-limit")]
    update_queue_limit: Option<usize>,
}

impl<R, Err, Key> DispatcherBuilder<R, Err, Key>
where
    R: Clone + Requester + Send + Sync + 'static,
    Err: Debug + Send + Sync + 'static,
{
    /// Specifies a handler that will be called for an unhandled update.
    ///
    /// By default, it is a mere [`log::warn`] with a privacy-safe summary
    /// (update id + kind only, never the update payload; audit B5-D05).
    #[must_use]
    pub fn default_handler<H, Fut>(self, handler: H) -> Self
    where
        H: Fn(Arc<Update>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let handler = Arc::new(handler);

        Self {
            default_handler: Arc::new(move |upd| {
                let handler = Arc::clone(&handler);
                Box::pin(handler(upd))
            }),
            ..self
        }
    }

    /// Specifies a handler that will be called on a handler error.
    ///
    /// By default, it is [`LoggingErrorHandler`].
    #[must_use]
    pub fn error_handler(self, handler: Arc<dyn ErrorHandler<Err> + Send + Sync>) -> Self {
        Self { error_handler: handler, ..self }
    }

    /// Specifies a handler that will be called when the dispatcher detects an
    /// abnormal event in its worker infrastructure.
    ///
    /// The following events are reported: a handler, error-handler or
    /// default-handler panic contained inside a worker; an abnormal
    /// termination of a worker task; an update that could not be delivered
    /// to any worker; a malformed or unparsable update dropped before
    /// routing; and a distribution-function panic that made an update
    /// unroutable (audit B5-D06). Malformed/error drop events carry only
    /// the update id and size/field counts, never the payload; note the
    /// undeliverable-update event carries the full `Update` (for handler
    /// inspection/recovery), so a logging handler must not dump it
    /// verbatim (audit B5-D05 residual). Abnormal
    /// worker terminations observed during shutdown are only logged.
    ///
    /// The handler itself is invoked from a panic-safe boundary: a panic
    /// inside it is contained and logged instead of killing a worker or the
    /// dispatcher.
    ///
    /// The panic containment guarantees hold only when the crate is compiled
    /// with `panic = "unwind"` (the default); with `panic = "abort"` any
    /// panic terminates the process regardless.
    ///
    /// By default, it is [`LoggingErrorHandler`].
    #[must_use]
    pub fn worker_error_handler(
        self,
        handler: Arc<dyn ErrorHandler<WorkerError> + Send + Sync>,
    ) -> Self {
        Self { worker_error_handler: handler, ..self }
    }

    /// Specifies dependencies that can be used inside of handlers.
    ///
    /// By default, there is no dependencies.
    #[must_use]
    pub fn dependencies(self, dependencies: DependencyMap) -> Self {
        Self { dependencies, ..self }
    }

    /// Enables the `^C` handler that [`shutdown`]s dispatching.
    ///
    /// [`shutdown`]: ShutdownToken::shutdown
    #[cfg(feature = "ctrlc_handler")]
    #[must_use]
    pub fn enable_ctrlc_handler(self) -> Self {
        Self { ctrlc_handler: true, ..self }
    }

    /// Specifies size of the queue for workers.
    ///
    /// By default it's 64.
    ///
    /// ## Panics
    ///
    /// If `size` is 0 or exceeds the Tokio semaphore capacity limit
    /// ([`tokio::sync::Semaphore::MAX_PERMITS`]); checked here, at the
    /// configuration site, instead of inside `tokio::sync::mpsc::channel`
    /// when the first worker spawns.
    #[track_caller]
    #[must_use]
    pub fn worker_queue_size(self, size: usize) -> Self {
        match self.try_worker_queue_size(size) {
            Ok(builder) => builder,
            Err(error) => panic!("{error}"),
        }
    }

    /// Sets the per-worker queue size without panicking on invalid input.
    ///
    /// # Errors
    ///
    /// Returns an error when `size` is zero or exceeds
    /// [`tokio::sync::Semaphore::MAX_PERMITS`].
    pub fn try_worker_queue_size(self, size: usize) -> Result<Self, WorkerQueueSizeError> {
        if crate::config_limits::worker_queue_size_valid(size, tokio::sync::Semaphore::MAX_PERMITS)
        {
            Ok(Self { worker_queue_size: size, ..self })
        } else if size == 0 {
            Err(WorkerQueueSizeError::Zero)
        } else {
            Err(WorkerQueueSizeError::TooLarge)
        }
    }

    /// Specifies a global limit on the number of updates that are queued in
    /// worker channels or running inside handlers across all workers.
    ///
    /// **Experimental.** This builder API is opt-in: compile with the
    /// `update-queue-limit` Cargo feature to use it. The feature is disabled
    /// by default and is intentionally absent from the `full` feature set.
    ///
    /// Without a limit, the total number of such updates is unbounded: the
    /// number of workers is not bounded (one is spawned per distribution
    /// key on demand) and the default worker processes unkeyed updates
    /// without a concurrency limit. The per-worker queue bound
    /// ([`worker_queue_size`]) does not cap the total.
    ///
    /// When the limit is reached, the dispatching loop stops taking new
    /// updates from the update source until already queued or running ones
    /// finish, applying backpressure to the source. Updates for the same
    /// distribution key keep their order.
    ///
    /// The limit counts updates admitted by the dispatching loop: an update
    /// holds its permit from successful admission through delivery and
    /// processing, including error reporting for an undeliverable update.
    /// The limit is *not* a global memory cap and does not bound:
    ///
    /// - the one update the loop has already pulled from the update source but
    ///   not yet admitted (at most one at a time),
    /// - a whole batch of updates returned by a single `get_updates` request
    ///   before the loop admits them one by one,
    /// - updates buffered inside an update listener (e.g. a webhook server's
    ///   queue) before the dispatching loop sees them,
    /// - idle per-key workers spawned on demand and their channel allocations.
    ///
    /// Graceful shutdown does not discard an update already waiting for
    /// admission. It waits for capacity and proceeds with the listener's
    /// existing shutdown and drain behavior once that dispatch attempt
    /// finishes.
    ///
    /// By default there is no global limit.
    ///
    /// # Cost
    ///
    /// With the feature enabled and no limit configured, no semaphore is
    /// allocated, but every update travelling through a worker channel still
    /// carries an [`Option`]al [`tokio::sync::OwnedSemaphorePermit`]. Its
    /// size is a layout estimate — 16 bytes on 64-bit platforms, pinned by a
    /// unit test via [`std::mem::size_of`] — not a measured throughput or
    /// memory-footprint result, and it is accounted against the released
    /// unbounded dispatcher, whose channel items carry no such field. With
    /// the feature disabled, worker channel items are exactly as in the
    /// released dispatcher.
    ///
    /// [`worker_queue_size`]: DispatcherBuilder::worker_queue_size
    ///
    /// ## Panics
    /// Panics if `limit` is 0: no update could ever be queued. Panics if
    /// `limit` exceeds [`tokio::sync::Semaphore::MAX_PERMITS`]: the limit is
    /// backed by a semaphore, and a larger value could never be represented.
    #[must_use]
    #[cfg(feature = "update-queue-limit")]
    pub fn update_queue_limit(self, limit: usize) -> Self {
        assert!(
            (1..=tokio::sync::Semaphore::MAX_PERMITS).contains(&limit),
            "the update queue limit must be at least 1 and at most Semaphore::MAX_PERMITS"
        );
        Self { update_queue_limit: Some(limit), ..self }
    }

    /// Specifies the stack size available to the dispatcher.
    ///
    /// By default, it's 8 * 1024 * 1024 bytes (8 MiB).
    #[must_use]
    #[deprecated(since = "0.15.0", note = "This method is a no-op; you can just remove it.")]
    pub fn stack_size(self, _size: usize) -> Self {
        self
    }

    /// Specifies the distribution function that decides how updates are grouped
    /// before execution.
    ///
    /// ## Update grouping
    ///
    /// When [`Dispatcher`] receives updates, it runs dispatching tree
    /// (handlers) concurrently. This means that multiple updates can be
    /// processed at the same time.
    ///
    /// However, this is not always convenient. For example, if you have global
    /// state, then you may want to process some updates sequentially, to
    /// prevent state inconsistencies.
    ///
    /// This is why `teloxide` allows grouping updates. Updates for which the
    /// distribution function `f` returns the same "distribution key" `K` will
    /// be run in sequence (while still being processed concurrently with the
    /// updates with different distribution keys).
    ///
    /// Updates for which `f` returns `None` will always be processed in
    /// parallel.
    ///
    /// ## Default distribution function
    ///
    /// By default the distribution function is equivalent to `|upd|
    /// upd.chat().map(|chat| chat.id)`, so updates from the same chat will be
    /// processed sequentially.
    ///
    /// This pair nicely with dialogue system, which has state attached to
    /// chats.
    ///
    /// ## Examples
    ///
    /// Grouping updates by user who caused this update to happen:
    ///
    /// ```
    /// use teloxide::{dispatching::Dispatcher, dptree, Bot};
    ///
    /// let bot = Bot::new("TOKEN");
    /// let handler = dptree::entry() /* ... */;
    /// let dp = Dispatcher::builder(bot, handler)
    ///     .distribution_function(|upd| upd.from().map(|user| user.id))
    ///     .build();
    /// # let _: Dispatcher<_, (), _> = dp;
    /// ```
    ///
    /// Not grouping updates at all, always processing updates concurrently:
    ///
    /// ```
    /// use teloxide::{dispatching::Dispatcher, dptree, Bot};
    ///
    /// let bot = Bot::new("TOKEN");
    /// let handler = dptree::entry() /* ... */;
    /// let dp = Dispatcher::builder(bot, handler).distribution_function(|_| None::<()>).build();
    /// # let _: Dispatcher<_, (), _> = dp;
    /// ```
    #[must_use]
    pub fn distribution_function<K>(
        self,
        f: fn(&Update) -> Option<K>,
    ) -> DispatcherBuilder<R, Err, K>
    where
        K: Hash + Eq,
    {
        let Self {
            bot,
            dependencies,
            handler,
            default_handler,
            error_handler,
            worker_error_handler,
            ctrlc_handler,
            distribution_f: _,
            worker_queue_size,
            #[cfg(feature = "update-queue-limit")]
            update_queue_limit,
        } = self;

        DispatcherBuilder {
            bot,
            dependencies,
            handler,
            default_handler,
            error_handler,
            worker_error_handler,
            ctrlc_handler,
            distribution_f: f,
            worker_queue_size,
            #[cfg(feature = "update-queue-limit")]
            update_queue_limit,
        }
    }

    /// Constructs [`Dispatcher`].
    ///
    /// ## Panics
    /// This function will panic at run-time if [`dptree`] fails to type-check
    /// the provided handler. An appropriate error message will be emitted.
    #[must_use]
    pub fn build(self) -> Dispatcher<R, Err, Key> {
        let Self {
            bot,
            dependencies,
            handler,
            default_handler,
            error_handler,
            worker_error_handler,
            distribution_f,
            worker_queue_size,
            #[cfg(feature = "update-queue-limit")]
            update_queue_limit,
            ctrlc_handler,
        } = self;

        dptree::type_check(
            handler.sig(),
            &dependencies,
            &[
                dptree::Type::of::<R>(),
                dptree::Type::of::<teloxide_core::types::Update>(),
                dptree::Type::of::<teloxide_core::types::Me>(),
            ],
        );

        // If the `ctrlc_handler` feature is not enabled, don't emit a warning.
        let _ = ctrlc_handler;

        let dp = Dispatcher {
            bot,
            dependencies,
            handler,
            default_handler,
            error_handler,
            worker_error_handler,
            #[cfg(test)]
            worker_factory: None,
            state: ShutdownToken::new(),
            #[cfg(feature = "ctrlc_handler")]
            ctrlc_task: None,
            distribution_f,
            worker_queue_size,
            #[cfg(feature = "update-queue-limit")]
            update_limit: update_queue_limit.map(|limit| Arc::new(Semaphore::new(limit))),
            #[cfg(all(test, feature = "update-queue-limit"))]
            admission_attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            workers: HashMap::new(),
            default_worker: None,
            current_number_of_active_workers: Default::default(),
            max_number_of_active_workers: Default::default(),
        };

        #[cfg(feature = "ctrlc_handler")]
        {
            if ctrlc_handler {
                let mut dp = dp;
                dp.setup_ctrlc_handler_inner();
                return dp;
            }
        }

        dp
    }
}

/// The base for update dispatching.
///
/// ## Update grouping
///
/// `Dispatcher` generally processes updates concurrently. However, by default,
/// updates from the same chat are processed sequentially. Learn more about
/// [update grouping].
///
/// See also: ["Dispatching or
/// REPLs?"](../dispatching/index.html#dispatching-or-repls)
///
/// [update grouping]: DispatcherBuilder#update-grouping
pub struct Dispatcher<R, Err, Key> {
    bot: R,
    dependencies: DependencyMap,

    handler: Arc<UpdateHandler<Err>>,
    default_handler: DefaultHandler,

    distribution_f: fn(&Update) -> Option<Key>,
    worker_queue_size: usize,
    #[cfg(feature = "update-queue-limit")]
    update_limit: Option<Arc<Semaphore>>,
    /// Test-only deterministic admission-attempt counter: incremented in
    /// `process_update` right before the admission attempt. Kept on the
    /// dispatcher instance so that a test observes only its own loop even
    /// when the test binary runs suites in parallel.
    #[cfg(all(test, feature = "update-queue-limit"))]
    admission_attempts: Arc<std::sync::atomic::AtomicUsize>,
    current_number_of_active_workers: Arc<AtomicU32>,
    max_number_of_active_workers: Arc<AtomicU32>,
    // Tokio TX channel parts associated with chat IDs that consume updates sequentially.
    workers: HashMap<Key, Worker>,
    // The default TX part that consume updates concurrently.
    default_worker: Option<Worker>,

    error_handler: Arc<dyn ErrorHandler<Err> + Send + Sync>,
    worker_error_handler: Arc<dyn ErrorHandler<WorkerError> + Send + Sync>,
    #[cfg(test)]
    worker_factory: Option<fn(WorkerDeps<Err>) -> Worker>,

    #[cfg(feature = "ctrlc_handler")]
    ctrlc_task: Option<AbortCtrlcOnDrop>,
    state: ShutdownToken,
}

/// An update together with the permit that counts it against the global
/// queued/running limit (see [`DispatcherBuilder::update_queue_limit`]).
///
/// The permit is released when the update is no longer queued or running:
/// it is dropped after the handler completes (including a contained handler
/// panic), when the worker task processing the update is cancelled, or when
/// the update is reported undeliverable.
///
/// With the `update-queue-limit` feature disabled the permit field does not
/// exist and the channel item is exactly the released dispatcher's update.
struct UpdateWithPermit {
    update: Update,
    #[cfg(feature = "update-queue-limit")]
    permit: Option<OwnedSemaphorePermit>,
}

/// Receiver shared between a worker task and its successor: when a
/// worker task dies (abort/panic), the buffered updates in the channel
/// must survive for the respawned successor instead of being dropped
/// with the receiver (audit B5-D02).
type SharedReceiver = Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<UpdateWithPermit>>>;

struct Worker {
    tx: tokio::sync::mpsc::Sender<UpdateWithPermit>,
    rx: SharedReceiver,
    handle: WorkerHandle,
    is_waiting: Arc<AtomicBool>,
    /// Set (with `finished_notify` notified) when the worker task's
    /// future is dropped for any reason (completion, abort, panic).
    /// Lets a pending send race worker termination without borrowing
    /// the handle (audit B5-D02 full-channel case).
    finished_flag: Arc<AtomicBool>,
    finished_notify: Arc<tokio::sync::Notify>,
}

/// Drop guard held by every worker task future: marks the worker
/// finished exactly once when the task ends, however it ends.
struct FinishedGuard {
    flag: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
}

impl Drop for FinishedGuard {
    fn drop(&mut self) {
        self.flag.store(true, Ordering::Relaxed);
        self.notify.notify_waiters();
    }
}

async fn wait_worker_finished(flag: Arc<AtomicBool>, notify: Arc<tokio::sync::Notify>) {
    loop {
        if flag.load(Ordering::Relaxed) {
            return;
        }
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if flag.load(Ordering::Relaxed) {
            return;
        }
        notified.await;
    }
}

// TODO: it is allowed to return message as response on telegram request in
// webhooks, so we can allow this too. See more there: https://core.telegram.org/bots/api#making-requests-when-getting-updates

/// A handler that processes updates from Telegram.
pub type UpdateHandler<Err> = dptree::Handler<'static, Result<(), Err>, DpHandlerDescription>;

type DefaultHandler = Arc<dyn Fn(Arc<Update>) -> BoxFuture<'static, ()> + Send + Sync>;

impl<R, Err> Dispatcher<R, Err, DefaultKey>
where
    R: Requester + Clone + Send + Sync + 'static,
    Err: Send + Sync + 'static,
{
    /// Constructs a new [`DispatcherBuilder`] with `bot` and `handler`.
    #[must_use]
    pub fn builder(bot: R, handler: UpdateHandler<Err>) -> DispatcherBuilder<R, Err, DefaultKey>
    where
        Err: Debug,
    {
        const DEFAULT_WORKER_QUEUE_SIZE: usize = 64;

        DispatcherBuilder {
            bot,
            dependencies: DependencyMap::new(),
            handler: Arc::new(handler),
            default_handler: Arc::new(|upd| {
                log::warn!("{}", summarize_unhandled_update(&upd));
                Box::pin(async {})
            }),
            error_handler: LoggingErrorHandler::new(),
            worker_error_handler: LoggingErrorHandler::new(),
            ctrlc_handler: false,
            worker_queue_size: DEFAULT_WORKER_QUEUE_SIZE,
            #[cfg(feature = "update-queue-limit")]
            update_queue_limit: None,
            distribution_f: default_distribution_function,
        }
    }
}

impl<R, Err, Key> Dispatcher<R, Err, Key>
where
    R: Requester + Clone + Send + Sync + 'static,
    Err: Send + Sync + 'static,
    Key: Hash + Eq + Clone + Send,
{
    /// Starts your bot with the default parameters.
    ///
    /// The default parameters are a long polling update listener and log all
    /// errors produced by this listener.
    ///
    /// Each time a handler is invoked, [`Dispatcher`] adds the following
    /// dependencies (in addition to those passed to
    /// [`DispatcherBuilder::dependencies`]):
    ///
    ///  - Your bot passed to [`Dispatcher::builder`];
    ///  - An update from Telegram;
    ///  - [`crate::types::Me`] (can be used in [`HandlerExt::filter_command`]).
    ///
    /// [`HandlerExt::filter_command`]: crate::dispatching::HandlerExt::filter_command
    pub async fn dispatch(&mut self)
    where
        R: Requester + Clone,
        <R as Requester>::GetUpdates: Send,
    {
        let listener = update_listeners::polling_default(self.bot.clone()).await;
        let error_handler =
            LoggingErrorHandler::with_custom_text("An error from the update listener");

        self.dispatch_with_listener(listener, error_handler).await;
    }

    /// Starts your bot with custom `update_listener` and
    /// `update_listener_error_handler`.
    ///
    /// This method adds the same dependencies as [`Dispatcher::dispatch`].
    pub async fn dispatch_with_listener<'a, UListener, Eh>(
        &'a mut self,
        update_listener: UListener,
        update_listener_error_handler: Arc<Eh>,
    ) where
        UListener: UpdateListener + Send + 'a,
        Eh: ErrorHandler<UListener::Err> + Send + Sync + 'a,
        UListener::Err: Debug,
    {
        self.try_dispatch_with_listener(update_listener, update_listener_error_handler)
            .await
            .expect("Couldn't prepare dispatching context")
    }

    /// Same as `dispatch_with_listener` but returns a `Err(_)` instead of
    /// panicking when the initial telegram api call (`get_me`) fails.
    ///
    /// Starts your bot with custom `update_listener` and
    /// `update_listener_error_handler`.
    ///
    /// This method adds the same dependencies as [`Dispatcher::dispatch`].
    ///
    /// With the `workers` feature on Emscripten, run this future on a
    /// Tokio `LocalRuntime` or inside a Tokio
    /// [`LocalSet`](tokio::task::LocalSet). Own the Dispatcher in the request
    /// and drop it on cancellation. Dispatcher workers normally drain before
    /// return; dropping their owning handles on cancellation schedules an
    /// abort for any outstanding Dispatcher tasks.
    pub async fn try_dispatch_with_listener<'a, UListener, Eh>(
        &'a mut self,
        mut update_listener: UListener,
        update_listener_error_handler: Arc<Eh>,
    ) -> Result<(), R::Err>
    where
        UListener: UpdateListener + Send + 'a,
        Eh: ErrorHandler<UListener::Err> + Send + Sync + 'a,
        UListener::Err: Debug,
    {
        // FIXME: there should be a way to check if dependency is already inserted
        let me = self.bot.get_me().send().await?;
        self.dependencies.insert(me);
        self.dependencies.insert(self.bot.clone());

        let description = self.handler.description();
        let allowed_updates = description.allowed_updates();
        log::debug!("hinting allowed updates: {allowed_updates:?}");
        update_listener.hint_allowed_updates(&mut allowed_updates.into_iter());

        let stop_token = Some(update_listener.stop_token());
        self.start_listening(update_listener, update_listener_error_handler, stop_token).await;

        Ok(())
    }

    async fn start_listening<'a, UListener, Eh>(
        &'a mut self,
        mut update_listener: UListener,
        update_listener_error_handler: Arc<Eh>,
        mut stop_token: Option<StopToken>,
    ) where
        UListener: UpdateListener + 'a,
        Eh: ErrorHandler<UListener::Err> + 'a,
        UListener::Err: Debug,
    {
        self.state.start_dispatching();
        struct EndCancelledCycle(crate::dispatching::ShutdownToken);

        impl Drop for EndCancelledCycle {
            fn drop(&mut self) {
                self.0.cancelled();
            }
        }

        // A graceful cycle reaches done(); dropping a running cycle instead
        // releases admitted shutdown waiters without implying a worker drain.
        let _end_cancelled_cycle = EndCancelledCycle(self.state.clone());

        let stream = update_listener.as_stream();
        tokio::pin!(stream);

        loop {
            self.remove_inactive_workers_if_needed().await;

            // A recorded stop wins over the next update even when the
            // listener is always ready: the canonical state is checked
            // synchronously before the stream is polled at all, so an eager
            // listener cannot starve the shutdown observation.
            if stop_token.is_some() && self.state.is_shutting_down() {
                log::debug!("Start shutting down dispatching...");
                stop_token.take().expect("the stop token is present").stop();
                // The stop has been requested; the listener winds down from
                // here. The rest of the stream is awaited directly: the stop
                // observation is level-triggered, so re-selecting it would
                // resolve immediately on every remaining iteration and spin
                // this loop hot.
                while let Some(upd) = stream.next().await {
                    self.process_update(upd, &update_listener_error_handler).await;
                    self.remove_inactive_workers_if_needed().await;
                }
                break;
            }

            // The stop observation is the first select operand, so a stop
            // recorded before this poll is observed before the next update
            // is taken; an update already taken is still processed.
            let res = future::select(pin!(self.state.wait_for_changes()), stream.next())
                .map(either)
                .await
                .map_either(|l| l.0, |r| r.0);

            match res {
                Either::Left(()) => continue,
                Either::Right(upd) => match upd {
                    Some(upd) => self.process_update(upd, &update_listener_error_handler).await,
                    None => break,
                },
            }
        }

        self.await_workers_shutdown().await;

        self.state.done();
    }

    async fn process_update<LErr, LErrHandler>(
        &mut self,
        update: Result<Update, LErr>,
        err_handler: &Arc<LErrHandler>,
    ) where
        LErrHandler: ErrorHandler<LErr>,
    {
        let upd = match update {
            Ok(upd) => upd,
            Err(err) => {
                // A panicking listener error handler must not terminate the
                // dispatcher. The handler is invoked inside the containment
                // boundary so that a synchronous panic before the future is
                // returned is caught as well.
                let handler = Arc::clone(err_handler);
                let result = AssertUnwindSafe(async move {
                    handler.handle_error(err).await;
                })
                .catch_unwind()
                .await;
                if let Err(payload) = result {
                    let message = panic_message(payload);
                    log::error!(
                        "The update listener error handler panicked: {}",
                        message.as_deref().unwrap_or("unknown panic payload")
                    );
                }
                return;
            }
        };

        match &upd.kind {
            UpdateKind::Malformed(raw) => {
                log::error!(
                    "Cannot parse update {:?} ({} raw bytes quarantined; payload omitted from logs). \
                     This may be a bug in teloxide-core; please open an issue here: \
                     https://github.com/teloxide/teloxide/issues.",
                    upd.id,
                    raw.raw_len_bytes(),
                );
                // Audit B5-D06: quarantined drops are reported through
                // the error policy (id + size only, never the payload).
                report_worker_error(
                    &self.worker_error_handler,
                    WorkerError::MalformedUpdate {
                        update_id: upd.id,
                        raw_len_bytes: raw.raw_len_bytes(),
                    },
                )
                .await;
                return;
            }
            UpdateKind::Error(raw) => {
                let raw_fields = raw.as_object().map_or(0, serde_json::Map::len);
                log::error!(
                    "Cannot parse update {:?} ({} raw fields retained; payload omitted from logs). \
                     This may be a bug in teloxide-core; please open an issue here: \
                     https://github.com/teloxide/teloxide/issues.",
                    upd.id,
                    raw_fields,
                );
                report_worker_error(
                    &self.worker_error_handler,
                    WorkerError::ErrorUpdate { update_id: upd.id, raw_field_count: raw_fields },
                )
                .await;
                return;
            }
            _ => {}
        }

        let key = match std::panic::catch_unwind(AssertUnwindSafe(|| (self.distribution_f)(&upd))) {
            Ok(key) => key,
            Err(payload) => {
                // A panicking distribution function must not terminate the
                // dispatcher; the unroutable update is dropped.
                let message = panic_message(payload);
                log::error!(
                    "The distribution function panicked while routing update {:?}: {}; the update \
                     was dropped",
                    upd.id,
                    message.as_deref().unwrap_or("unknown panic payload"),
                );
                // Audit B5-D06: unroutable drops reach the error policy.
                report_worker_error(
                    &self.worker_error_handler,
                    WorkerError::DistributionPanicked { update_id: upd.id, message },
                )
                .await;
                return;
            }
        };

        // Test-only deterministic admission-attempt signal: the update has
        // been pulled from the source, classified and routed, and the loop
        // is about to attempt its admission (blocking on the global limit
        // here if the semaphore is exhausted). Compiled only for the
        // feature's tests; the backpressure test uses it to prove that a
        // backpressured update was actually pulled instead of inferring it
        // from the absence of handler runs.
        #[cfg(all(test, feature = "update-queue-limit"))]
        self.admission_attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);

        // Acquire the global queued/running permit before queueing the
        // update. When the limit is reached this blocks the dispatching
        // loop, applying backpressure to the update source. The permit
        // travels with the update and is released when it is no longer
        // queued or running.
        #[cfg(feature = "update-queue-limit")]
        let item = {
            let permit = match &self.update_limit {
                Some(semaphore) => Some(
                    semaphore
                        .clone()
                        .acquire_owned()
                        .await
                        .expect("the update limit semaphore is never closed"),
                ),
                None => None,
            };
            UpdateWithPermit { update: upd, permit }
        };
        #[cfg(not(feature = "update-queue-limit"))]
        let item = UpdateWithPermit { update: upd };

        match self.try_dispatch_update(key.clone(), item).await {
            Ok(()) => {}
            Err(boxed) => {
                let (item, first_termination) = *boxed;
                // The worker task died; the retry below spawns a fresh worker.
                match self.try_dispatch_update(key, item).await {
                    Ok(()) => {
                        // The fresh worker accepted the update; report the
                        // death of the original worker through the dispatcher
                        // error policy.
                        report_worker_error(
                            &self.worker_error_handler,
                            WorkerError::WorkerTerminated { termination: first_termination },
                        )
                        .await;
                    }
                    Err(boxed) => {
                        let (item, retry_termination) = *boxed;
                        // The replacement worker also stopped before accepting
                        // the update. Report the undeliverable update through
                        // the dispatcher error policy instead of panicking.
                        // Dropping the item releases its queued/running permit.
                        #[cfg(feature = "update-queue-limit")]
                        let UpdateWithPermit { update, permit } = item;
                        #[cfg(not(feature = "update-queue-limit"))]
                        let UpdateWithPermit { update } = item;
                        report_worker_error(
                            &self.worker_error_handler,
                            WorkerError::UpdateUndeliverable {
                                update: Box::new(update),
                                first_termination,
                                retry_termination,
                            },
                        )
                        .await;
                        #[cfg(feature = "update-queue-limit")]
                        drop(permit);
                    }
                }
            }
        }
    }

    /// Sends an update to the worker responsible for `key`, spawning the worker
    /// on demand.
    ///
    /// If the worker task died (its channel is closed), the update is returned
    /// back along with the reason the task stopped, so that the caller can
    /// spawn a fresh worker and retry the dispatch.
    async fn try_dispatch_update(
        &mut self,
        key: Option<Key>,
        item: UpdateWithPermit,
    ) -> Result<(), Box<(UpdateWithPermit, WorkerTermination)>> {
        // A pending send can be cancelled. Keep ownership of the worker in
        // the dispatcher until a closed channel is actually observed.
        match key.as_ref() {
            Some(key) => {
                if !self.workers.contains_key(key) {
                    self.workers.insert(key.clone(), self.new_worker());
                }
            }
            None => {
                if self.default_worker.is_none() {
                    self.default_worker = Some(self.new_default_worker());
                }
            }
        }

        // Audit B5-D02: with the receiver shared into the dispatcher,
        // the channel no longer closes when the worker task dies, so
        // death is detected via the handle before sending. The
        // successor inherits the same channel (buffered updates are
        // preserved in order); the caller retries the current item
        // and reports the termination exactly as on the send-error
        // path below.
        let (tx, finished_flag, finished_notify) = match key.as_ref() {
            Some(key) => {
                let worker = self.workers.get(key).expect("worker was inserted just above");
                (
                    worker.tx.clone(),
                    Arc::clone(&worker.finished_flag),
                    Arc::clone(&worker.finished_notify),
                )
            }
            None => {
                let worker = self.default_worker.as_ref().expect("worker was inserted just above");
                (
                    worker.tx.clone(),
                    Arc::clone(&worker.finished_flag),
                    Arc::clone(&worker.finished_notify),
                )
            }
        };
        if finished_flag.load(Ordering::Relaxed) {
            let dead = match &key {
                Some(key) => self.workers.remove(key).expect("worker is registered"),
                None => self.default_worker.take().expect("worker is registered"),
            };
            let Worker { tx, rx, handle, .. } = dead;
            // Register the successor (inheriting the channel and its
            // buffered updates) BEFORE awaiting the dead handle: the
            // await is a cancellation point, and a cancelled dispatch
            // must not drop the frame-local dead worker — with it the
            // shared receiver and every buffered update — leaving the
            // key unregistered. The dead future is in teardown (its
            // finished guard dropped) and never polls recv again; the
            // shared receiver lock serializes any residual holder.
            let successor = self.respawn_worker(tx, rx, key.is_some());
            match &key {
                Some(key) => {
                    self.workers.insert(key.clone(), successor);
                }
                None => self.default_worker = Some(successor),
            }
            let termination = await_worker_termination(handle).await;
            return Err(Box::new((item, termination)));
        }

        // Race the send against worker termination: with a full
        // channel the send stays pending, and because the shared
        // receiver keeps the channel open after the task dies, a
        // plain send would hang forever. `reserve()` (not `send`) is
        // raced so the item itself is not consumed/lost when the
        // termination branch wins; biased polling checks termination
        // first when both are ready. Termination is observed via the
        // task's finished flag/Notify (no borrow of the worker), so
        // the respawn below can mutate the registry.
        tokio::select! {
            biased;
            _ = wait_worker_finished(Arc::clone(&finished_flag), Arc::clone(&finished_notify)) => {
                let dead = match &key {
                    Some(key) => self.workers.remove(key).expect("worker is registered"),
                    None => self.default_worker.take().expect("worker is registered"),
                };
                let Worker { tx, rx, handle, .. } = dead;
                // Successor registered before the termination await,
                // exactly as in the finished-flag pre-check above: a
                // cancellation at this await must not strand the key
                // without a worker or drop the buffered channel.
                let successor = self.respawn_worker(tx, rx, key.is_some());
                match &key {
                    Some(key) => {
                        self.workers.insert(key.clone(), successor);
                    }
                    None => self.default_worker = Some(successor),
                }
                let termination = await_worker_termination(handle).await;
                Err(Box::new((item, termination)))
            }
            permit = tx.reserve() => match permit {
                Ok(permit) => {
                    permit.send(item);
                    Ok(())
                }
                Err(_closed) => {
                    let worker = match &key {
                        Some(key) => self.workers.remove(key).expect("worker is registered"),
                        None => self.default_worker.take().expect("worker is registered"),
                    };
                    // The channel is closed, which means the worker task has
                    // terminated. Learn why it stopped so that the caller can
                    // spawn a fresh worker and retry the dispatch. The item's
                    // permit is kept for the retry, so the update stays counted
                    // against the global limit until it is delivered or reported
                    // undeliverable. As in the branches above, the successor
                    // is registered before the termination await so a
                    // cancellation there cannot strand the key workerless.
                    let Worker { tx, rx, handle, .. } = worker;
                    let successor = self.respawn_worker(tx, rx, key.is_some());
                    match &key {
                        Some(key) => {
                            self.workers.insert(key.clone(), successor);
                        }
                        None => self.default_worker = Some(successor),
                    }
                    let termination = await_worker_termination(handle).await;
                    Err(Box::new((item, termination)))
                }
            },
        }
    }

    fn new_worker(&self) -> Worker {
        #[cfg(test)]
        if let Some(factory) = self.worker_factory {
            return factory(self.worker_deps());
        }

        spawn_worker(
            self.worker_deps(),
            Arc::clone(&self.current_number_of_active_workers),
            Arc::clone(&self.max_number_of_active_workers),
            self.worker_queue_size,
            None,
        )
    }

    fn new_default_worker(&self) -> Worker {
        #[cfg(test)]
        if let Some(factory) = self.worker_factory {
            return factory(self.worker_deps());
        }

        spawn_default_worker(self.worker_deps(), self.worker_queue_size, None)
    }

    /// Spawns a successor for a dead worker, inheriting its channel
    /// (sender + shared receiver) so buffered updates survive the
    /// respawn in order (audit B5-D02). The test factory, when
    /// installed, keeps its fresh-channel simulation semantics.
    fn respawn_worker(
        &self,
        tx: tokio::sync::mpsc::Sender<UpdateWithPermit>,
        rx: SharedReceiver,
        keyed: bool,
    ) -> Worker {
        #[cfg(test)]
        if let Some(factory) = self.worker_factory {
            return factory(self.worker_deps());
        }
        if keyed {
            spawn_worker(
                self.worker_deps(),
                Arc::clone(&self.current_number_of_active_workers),
                Arc::clone(&self.max_number_of_active_workers),
                self.worker_queue_size,
                Some((tx, rx)),
            )
        } else {
            spawn_default_worker(self.worker_deps(), self.worker_queue_size, Some((tx, rx)))
        }
    }

    fn worker_deps(&self) -> WorkerDeps<Err> {
        WorkerDeps {
            dependencies: Arc::new(self.dependencies.clone()),
            handler: Arc::clone(&self.handler),
            default_handler: Arc::clone(&self.default_handler),
            error_handler: Arc::clone(&self.error_handler),
            worker_error_handler: Arc::clone(&self.worker_error_handler),
        }
    }

    /// Overrides worker spawning in tests so that deterministic failures can
    /// be injected. Not present in production builds.
    #[cfg(test)]
    fn set_worker_factory(&mut self, factory: fn(WorkerDeps<Err>) -> Worker) {
        self.worker_factory = Some(factory);
    }

    async fn remove_inactive_workers_if_needed(&mut self) {
        let workers = self.workers.len();
        let max = self.max_number_of_active_workers.load(Ordering::Relaxed) as usize;

        if workers <= max {
            return;
        }

        self.remove_inactive_workers().await;
    }

    #[inline(never)] // Cold function.
    async fn remove_inactive_workers(&mut self) {
        let mut handles: FuturesUnordered<_> = self
            .workers
            .iter()
            .filter(|(_, worker)| {
                worker.tx.capacity() == self.worker_queue_size
                    && worker.is_waiting.load(Ordering::Relaxed)
            })
            .map(|(k, _)| k)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .map(|key| {
                let Worker { tx, handle, .. } = self.workers.remove(&key).unwrap();

                // Close channel, worker should stop almost immediately
                // (it's been supposedly waiting on the channel)
                drop(tx);

                join_idle_worker(handle)
            })
            .collect();

        while let Some(result) = handles.next().await {
            // We must wait for worker to stop anyway, even though it should stop
            // immediately. This helps in case if we've checked that the worker
            // is waiting in between it received the update and set the flag.
            match worker_termination_from_result(result) {
                WorkerTermination::Finished => {}
                termination => {
                    // Abnormal terminations are reported through the dispatcher
                    // error policy to keep the contract that every abnormal
                    // worker termination is reported.
                    report_worker_error(
                        &self.worker_error_handler,
                        WorkerError::WorkerTerminated { termination },
                    )
                    .await;
                }
            }
        }
    }

    /// Awaits the termination of all workers, logging abnormal terminations
    /// instead of panicking.
    async fn await_workers_shutdown(&mut self) {
        let handles = self
            .workers
            .drain()
            .map(|(_chat_id, worker)| worker.handle)
            .chain(self.default_worker.take().map(|worker| worker.handle))
            .collect::<FuturesUnordered<_>>();

        handles
            .for_each(|result| async {
                match worker_termination_from_result(result) {
                    WorkerTermination::Finished => {}
                    termination => {
                        log::error!(
                            "A worker task ended abnormally during shutdown: {termination}"
                        );
                    }
                }
            })
            .await;
    }

    /// Returns a shutdown token, which can later be used to
    /// [`ShutdownToken::shutdown`].
    pub fn shutdown_token(&self) -> ShutdownToken {
        self.state.clone()
    }
}

#[cfg(feature = "ctrlc_handler")]
struct AbortCtrlcOnDrop(tokio::task::JoinHandle<()>);

#[cfg(feature = "ctrlc_handler")]
impl Drop for AbortCtrlcOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(feature = "ctrlc_handler")]
impl<R, Err, Key> Dispatcher<R, Err, Key> {
    fn setup_ctrlc_handler_inner(&mut self) {
        self.ctrlc_task = Some(spawn_ctrlc_handler(self.state.clone(), tokio::signal::ctrl_c));
    }
}

#[cfg(feature = "ctrlc_handler")]
fn spawn_ctrlc_handler<F, Fut>(token: ShutdownToken, mut signal: F) -> AbortCtrlcOnDrop
where
    F: FnMut() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = std::io::Result<()>> + Send + 'static,
{
    AbortCtrlcOnDrop(tokio::spawn(async move {
        loop {
            signal().await.expect("Failed to listen for ^C");
            match token.shutdown() {
                Ok(f) => {
                    log::info!("^C received, trying to shutdown the dispatcher...");
                    f.await;
                    log::info!("dispatcher is shutdown...");
                }
                Err(_) => {
                    log::info!("^C received, the dispatcher isn't running, ignoring the signal")
                }
            }
        }
    }))
}

/// The handler-related dependencies shared by dispatcher workers.
struct WorkerDeps<Err> {
    dependencies: Arc<DependencyMap>,
    handler: Arc<UpdateHandler<Err>>,
    default_handler: DefaultHandler,
    error_handler: Arc<dyn ErrorHandler<Err> + Send + Sync>,
    worker_error_handler: Arc<dyn ErrorHandler<WorkerError> + Send + Sync>,
}

#[path = "workers_owner.rs"]
mod workers_owner;

#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
type WorkerHandle = tokio::task::JoinHandle<()>;

// spawn_local can target the host LocalRuntime even inside a LocalSet.
// Keep the abort guard with the handle as ownership passes from the worker
// map to a pending send or the shutdown drain; dropping a plain JoinHandle
// in any of those locations would detach the task into the host runtime.
#[cfg(all(target_os = "emscripten", feature = "workers"))]
struct WorkerHandle(Option<tokio::task::JoinHandle<()>>);

#[cfg(all(target_os = "emscripten", feature = "workers"))]
impl WorkerHandle {
    fn release(&mut self, end: workers_owner::WorkerEnd) {
        if let Some(handle) = workers_owner::release_worker(&mut self.0, end) {
            handle.abort();
        }
    }
}

#[cfg(all(target_os = "emscripten", feature = "workers"))]
impl Future for WorkerHandle {
    type Output = Result<(), tokio::task::JoinError>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let handle = self.0.as_mut().expect("completed worker handle must not be polled again");
        let result = std::pin::Pin::new(handle).poll(cx);
        if result.is_ready() {
            self.release(workers_owner::WorkerEnd::Joined);
        }
        result
    }
}

#[cfg(all(target_os = "emscripten", feature = "workers"))]
impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.release(workers_owner::WorkerEnd::Abandoned);
    }
}

#[cfg(all(test, target_os = "emscripten", feature = "workers"))]
impl Deref for WorkerHandle {
    type Target = tokio::task::JoinHandle<()>;

    fn deref(&self) -> &Self::Target {
        self.0.as_ref().expect("worker handle is still owned")
    }
}

fn spawn_task(future: impl Future<Output = ()> + Send + 'static) -> WorkerHandle {
    #[cfg(all(target_os = "emscripten", feature = "workers"))]
    {
        WorkerHandle(Some(tokio::task::spawn_local(future)))
    }
    #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
    {
        tokio::spawn(future)
    }
}

fn spawn_worker<Err>(
    deps: WorkerDeps<Err>,
    current_number_of_active_workers: Arc<AtomicU32>,
    max_number_of_active_workers: Arc<AtomicU32>,
    queue_size: usize,
    channel: Option<(tokio::sync::mpsc::Sender<UpdateWithPermit>, SharedReceiver)>,
) -> Worker
where
    Err: Send + Sync + 'static,
{
    // Audit B5-D02: the receiver is shared with the dispatcher so a
    // successor worker inherits buffered updates after this task dies.
    let (tx, rx_shared) = match channel {
        Some(pair) => pair,
        None => {
            let (tx, rx) = tokio::sync::mpsc::channel::<UpdateWithPermit>(queue_size);
            (tx, Arc::new(tokio::sync::Mutex::new(rx)))
        }
    };
    let is_waiting = Arc::new(AtomicBool::new(true));
    let is_waiting_local = Arc::clone(&is_waiting);
    let finished_flag = Arc::new(AtomicBool::new(false));
    let finished_notify = Arc::new(tokio::sync::Notify::new());

    let deps = Arc::new(deps);

    let rx_task = Arc::clone(&rx_shared);
    let guard =
        FinishedGuard { flag: Arc::clone(&finished_flag), notify: Arc::clone(&finished_notify) };
    let handle = spawn_task(async move {
        let _guard = guard;
        while let Some(item) = {
            let mut rx = rx_task.lock().await;
            rx.recv().await
        } {
            is_waiting_local.store(false, Ordering::Relaxed);
            let _active_worker = ActiveWorkerGuard::new(
                &current_number_of_active_workers,
                &max_number_of_active_workers,
            );

            let deps = Arc::clone(&deps);
            let handler = Arc::clone(&deps.handler);
            let default_handler = Arc::clone(&deps.default_handler);
            let error_handler = Arc::clone(&deps.error_handler);
            let worker_error_handler = Arc::clone(&deps.worker_error_handler);

            // Catch panics per update so that a panicking handler cannot
            // terminate the worker task together with the queued updates.
            // The item's permit is held for the duration of processing and
            // released afterwards; if this task is cancelled mid-processing,
            // the permit is released when the task future is dropped.
            #[cfg(feature = "update-queue-limit")]
            let UpdateWithPermit { update, permit } = item;
            #[cfg(not(feature = "update-queue-limit"))]
            let UpdateWithPermit { update } = item;
            handle_update_catching_panics(
                update,
                Arc::clone(&deps.dependencies),
                handler,
                default_handler,
                error_handler,
                worker_error_handler,
                #[cfg(feature = "update-queue-limit")]
                permit,
            )
            .await;

            is_waiting_local.store(true, Ordering::Relaxed);
        }
    });

    Worker { tx, rx: rx_shared, handle, is_waiting, finished_flag, finished_notify }
}

fn spawn_default_worker<Err>(
    deps: WorkerDeps<Err>,
    queue_size: usize,
    channel: Option<(tokio::sync::mpsc::Sender<UpdateWithPermit>, SharedReceiver)>,
) -> Worker
where
    Err: Send + Sync + 'static,
{
    // Audit B5-D02: see `spawn_worker` — shared receiver survives the
    // task so a successor drains buffered updates in order.
    let (tx, rx_shared) = match channel {
        Some(pair) => pair,
        None => {
            let (tx, rx) = tokio::sync::mpsc::channel::<UpdateWithPermit>(queue_size);
            (tx, Arc::new(tokio::sync::Mutex::new(rx)))
        }
    };

    let deps = Arc::new(deps);

    let stream = futures::stream::unfold(rx_shared.clone(), |rx| async move {
        let item = {
            let mut guard = rx.lock().await;
            guard.recv().await
        };
        item.map(|item| (item, rx))
    });
    let finished_flag = Arc::new(AtomicBool::new(false));
    let finished_notify = Arc::new(tokio::sync::Notify::new());
    let finished_guard =
        FinishedGuard { flag: Arc::clone(&finished_flag), notify: Arc::clone(&finished_notify) };
    let handle = spawn_task(async move {
        let _guard = finished_guard;
        stream
            .for_each_concurrent(None, move |item| {
                let deps = Arc::clone(&deps);
                let handler = Arc::clone(&deps.handler);
                let default_handler = Arc::clone(&deps.default_handler);
                let error_handler = Arc::clone(&deps.error_handler);
                let worker_error_handler = Arc::clone(&deps.worker_error_handler);

                async move {
                    // Catch panics per update so that a panicking handler cannot
                    // cancel the sibling updates processed concurrently by this
                    // worker. The item's permit is held for the duration of
                    // processing and released afterwards.
                    #[cfg(feature = "update-queue-limit")]
                    let UpdateWithPermit { update, permit } = item;
                    #[cfg(not(feature = "update-queue-limit"))]
                    let UpdateWithPermit { update } = item;
                    handle_update_catching_panics(
                        update,
                        Arc::clone(&deps.dependencies),
                        handler,
                        default_handler,
                        error_handler,
                        worker_error_handler,
                        #[cfg(feature = "update-queue-limit")]
                        permit,
                    )
                    .await;
                }
            })
            .await;
    });

    Worker {
        tx,
        rx: rx_shared,
        handle,
        is_waiting: Arc::new(AtomicBool::new(true)),
        finished_flag,
        finished_notify,
    }
}

/// Which phase of [`handle_update`] panicked (audit B5-D12): panics are
/// contained and tagged per phase so an error-handler or default-handler
/// panic is not misreported as a handler panic.
#[derive(Clone, Copy)]
enum PanicPhase {
    Handler,
    ErrorHandler,
    DefaultHandler,
}

async fn handle_update<Err>(
    update: Update,
    deps: Arc<DependencyMap>,
    handler: Arc<UpdateHandler<Err>>,
    default_handler: DefaultHandler,
    error_handler: Arc<dyn ErrorHandler<Err> + Send + Sync>,
) -> Result<(), (PanicPhase, Option<String>)>
where
    Err: Send + Sync + 'static,
{
    let mut deps = deps.deref().clone();
    deps.insert(update);

    let flow = match AssertUnwindSafe(handler.dispatch(deps)).catch_unwind().await {
        Ok(flow) => flow,
        Err(payload) => return Err((PanicPhase::Handler, panic_message(payload))),
    };
    match flow {
        ControlFlow::Break(Ok(())) => Ok(()),
        ControlFlow::Break(Err(err)) => {
            let eh = Arc::clone(&error_handler);
            match AssertUnwindSafe(async move { eh.handle_error(err).await }).catch_unwind().await {
                Ok(()) => Ok(()),
                Err(payload) => Err((PanicPhase::ErrorHandler, panic_message(payload))),
            }
        }
        ControlFlow::Continue(deps) => {
            let update = deps.get();
            // The handler call itself is inside the async block so a
            // synchronous panic in the handler prologue (before the
            // future is returned) is phase-tagged too (B5-D12 review).
            match AssertUnwindSafe(async move { (default_handler)(update).await })
                .catch_unwind()
                .await
            {
                Ok(()) => Ok(()),
                Err(payload) => Err((PanicPhase::DefaultHandler, panic_message(payload))),
            }
        }
    }
}

/// Runs [`handle_update`], containing any handler panic inside the worker
/// task and reporting it through the dispatcher error policy.
async fn handle_update_catching_panics<Err>(
    update: Update,
    deps: Arc<DependencyMap>,
    handler: Arc<UpdateHandler<Err>>,
    default_handler: DefaultHandler,
    error_handler: Arc<dyn ErrorHandler<Err> + Send + Sync>,
    worker_error_handler: Arc<dyn ErrorHandler<WorkerError> + Send + Sync>,
    // Counts the update against the global queued/running limit for as long
    // as this future is alive; dropped together with it, including on a
    // contained handler panic.
    #[cfg(feature = "update-queue-limit")] _permit: Option<OwnedSemaphorePermit>,
) where
    Err: Send + Sync + 'static,
{
    let update_id = update.id;

    // Phase panics are tagged inside `handle_update` (audit B5-D12); the
    // outer catch remains as residual containment for panics outside the
    // three phases (dependency cloning/insertion) and is attributed to
    // the handler phase.
    let result =
        AssertUnwindSafe(handle_update(update, deps, handler, default_handler, error_handler))
            .catch_unwind()
            .await;

    let phase_error = match result {
        Ok(Ok(())) => None,
        Ok(Err((phase, message))) => Some((phase, message)),
        Err(payload) => Some((PanicPhase::Handler, panic_message(payload))),
    };
    if let Some((phase, message)) = phase_error {
        let error = match phase {
            PanicPhase::Handler => WorkerError::HandlerPanicked { update_id, message },
            PanicPhase::ErrorHandler => WorkerError::ErrorHandlerPanicked { update_id, message },
            PanicPhase::DefaultHandler => {
                WorkerError::DefaultHandlerPanicked { update_id, message }
            }
        };
        report_worker_error(&worker_error_handler, error).await;
    }
}

/// Reports an abnormal worker event through the dispatcher error policy,
/// containing any panic raised by the policy itself so that it cannot kill a
/// worker or the dispatcher.
async fn report_worker_error(
    worker_error_handler: &Arc<dyn ErrorHandler<WorkerError> + Send + Sync>,
    error: WorkerError,
) {
    let error_message = error.to_string();
    let handler = Arc::clone(worker_error_handler);

    let result =
        AssertUnwindSafe(async move { handler.handle_error(error).await }).catch_unwind().await;

    if let Err(payload) = result {
        let message = panic_message(payload);
        log::error!(
            "The dispatcher worker error handler panicked while handling \"{error_message}\": {}",
            message.as_deref().unwrap_or("unknown panic payload")
        );
    }
}

/// An RAII guard tracking the number of worker tasks currently processing an
/// update. The counter is decremented on drop, including during unwinding.
struct ActiveWorkerGuard {
    current: Arc<AtomicU32>,
}

impl ActiveWorkerGuard {
    fn new(current: &Arc<AtomicU32>, max: &Arc<AtomicU32>) -> Self {
        let count = current.fetch_add(1, Ordering::Relaxed) + 1;
        max.fetch_max(count, Ordering::Relaxed);
        Self { current: Arc::clone(current) }
    }
}

impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        self.current.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Extracts the message of a panic payload.
///
/// Known payload types (strings) are consumed without leaking. An unknown
/// payload is leaked instead of dropped: its destructor could panic, and a
/// panic while unwinding would abort the whole process, escaping the panic
/// containment of the caller.
fn panic_message(payload: Box<dyn Any + Send>) -> Option<String> {
    let payload = match payload.downcast::<String>() {
        Ok(message) => return Some(*message),
        Err(payload) => payload,
    };

    match payload.downcast::<&'static str>() {
        Ok(message) => Some((*message).to_owned()),
        Err(payload) => {
            std::mem::forget(payload);
            None
        }
    }
}

/// Privacy-safe one-line summary of an unhandled update for the default
/// log line (audit B5-D05): update id + kind tag only — never message
/// text, user/chat payloads or any other update contents, which a full
/// `Debug` dump would leak into logs by default.
fn summarize_unhandled_update(upd: &Update) -> String {
    use teloxide_core::types::UpdateKind;
    let kind = match &upd.kind {
        UpdateKind::Message(_) => "message",
        UpdateKind::EditedMessage(_) => "edited_message",
        UpdateKind::ChannelPost(_) => "channel_post",
        UpdateKind::EditedChannelPost(_) => "edited_channel_post",
        UpdateKind::GuestMessage(_) => "guest_message",
        UpdateKind::BusinessConnection(_) => "business_connection",
        UpdateKind::BusinessMessage(_) => "business_message",
        UpdateKind::EditedBusinessMessage(_) => "edited_business_message",
        UpdateKind::DeletedBusinessMessages(_) => "deleted_business_messages",
        UpdateKind::ManagedBot(_) => "managed_bot",
        UpdateKind::Subscription(_) => "subscription",
        UpdateKind::MessageReaction(_) => "message_reaction",
        UpdateKind::MessageReactionCount(_) => "message_reaction_count",
        UpdateKind::InlineQuery(_) => "inline_query",
        UpdateKind::ChosenInlineResult(_) => "chosen_inline_result",
        UpdateKind::CallbackQuery(_) => "callback_query",
        UpdateKind::ShippingQuery(_) => "shipping_query",
        UpdateKind::PreCheckoutQuery(_) => "pre_checkout_query",
        UpdateKind::PurchasedPaidMedia(_) => "purchased_paid_media",
        UpdateKind::Poll(_) => "poll",
        UpdateKind::PollAnswer(_) => "poll_answer",
        UpdateKind::MyChatMember(_) => "my_chat_member",
        UpdateKind::ChatMember(_) => "chat_member",
        UpdateKind::ChatJoinRequest(_) => "chat_join_request",
        UpdateKind::ChatBoost(_) => "chat_boost",
        UpdateKind::RemovedChatBoost(_) => "removed_chat_boost",
        UpdateKind::StoppedMessageGeneration(_) => "stopped_message_generation",
        UpdateKind::WidgetQuery(_) => "widget_query",
        UpdateKind::SharedWidgetQuery(_) => "shared_widget_query",
        UpdateKind::Error(_) => "error_update",
        UpdateKind::Malformed(_) => "malformed_update",
    };
    format!("Unhandled update {} ({kind})", upd.id.0)
}

/// The reason a dispatcher worker task stopped.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WorkerTermination {
    /// The worker task panicked while processing an update.
    Panicked { message: Option<String> },
    /// The worker task was aborted, for example because the Tokio runtime was
    /// shut down.
    Cancelled,
    /// The worker task finished without an error.
    Finished,
}

impl std::fmt::Display for WorkerTermination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Panicked { message: Some(message) } => write!(f, "panicked: {message}"),
            Self::Panicked { message: None } => f.write_str("panicked"),
            Self::Cancelled => f.write_str("was cancelled"),
            Self::Finished => f.write_str("finished without an error"),
        }
    }
}

/// An abnormal event detected by the dispatcher around its worker
/// infrastructure.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum WorkerError {
    /// A handler panic was contained inside a worker; the worker keeps
    /// processing the queued updates.
    HandlerPanicked {
        /// The update whose handler panicked.
        update_id: UpdateId,
        /// The panic message, if it could be extracted from the payload.
        message: Option<String>,
    },
    /// The error handler panicked while reporting a handler error; the
    /// panic was contained inside the worker (audit B5-D12).
    ErrorHandlerPanicked {
        /// The update whose handling produced the error.
        update_id: UpdateId,
        /// The panic message, if it could be extracted from the payload.
        message: Option<String>,
    },
    /// The default handler panicked for an update no handler matched;
    /// the panic was contained inside the worker (audit B5-D12).
    DefaultHandlerPanicked {
        /// The update the default handler panicked on.
        update_id: UpdateId,
        /// The panic message, if it could be extracted from the payload.
        message: Option<String>,
    },
    /// An update arrived quarantined (malformed) and was dropped without
    /// reaching a handler. Only the id and raw size are reported; the
    /// payload is never included (audit B5-D06).
    MalformedUpdate {
        /// The quarantined update's id.
        update_id: UpdateId,
        /// Size of the retained raw payload in bytes.
        raw_len_bytes: usize,
    },
    /// An update arrived in the error-preserving fallback form and was
    /// dropped without reaching a handler. Only the id and the
    /// top-level field count are reported, never the payload
    /// (audit B5-D06).
    ErrorUpdate {
        /// The dropped update's id.
        update_id: UpdateId,
        /// Number of top-level fields in the retained raw value
        /// (0 when it is not a JSON object).
        raw_field_count: usize,
    },
    /// The distribution function panicked while routing an update; the
    /// unroutable update was dropped (audit B5-D06).
    DistributionPanicked {
        /// The update that could not be routed.
        update_id: UpdateId,
        /// The panic message, if it could be extracted from the payload.
        message: Option<String>,
    },
    /// A worker task terminated abnormally; the dispatcher keeps dispatching
    /// with a fresh worker.
    WorkerTerminated {
        /// The reason the worker task stopped.
        termination: WorkerTermination,
    },
    /// An update could not be delivered to any worker: the original worker
    /// task died and the freshly spawned replacement also stopped before
    /// accepting the update.
    UpdateUndeliverable {
        /// The update that could not be delivered to a worker. It is provided
        /// to the error handler, which may inspect or preserve it before the
        /// error is dropped.
        update: Box<Update>,
        /// The reason the original worker task stopped.
        first_termination: WorkerTermination,
        /// The reason the replacement worker task stopped.
        retry_termination: WorkerTermination,
    },
}

impl std::fmt::Display for WorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HandlerPanicked { update_id, message } => write!(
                f,
                "a handler panicked while processing update {update_id:?}: {}",
                message.as_deref().unwrap_or("unknown panic payload")
            ),
            Self::ErrorHandlerPanicked { update_id, message } => write!(
                f,
                "an error handler panicked while handling update {update_id:?}: {}",
                message.as_deref().unwrap_or("unknown panic payload")
            ),
            Self::DefaultHandlerPanicked { update_id, message } => write!(
                f,
                "the default handler panicked while processing update {update_id:?}: {}",
                message.as_deref().unwrap_or("unknown panic payload")
            ),
            Self::MalformedUpdate { update_id, raw_len_bytes } => write!(
                f,
                "malformed update {update_id:?} quarantined and dropped ({raw_len_bytes} raw \
                 bytes; payload omitted)"
            ),
            Self::ErrorUpdate { update_id, raw_field_count } => write!(
                f,
                "unparsable update {update_id:?} dropped ({raw_field_count} raw fields retained; \
                 payload omitted)"
            ),
            Self::DistributionPanicked { update_id, message } => write!(
                f,
                "the distribution function panicked while routing update {update_id:?}: {}; the \
                 update was dropped",
                message.as_deref().unwrap_or("unknown panic payload")
            ),
            Self::WorkerTerminated { termination } => {
                write!(f, "a worker task terminated abnormally: {termination}")
            }
            Self::UpdateUndeliverable { update, first_termination, retry_termination } => write!(
                f,
                "cannot deliver update {update_id:?}: the worker task {first_termination} and the \
                 replacement {retry_termination}",
                update_id = update.id,
            ),
        }
    }
}

impl std::error::Error for WorkerError {}

// Workerd's WorkerHandle already aborts when abandoned. A native Tokio
// JoinHandle detaches on Drop, so transfer an active abort guard alongside
// the handle before inserting the (still unpolled) join into the drain.
#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
struct AbortIdleJoin(Option<tokio::task::AbortHandle>);

#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
impl AbortIdleJoin {
    fn disarm(&mut self) {
        let _ = workers_owner::release_worker(&mut self.0, workers_owner::WorkerEnd::Joined);
    }
}

#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
impl Drop for AbortIdleJoin {
    fn drop(&mut self) {
        if let Some(handle) =
            workers_owner::release_worker(&mut self.0, workers_owner::WorkerEnd::Abandoned)
        {
            handle.abort();
        }
    }
}

fn join_idle_worker(
    handle: WorkerHandle,
) -> impl Future<Output = Result<(), tokio::task::JoinError>> {
    #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
    let mut abort = AbortIdleJoin(Some(handle.abort_handle()));
    async move {
        let result = handle.await;
        #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
        abort.disarm();
        result
    }
}

/// Awaits a terminated worker task and returns the reason it stopped.
async fn await_worker_termination(
    handle: impl Future<Output = Result<(), tokio::task::JoinError>>,
) -> WorkerTermination {
    worker_termination_from_result(handle.await)
}

/// Classifies the outcome of an awaited worker task.
fn worker_termination_from_result(result: Result<(), tokio::task::JoinError>) -> WorkerTermination {
    match result {
        Ok(()) => WorkerTermination::Finished,
        Err(err) if err.is_panic() => {
            WorkerTermination::Panicked { message: panic_message(err.into_panic()) }
        }
        Err(_) => WorkerTermination::Cancelled,
    }
}

fn either<L, R>(x: future::Either<L, R>) -> Either<L, R> {
    match x {
        future::Either::Left(l) => Either::Left(l),
        future::Either::Right(r) => Either::Right(r),
    }
}
#[cfg(test)]
mod tests {
    use std::{
        convert::Infallible,
        io::{Read as _, Write as _},
        net::TcpListener,
        sync::Mutex,
        thread,
        time::Duration,
    };

    use teloxide_core::Bot;
    use tokio::sync::Notify;

    use crate::types::UpdateId;

    use super::*;

    fn update(id: u32) -> Update {
        serde_json::from_value(serde_json::json!({
            "update_id": id,
            "message": {
                "message_id": id,
                "date": 0,
                "chat": { "id": 100, "type": "private", "first_name": "Chat" },
                "from": { "id": 200, "is_bot": false, "first_name": "User" },
                "text": "hello"
            }
        }))
        .expect("the fixture update must deserialize")
    }

    #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
    #[tokio::test]
    async fn cancelled_full_send_retains_keyed_and_default_workers() {
        #[cfg(feature = "update-queue-limit")]
        let permits = Arc::new(Semaphore::new(2));
        let item = |id| UpdateWithPermit {
            update: update(id),
            #[cfg(feature = "update-queue-limit")]
            permit: Some(Arc::clone(&permits).try_acquire_owned().unwrap()),
        };
        let handler = dptree::entry().endpoint(|| async { Ok::<(), Infallible>(()) });
        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), handler).worker_queue_size(1).build();
        let keyed = (dispatcher.distribution_f)(&update(1)).expect("the fixture has a chat");
        for key in [Some(keyed), None] {
            let (tx, rx) = tokio::sync::mpsc::channel(1);
            let rx_shared = Arc::new(tokio::sync::Mutex::new(rx));
            let worker = Worker {
                tx,
                rx: Arc::clone(&rx_shared),
                handle: tokio::spawn(std::future::pending()),
                is_waiting: Arc::new(AtomicBool::new(false)),
                finished_flag: Arc::new(AtomicBool::new(false)),
                finished_notify: Arc::new(tokio::sync::Notify::new()),
            };
            let abort = worker.handle.abort_handle();
            match key.as_ref() {
                Some(key) => {
                    dispatcher.workers.insert(key.clone(), worker);
                }
                None => dispatcher.default_worker = Some(worker),
            }
            assert!(dispatcher.try_dispatch_update(key.clone(), item(1)).await.is_ok());
            {
                let pending = dispatcher.try_dispatch_update(key.clone(), item(2));
                tokio::pin!(pending);
                assert!(futures::poll!(pending.as_mut()).is_pending());
                #[cfg(feature = "update-queue-limit")]
                assert_eq!(permits.available_permits(), 0);
            }
            #[cfg(feature = "update-queue-limit")]
            assert_eq!(permits.available_permits(), 1);
            let retained = match key.as_ref() {
                Some(key) => dispatcher.workers.get(key),
                None => dispatcher.default_worker.as_ref(),
            }
            .expect("cancellation must not detach the worker");
            assert_eq!(retained.handle.id(), abort.id());
            assert_eq!(rx_shared.lock().await.recv().await.unwrap().update.id, UpdateId(1));
            assert!(dispatcher.try_dispatch_update(key.clone(), item(3)).await.is_ok());
            assert_eq!(rx_shared.lock().await.recv().await.unwrap().update.id, UpdateId(3));
            #[cfg(feature = "update-queue-limit")]
            assert_eq!(permits.available_permits(), 2);
            abort.abort();
        }
    }

    #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
    #[tokio::test]
    async fn cancelled_termination_await_retains_successor_and_buffer() {
        // Hunt (dispatcher cancellation candidate 1): the dead-worker
        // branches remove the worker, then await its termination
        // before respawning. Cancelling the dispatch future at that
        // await dropped the frame-local dead Worker — and with it the
        // shared receiver and its buffered, already-acknowledged
        // updates — leaving no registry entry for the key. The
        // successor must be registered before the termination await.
        #[cfg(feature = "update-queue-limit")]
        let permits = Arc::new(Semaphore::new(4));
        let item = |id| UpdateWithPermit {
            update: update(id),
            #[cfg(feature = "update-queue-limit")]
            permit: Some(Arc::clone(&permits).try_acquire_owned().unwrap()),
        };
        for keyed in [true, false] {
            let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
            let mut dispatcher =
                Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen)))
                    .worker_queue_size(4)
                    .build();
            let key = if keyed {
                Some((dispatcher.distribution_f)(&update(1)).expect("the fixture has a chat"))
            } else {
                None
            };
            let (tx, rx) = tokio::sync::mpsc::channel(4);
            // Buffered update 2 sits in the dead worker's channel.
            tx.try_send(item(2)).unwrap();
            let worker = Worker {
                tx,
                rx: Arc::new(tokio::sync::Mutex::new(rx)),
                handle: tokio::spawn(std::future::pending()),
                is_waiting: Arc::new(AtomicBool::new(false)),
                // Guard already dropped during teardown; handle not ready.
                finished_flag: Arc::new(AtomicBool::new(true)),
                finished_notify: Arc::new(tokio::sync::Notify::new()),
            };
            let abort = worker.handle.abort_handle();
            match key.as_ref() {
                Some(key) => {
                    dispatcher.workers.insert(key.clone(), worker);
                }
                None => dispatcher.default_worker = Some(worker),
            }
            {
                let pending = dispatcher.try_dispatch_update(key.clone(), item(3));
                tokio::pin!(pending);
                assert!(futures::poll!(pending.as_mut()).is_pending());
            } // pinned future dropped here, mid-termination-await
            let retained = match key.as_ref() {
                Some(key) => dispatcher.workers.contains_key(key),
                None => dispatcher.default_worker.is_some(),
            };
            assert!(retained, "cancellation during termination await must retain the successor");
            assert!(dispatcher.try_dispatch_update(key.clone(), item(3)).await.is_ok());
            wait_until(|| seen.lock().expect("test mutex is not poisoned").len() == 2).await;
            assert_eq!(
                *seen.lock().expect("test mutex is not poisoned"),
                vec![UpdateId(2), UpdateId(3)],
                "buffered update must survive dead-worker respawn in order"
            );
            abort.abort();
        }
    }

    #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
    #[tokio::test]
    async fn cancelled_select_termination_await_retains_successor_and_buffer() {
        // Select-branch variant of the pin above (review coverage
        // gap): worker dies while the send is pending on a full
        // channel; cancellation lands in the termination await of
        // the select's termination arm.
        #[cfg(feature = "update-queue-limit")]
        let permits = Arc::new(Semaphore::new(4));
        let item = |id| UpdateWithPermit {
            update: update(id),
            #[cfg(feature = "update-queue-limit")]
            permit: Some(Arc::clone(&permits).try_acquire_owned().unwrap()),
        };
        for keyed in [true, false] {
            let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
            let mut dispatcher =
                Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen)))
                    .worker_queue_size(1)
                    .build();
            let key = if keyed {
                Some((dispatcher.distribution_f)(&update(1)).expect("the fixture has a chat"))
            } else {
                None
            };
            let (tx, rx) = tokio::sync::mpsc::channel(1);
            tx.try_send(item(2)).unwrap(); // channel full: u2 buffered
            let finished_flag = Arc::new(AtomicBool::new(false));
            let finished_notify = Arc::new(tokio::sync::Notify::new());
            let worker = Worker {
                tx,
                rx: Arc::new(tokio::sync::Mutex::new(rx)),
                handle: tokio::spawn(std::future::pending()),
                is_waiting: Arc::new(AtomicBool::new(false)),
                finished_flag: Arc::clone(&finished_flag),
                finished_notify: Arc::clone(&finished_notify),
            };
            let abort = worker.handle.abort_handle();
            match key.as_ref() {
                Some(key) => {
                    dispatcher.workers.insert(key.clone(), worker);
                }
                None => dispatcher.default_worker = Some(worker),
            }
            {
                let pending = dispatcher.try_dispatch_update(key.clone(), item(3));
                tokio::pin!(pending);
                assert!(futures::poll!(pending.as_mut()).is_pending());
                // Worker dies while the send is parked on the full channel.
                finished_flag.store(true, Ordering::Relaxed);
                finished_notify.notify_waiters();
                // Termination arm respawns, then parks on the dead handle.
                assert!(futures::poll!(pending.as_mut()).is_pending());
            } // pinned future dropped here, mid-termination-await
            let retained = match key.as_ref() {
                Some(key) => dispatcher.workers.contains_key(key),
                None => dispatcher.default_worker.is_some(),
            };
            assert!(
                retained,
                "cancellation during select termination await must retain the successor"
            );
            abort.abort();
            assert!(dispatcher.try_dispatch_update(key.clone(), item(3)).await.is_ok());
            wait_until(|| seen.lock().expect("test mutex is not poisoned").len() == 2).await;
            assert_eq!(
                *seen.lock().expect("test mutex is not poisoned"),
                vec![UpdateId(2), UpdateId(3)],
                "buffered update must survive dead-worker respawn in order"
            );
        }
    }

    #[cfg(feature = "ctrlc_handler")]
    #[tokio::test]
    async fn dispatcher_owns_and_aborts_ctrlc_task() {
        let handler = dptree::entry().endpoint(|| async { Ok::<(), Infallible>(()) });
        let mut dispatcher = Dispatcher::builder(Bot::new("test"), handler).build();
        let token = dispatcher.shutdown_token();
        token.start_dispatching();
        let ready = Arc::new(Notify::new());
        let wake = Arc::clone(&ready);
        let mut first = true;
        let owned = spawn_ctrlc_handler(token.clone(), move || {
            let first = std::mem::take(&mut first);
            let wake = Arc::clone(&wake);
            async move {
                if first {
                    wake.notify_one();
                    Ok(())
                } else {
                    std::future::pending().await
                }
            }
        });
        let abort = owned.0.abort_handle();
        dispatcher.ctrlc_task = Some(owned);
        ready.notified().await;
        wait_until(|| token.is_shutting_down()).await;
        assert!(!abort.is_finished());
        drop(dispatcher);
        wait_until(|| abort.is_finished()).await;
    }

    /// A handler that records every incoming update and then panics.
    fn panicking_handler(seen_updates: Arc<Mutex<Vec<UpdateId>>>) -> UpdateHandler<Infallible> {
        dptree::entry().endpoint(dptree::di::Asyncify({
            let seen_updates = Arc::clone(&seen_updates);
            move |update: Update| -> Result<(), Infallible> {
                seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                panic!("test: worker task panic");
            }
        }))
    }

    /// A handler that records every incoming update and completes normally.
    fn recording_handler(seen_updates: Arc<Mutex<Vec<UpdateId>>>) -> UpdateHandler<Infallible> {
        dptree::entry().endpoint(dptree::di::Asyncify({
            let seen_updates = Arc::clone(&seen_updates);
            move |update: Update| -> Result<(), Infallible> {
                seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                Ok(())
            }
        }))
    }

    /// A handler whose first invocation waits on `release` (signalling
    /// `started` first) and then panics; the rest of the invocations record
    /// the update and complete normally.
    fn blocking_then_panicking_handler(
        seen_updates: Arc<Mutex<Vec<UpdateId>>>,
        started: Arc<AtomicBool>,
        release: Arc<Notify>,
    ) -> UpdateHandler<Infallible> {
        let first_call = Arc::new(AtomicBool::new(true));
        dptree::entry().endpoint(move |update: Update| {
            let first_call = Arc::clone(&first_call);
            let seen_updates = Arc::clone(&seen_updates);
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            async move {
                if first_call.swap(false, Ordering::Relaxed) {
                    started.store(true, Ordering::Relaxed);
                    release.notified().await;
                    seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                    panic!("test: worker task panic");
                }
                seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                Ok(())
            }
        })
    }

    /// A handler that blocks update 1 on `release` (signalling `started`
    /// first), makes update 2 panic and completes update 3, exercising the
    /// concurrent processing of the default worker.
    fn concurrent_handler(
        seen_updates: Arc<Mutex<Vec<UpdateId>>>,
        started: Arc<AtomicBool>,
        release: Arc<Notify>,
    ) -> UpdateHandler<Infallible> {
        dptree::entry().endpoint(move |update: Update| {
            let seen_updates = Arc::clone(&seen_updates);
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            async move {
                match update.id.0 {
                    1 => {
                        started.store(true, Ordering::Relaxed);
                        release.notified().await;
                        seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                        Ok(())
                    }
                    2 => {
                        seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                        panic!("test: default worker sibling panic");
                    }
                    _ => {
                        seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                        Ok(())
                    }
                }
            }
        })
    }

    async fn wait_until(mut condition: impl FnMut() -> bool) {
        for _ in 0..1000 {
            if condition() {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("the condition was not satisfied in time");
    }

    /// A time-based variant of [`wait_until`] for conditions that depend on
    /// real I/O (socket round trips, spawned tasks) rather than
    /// scheduler-visible state.
    async fn wait_until_io(mut condition: impl FnMut() -> bool) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if condition() {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the condition was not satisfied in time"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// A policy that records the reported errors.
    fn test_policy(
        policy_errors: &Arc<Mutex<Vec<WorkerError>>>,
    ) -> Arc<dyn ErrorHandler<WorkerError> + Send + Sync> {
        let policy_errors = Arc::clone(policy_errors);
        Arc::new(move |error: WorkerError| {
            let policy_errors = Arc::clone(&policy_errors);
            async move { policy_errors.lock().expect("test mutex is not poisoned").push(error) }
        })
    }

    /// A policy that panics on every reported error.
    fn panicking_policy() -> Arc<dyn ErrorHandler<WorkerError> + Send + Sync> {
        Arc::new(|_error: WorkerError| async move { panic!("test: worker error policy panic") })
    }

    /// A handler that signals `started` and then blocks on `release`.
    fn blocking_handler(
        started: Arc<AtomicBool>,
        release: Arc<Notify>,
    ) -> UpdateHandler<Infallible> {
        dptree::entry().endpoint(move |_update: Update| {
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            async move {
                started.store(true, Ordering::Relaxed);
                release.notified().await;
                Ok(())
            }
        })
    }

    /// A panic payload whose destructor panics as well.
    struct PanicOnDrop;

    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("test: panic payload destructor panic");
        }
    }

    /// A handler that records the update and panics with a payload carrying a
    /// panicking destructor.
    fn panic_any_handler(seen_updates: Arc<Mutex<Vec<UpdateId>>>) -> UpdateHandler<Infallible> {
        dptree::entry().endpoint(dptree::di::Asyncify({
            let seen_updates = Arc::clone(&seen_updates);
            move |update: Update| -> Result<(), Infallible> {
                seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                std::panic::panic_any(PanicOnDrop);
            }
        }))
    }

    #[tokio::test]
    async fn test_tokio_spawn() {
        tokio::spawn(async {
            // Just check that this code compiles.
            if false {
                Dispatcher::<_, Infallible, _>::builder(Bot::new(""), dptree::entry())
                    .build()
                    .dispatch()
                    .await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn handler_panic_is_contained_and_worker_keeps_processing() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let policy_errors = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), panicking_handler(Arc::clone(&seen_updates)))
                .worker_error_handler(test_policy(&policy_errors))
                .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");
        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;

        let worker_id = dispatcher.workers.get(&key).expect("worker exists").handle.id();

        for id in [2, 3] {
            dispatcher
                .process_update::<Infallible, _>(Ok(update(id)), &listener_error_handler)
                .await;
        }

        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 3).await;
        wait_until(|| policy_errors.lock().expect("test mutex is not poisoned").len() == 3).await;
        wait_until(|| dispatcher.current_number_of_active_workers.load(Ordering::Relaxed) == 0)
            .await;

        // The same worker processed all three updates: the panics were
        // contained instead of terminating the worker task.
        assert_eq!(dispatcher.workers.get(&key).expect("worker exists").handle.id(), worker_id);
        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2), UpdateId(3)]
        );
        // Every panic was reported through the dispatcher error policy.
        let policy_errors = policy_errors.lock().expect("test mutex is not poisoned");
        assert_eq!(policy_errors.len(), 3);
        assert!(policy_errors
            .iter()
            .all(|error| matches!(error, WorkerError::HandlerPanicked { .. })));
    }

    // ---- Audit B5-D12 regression tests (phase-tagged panic attribution) ----

    #[tokio::test]
    async fn error_handler_panic_is_tagged_as_error_handler_panic() {
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let handler = dptree::entry()
            .endpoint(|_update: Update| async { Err::<(), String>("handler failure".to_string()) });
        let mut dispatcher = Dispatcher::builder(Bot::new("test"), handler)
            .error_handler(Arc::new(
                |_err: String| async move { panic!("test: error handler panic") },
            ))
            .worker_error_handler(test_policy(&policy_errors))
            .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });
        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;

        wait_until(|| policy_errors.lock().expect("test mutex is not poisoned").len() == 1).await;
        // B5-D12 fixed: the error handler's panic is tagged as such, not
        // misreported as a handler panic.
        assert!(matches!(
            policy_errors.lock().expect("test mutex is not poisoned")[0],
            WorkerError::ErrorHandlerPanicked { .. }
        ));
    }

    #[tokio::test]
    async fn default_handler_panic_is_tagged_as_default_handler_panic() {
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let handler: UpdateHandler<Infallible> = dptree::entry();
        let mut dispatcher = Dispatcher::builder(Bot::new("test"), handler)
            .default_handler(
                |_upd: Arc<Update>| async move { panic!("test: default handler panic") },
            )
            .worker_error_handler(test_policy(&policy_errors))
            .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });
        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;

        wait_until(|| policy_errors.lock().expect("test mutex is not poisoned").len() == 1).await;
        // B5-D12 fixed: the default handler's panic is tagged as such.
        assert!(matches!(
            policy_errors.lock().expect("test mutex is not poisoned")[0],
            WorkerError::DefaultHandlerPanicked { .. }
        ));
    }

    #[tokio::test]
    async fn default_handler_sync_panic_is_tagged_as_default_handler_panic() {
        // B5-D12 review note: a default handler that panics synchronously
        // in its prologue (before returning a future) must still be
        // tagged DefaultHandlerPanicked, not HandlerPanicked.
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let handler: UpdateHandler<Infallible> = dptree::entry();
        let mut dispatcher = Dispatcher::builder(Bot::new("test"), handler)
            .default_handler(|_upd: Arc<Update>| -> std::future::Ready<()> {
                panic!("test: sync default handler panic")
            })
            .worker_error_handler(test_policy(&policy_errors))
            .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });
        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;

        wait_until(|| policy_errors.lock().expect("test mutex is not poisoned").len() == 1).await;
        assert!(matches!(
            policy_errors.lock().expect("test mutex is not poisoned")[0],
            WorkerError::DefaultHandlerPanicked { .. }
        ));
    }

    // ---- Audit B5-D06 regression tests (drops reach the error policy) ----

    #[tokio::test]
    async fn malformed_update_drop_reaches_error_policy() {
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen_updates)))
                .worker_error_handler(test_policy(&policy_errors))
                .build();
        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let raw: Box<serde_json::value::RawValue> =
            serde_json::from_str(r#"{"update_id":7,"message":{"message_id":"not-a-number"}}"#)
                .expect("raw fixture must parse as RawValue");
        let upd = Update {
            id: UpdateId(7),
            kind: UpdateKind::Malformed(
                teloxide_core::types::QuarantinedUpdate::new(raw)
                    .expect("fixture carries a trustworthy update_id"),
            ),
        };

        dispatcher.process_update::<Infallible, _>(Ok(upd), &listener_error_handler).await;

        // B5-D06 fixed: quarantined drop is reported through the policy
        // (id + raw size only) and still never reaches a handler.
        let errors = policy_errors.lock().expect("test mutex is not poisoned");
        assert_eq!(errors.len(), 1);
        match &errors[0] {
            WorkerError::MalformedUpdate { update_id, raw_len_bytes } => {
                assert_eq!(*update_id, UpdateId(7));
                assert!(*raw_len_bytes > 0);
            }
            other => panic!("expected MalformedUpdate, got {other:?}"),
        }
        drop(errors);
        assert!(seen_updates.lock().expect("test mutex is not poisoned").is_empty());
    }

    #[tokio::test]
    async fn error_update_drop_reaches_error_policy() {
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen_updates)))
                .worker_error_handler(test_policy(&policy_errors))
                .build();
        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let upd = Update {
            id: UpdateId(8),
            kind: UpdateKind::Error(serde_json::json!({"code": 1, "message": "x"})),
        };
        dispatcher.process_update::<Infallible, _>(Ok(upd), &listener_error_handler).await;

        // B5-D06 fixed: error-kind drop reaches the policy with field
        // count only, never the payload.
        assert_eq!(
            *policy_errors.lock().expect("test mutex is not poisoned"),
            vec![WorkerError::ErrorUpdate { update_id: UpdateId(8), raw_field_count: 2 }]
        );
        assert!(seen_updates.lock().expect("test mutex is not poisoned").is_empty());
    }

    #[tokio::test]
    async fn distribution_panic_drop_reaches_error_policy() {
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen_updates)))
                .distribution_function(|_upd: &Update| -> Option<u32> {
                    panic!("test: distribution panic")
                })
                .worker_error_handler(test_policy(&policy_errors))
                .build();
        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        dispatcher.process_update::<Infallible, _>(Ok(update(9)), &listener_error_handler).await;

        // B5-D06 fixed: distribution panic drop reaches the policy.
        let errors = policy_errors.lock().expect("test mutex is not poisoned");
        assert_eq!(errors.len(), 1);
        match &errors[0] {
            WorkerError::DistributionPanicked { update_id, message } => {
                assert_eq!(*update_id, UpdateId(9));
                assert!(message.as_deref().is_some_and(|m| m.contains("distribution panic")));
            }
            other => panic!("expected DistributionPanicked, got {other:?}"),
        }
        drop(errors);
        assert!(seen_updates.lock().expect("test mutex is not poisoned").is_empty());
    }

    #[test]
    fn unhandled_update_summary_excludes_payload() {
        // Audit B5-D05: the default log line must not leak message text
        // or user/chat data — id + kind tag only.
        let summary = summarize_unhandled_update(&update(9));
        assert_eq!(summary, "Unhandled update 9 (message)");
        assert!(!summary.contains("hello"), "{summary}");
        assert!(!summary.contains("User"), "{summary}");

        let error_upd =
            Update { id: UpdateId(8), kind: UpdateKind::Error(serde_json::json!({"code": 1})) };
        assert_eq!(summarize_unhandled_update(&error_upd), "Unhandled update 8 (error_update)");
    }

    /// Handler that records every update and blocks forever on the
    /// first one (later calls complete immediately).
    fn first_call_blocks_handler(
        seen_updates: Arc<Mutex<Vec<UpdateId>>>,
    ) -> UpdateHandler<Infallible> {
        let entered = Arc::new(AtomicBool::new(false));
        dptree::entry().endpoint(move |update: Update| {
            let seen_updates = Arc::clone(&seen_updates);
            let entered = Arc::clone(&entered);
            async move {
                seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                if !entered.swap(true, Ordering::Relaxed) {
                    std::future::pending::<()>().await;
                }
                Ok(())
            }
        })
    }

    #[tokio::test]
    async fn dead_worker_buffered_updates_survive_respawn() {
        // Audit B5-D02: updates buffered in a dead worker's channel
        // must not be silently lost (and later updates must not
        // overtake them). u1 blocks the worker; u2/u3 sit buffered;
        // the worker is aborted; u4 triggers the respawn — the
        // successor must drain the inherited channel in order.
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let policy_errors = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher = Dispatcher::builder(
            Bot::new("test"),
            first_call_blocks_handler(Arc::clone(&seen_updates)),
        )
        .worker_error_handler(test_policy(&policy_errors))
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });
        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");

        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 1).await;

        // u2/u3 are accepted into the worker channel while u1 blocks.
        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;
        dispatcher.process_update::<Infallible, _>(Ok(update(3)), &listener_error_handler).await;
        assert_eq!(seen_updates.lock().expect("test mutex is not poisoned").len(), 1);

        dispatcher.workers.get(&key).expect("worker exists").handle.abort();
        wait_until(|| dispatcher.workers.get(&key).expect("worker exists").handle.is_finished())
            .await;

        dispatcher.process_update::<Infallible, _>(Ok(update(4)), &listener_error_handler).await;
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 4).await;

        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2), UpdateId(3), UpdateId(4)]
        );
        assert_eq!(
            *policy_errors.lock().expect("test mutex is not poisoned"),
            vec![WorkerError::WorkerTerminated { termination: WorkerTermination::Cancelled }]
        );
    }

    #[tokio::test]
    async fn dead_worker_unblocks_pending_send_on_full_channel() {
        // Regression for the shared-receiver respawn: with a full
        // channel (queue_size=1) and a blocked worker, the pending
        // send for the next update must not hang forever when the
        // worker dies — the finished handle must win the race, the
        // successor inherits the buffered item, and the pending item
        // is retried onto it.
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let policy_errors = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher = Dispatcher::builder(
            Bot::new("test"),
            first_call_blocks_handler(Arc::clone(&seen_updates)),
        )
        .worker_queue_size(1)
        .worker_error_handler(test_policy(&policy_errors))
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });
        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");

        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 1).await;
        // Channel (capacity 1) is now full with u2 behind blocked u1.
        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;

        let abort = dispatcher.workers.get(&key).expect("worker exists").handle.abort_handle();
        let seen2 = Arc::clone(&seen_updates);
        let mut dispatcher = dispatcher;
        let send_task = tokio::spawn(async move {
            dispatcher
                .process_update::<Infallible, _>(
                    Ok(update(3)),
                    &Arc::new(|error: Infallible| async move { match error {} }),
                )
                .await;
            dispatcher
        });
        // Let the u3 send become pending on the full channel, then
        // kill the worker. Without a termination race in the send
        // path this dispatch would hang forever (shared receiver
        // keeps the channel open).
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        abort.abort();

        let mut dispatcher = tokio::time::timeout(Duration::from_secs(5), send_task)
            .await
            .expect("pending send must resolve after worker death")
            .expect("dispatch task panicked");
        let _ = &mut dispatcher;
        wait_until(|| seen2.lock().expect("test mutex is not poisoned").len() == 3).await;
        assert_eq!(
            *seen2.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2), UpdateId(3)]
        );
    }

    #[tokio::test]
    async fn dead_worker_is_respawned_and_dispatch_is_retried() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let policy_errors = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen_updates)))
                .worker_error_handler(test_policy(&policy_errors))
                .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");
        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;

        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 1).await;
        let dead_worker_id = dispatcher.workers.get(&key).expect("worker exists").handle.id();

        // Kill the worker task; the channel becomes closed.
        dispatcher.workers.get(&key).expect("worker exists").handle.abort();
        wait_until(|| dispatcher.workers.get(&key).expect("worker exists").handle.is_finished())
            .await;

        // The next update hits the closed channel: the dispatcher respawns
        // the worker and retries the dispatch once.
        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;

        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 2).await;

        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2)]
        );
        assert_ne!(
            dispatcher.workers.get(&key).expect("worker exists").handle.id(),
            dead_worker_id
        );
        assert_eq!(
            *policy_errors.lock().expect("test mutex is not poisoned"),
            vec![WorkerError::WorkerTerminated { termination: WorkerTermination::Cancelled }]
        );
    }

    #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
    #[tokio::test]
    async fn idle_cleanup_closes_every_channel_before_awaiting_any_worker() {
        let handler = dptree::entry().endpoint(|| async { Ok::<(), Infallible>(()) });
        let mut dispatcher = Dispatcher::builder(Bot::new("test"), handler)
            .distribution_function(|update| Some(update.id.0))
            .worker_queue_size(1)
            .build();
        let all_closed = Arc::new(tokio::sync::Barrier::new(2));
        for key in [1, 2] {
            let (tx, rx) = tokio::sync::mpsc::channel::<UpdateWithPermit>(1);
            let rx_shared = Arc::new(tokio::sync::Mutex::new(rx));
            let all_closed = Arc::clone(&all_closed);
            let rx_task = Arc::clone(&rx_shared);
            let handle = spawn_task(async move {
                assert!(rx_task.lock().await.recv().await.is_none());
                // No worker exits until both senders have been closed.
                all_closed.wait().await;
            });
            dispatcher.workers.insert(
                key,
                Worker {
                    tx,
                    rx: rx_shared,
                    handle,
                    is_waiting: Arc::new(AtomicBool::new(true)),
                    finished_flag: Arc::new(AtomicBool::new(false)),
                    finished_notify: Arc::new(tokio::sync::Notify::new()),
                },
            );
        }
        tokio::time::timeout(Duration::from_secs(2), dispatcher.remove_inactive_workers())
            .await
            .expect("idle workers must be drained concurrently");
        assert!(dispatcher.workers.is_empty());
    }

    #[cfg(not(all(target_os = "emscripten", feature = "workers")))]
    #[tokio::test]
    async fn cancelling_idle_cleanup_aborts_all_removed_workers() {
        let handler = dptree::entry().endpoint(|| async { Ok::<(), Infallible>(()) });
        let mut dispatcher = Dispatcher::builder(Bot::new("test"), handler)
            .distribution_function(|update| Some(update.id.0))
            .worker_queue_size(1)
            .build();
        let mut aborted = Vec::new();
        let mut receivers = Vec::new();
        for key in [1, 2] {
            let (tx, rx) = tokio::sync::mpsc::channel::<UpdateWithPermit>(1);
            let rx_shared = Arc::new(tokio::sync::Mutex::new(rx));
            receivers.push(Arc::clone(&rx_shared));
            let handle = spawn_task(std::future::pending());
            aborted.push(handle.abort_handle());
            dispatcher.workers.insert(
                key,
                Worker {
                    tx,
                    rx: rx_shared,
                    handle,
                    is_waiting: Arc::new(AtomicBool::new(true)),
                    finished_flag: Arc::new(AtomicBool::new(false)),
                    finished_notify: Arc::new(tokio::sync::Notify::new()),
                },
            );
        }
        {
            let cleanup = dispatcher.remove_inactive_workers();
            tokio::pin!(cleanup);
            assert!(futures::poll!(cleanup.as_mut()).is_pending());
        }
        assert!(dispatcher.workers.is_empty());
        for receiver in &receivers {
            assert!(receiver.lock().await.is_closed());
        }
        wait_until(|| aborted.iter().all(tokio::task::AbortHandle::is_finished)).await;
    }

    #[tokio::test]
    async fn cleanup_of_idle_workers_does_not_report_terminations() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let policy_errors = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen_updates)))
                .worker_error_handler(test_policy(&policy_errors))
                .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");
        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;

        // Wait until the worker processed the update and is idle again.
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 1).await;
        wait_until(|| {
            dispatcher.workers.get(&key).expect("worker exists").is_waiting.load(Ordering::Relaxed)
        })
        .await;

        // Cleaning up an idle worker is a normal termination: nothing is
        // reported through the error policy.
        dispatcher.remove_inactive_workers().await;
        assert!(dispatcher.workers.is_empty());
        assert!(policy_errors.lock().expect("test mutex is not poisoned").is_empty());
    }

    #[tokio::test]
    async fn buffered_updates_survive_handler_panic() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let started = Arc::new(AtomicBool::new(false));
        let release = Arc::new(Notify::new());

        let mut dispatcher = Dispatcher::builder(
            Bot::new("test"),
            blocking_then_panicking_handler(
                Arc::clone(&seen_updates),
                Arc::clone(&started),
                Arc::clone(&release),
            ),
        )
        .worker_error_handler(test_policy(&policy_errors))
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;

        // Wait until the worker is blocked inside the handler of update 1.
        wait_until(|| started.load(Ordering::Relaxed)).await;

        // The worker is busy: updates 2 and 3 sit in the channel buffer.
        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;
        dispatcher.process_update::<Infallible, _>(Ok(update(3)), &listener_error_handler).await;

        // Let the handler of update 1 panic: the buffered updates must not be
        // lost, and the processing order must be preserved.
        release.notify_one();
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 3).await;

        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2), UpdateId(3)]
        );
        assert_eq!(policy_errors.lock().expect("test mutex is not poisoned").len(), 1);
    }

    #[tokio::test]
    async fn default_worker_panic_does_not_cancel_siblings() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let started = Arc::new(AtomicBool::new(false));
        let release = Arc::new(Notify::new());

        let mut dispatcher = Dispatcher::builder(
            Bot::new("test"),
            concurrent_handler(
                Arc::clone(&seen_updates),
                Arc::clone(&started),
                Arc::clone(&release),
            ),
        )
        .distribution_function(|_| None::<()>)
        .worker_error_handler(test_policy(&policy_errors))
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;
        wait_until(|| started.load(Ordering::Relaxed)).await;

        // Updates 2 and 3 are processed concurrently with the blocked update 1.
        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;
        dispatcher.process_update::<Infallible, _>(Ok(update(3)), &listener_error_handler).await;
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 2).await;

        release.notify_one();
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 3).await;

        // Update 2 panicked, but update 3 completed: the panic did not cancel
        // the sibling updates.
        let mut seen = seen_updates.lock().expect("test mutex is not poisoned").clone();
        seen.sort();
        assert_eq!(seen, vec![UpdateId(1), UpdateId(2), UpdateId(3)]);
        assert_eq!(policy_errors.lock().expect("test mutex is not poisoned").len(), 1);
    }

    #[tokio::test]
    async fn shutdown_with_dead_worker_does_not_panic() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let policy_errors = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen_updates)))
                .worker_error_handler(test_policy(&policy_errors))
                .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");
        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;

        dispatcher.workers.get(&key).expect("worker exists").handle.abort();
        wait_until(|| dispatcher.workers.get(&key).expect("worker exists").handle.is_finished())
            .await;

        // The dispatcher must not panic while waiting for a dead worker.
        dispatcher.await_workers_shutdown().await;

        assert!(policy_errors.lock().expect("test mutex is not poisoned").is_empty());
    }

    #[tokio::test]
    async fn active_worker_counter_is_balanced_when_worker_is_aborted() {
        let started = Arc::new(AtomicBool::new(false));
        let release = Arc::new(Notify::new());

        let mut dispatcher = Dispatcher::builder(
            Bot::new("test"),
            blocking_handler(Arc::clone(&started), Arc::clone(&release)),
        )
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");
        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;

        // The worker is blocked inside the handler with the guard live.
        wait_until(|| started.load(Ordering::Relaxed)).await;
        assert_eq!(dispatcher.current_number_of_active_workers.load(Ordering::Relaxed), 1);

        // Aborting the worker must drop the guard and balance the counter.
        dispatcher.workers.get(&key).expect("worker exists").handle.abort();
        wait_until(|| dispatcher.workers.get(&key).expect("worker exists").handle.is_finished())
            .await;
        wait_until(|| dispatcher.current_number_of_active_workers.load(Ordering::Relaxed) == 0)
            .await;
    }

    #[tokio::test]
    async fn panicking_worker_error_handler_does_not_kill_keyed_worker() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), panicking_handler(Arc::clone(&seen_updates)))
                .worker_error_handler(panicking_policy())
                .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");
        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;

        let worker_id = dispatcher.workers.get(&key).expect("worker exists").handle.id();

        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;

        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 2).await;

        // The handler and the error policy panicked for both updates, but the
        // worker survived and kept processing.
        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2)]
        );
        assert_eq!(dispatcher.workers.get(&key).expect("worker exists").handle.id(), worker_id);
    }

    #[tokio::test]
    async fn panicking_worker_error_handler_does_not_cancel_default_worker_siblings() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let started = Arc::new(AtomicBool::new(false));
        let release = Arc::new(Notify::new());

        let mut dispatcher = Dispatcher::builder(
            Bot::new("test"),
            concurrent_handler(
                Arc::clone(&seen_updates),
                Arc::clone(&started),
                Arc::clone(&release),
            ),
        )
        .distribution_function(|_| None::<()>)
        .worker_error_handler(panicking_policy())
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;
        wait_until(|| started.load(Ordering::Relaxed)).await;

        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;
        dispatcher.process_update::<Infallible, _>(Ok(update(3)), &listener_error_handler).await;
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 2).await;

        release.notify_one();
        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 3).await;

        // Update 2 panicked and the error policy panicked while reporting it;
        // update 3 still completed.
        let mut seen = seen_updates.lock().expect("test mutex is not poisoned").clone();
        seen.sort();
        assert_eq!(seen, vec![UpdateId(1), UpdateId(2), UpdateId(3)]);
    }

    #[tokio::test]
    async fn panicking_worker_error_handler_does_not_kill_the_dispatcher() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), recording_handler(Arc::clone(&seen_updates)))
                .worker_error_handler(panicking_policy())
                .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");
        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;

        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 1).await;
        dispatcher.workers.get(&key).expect("worker exists").handle.abort();
        wait_until(|| dispatcher.workers.get(&key).expect("worker exists").handle.is_finished())
            .await;

        // The retry succeeds, then the error policy panics while reporting
        // the dead worker; the dispatcher must survive and finish the update.
        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;

        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 2).await;
        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2)]
        );
    }

    /// A worker factory that produces workers with an already-closed channel,
    /// simulating a worker task that died right after being spawned. The
    /// real receiver is dropped (closed channel); the shared-receiver
    /// field holds a dummy receiver so the Worker can be assembled —
    /// dispatch detects the dead worker via the closed channel (and,
    /// once scheduled, via the finished handle).
    fn dead_worker_factory(_deps: WorkerDeps<Infallible>) -> Worker {
        let (tx, rx) = tokio::sync::mpsc::channel::<UpdateWithPermit>(1);
        drop(rx);
        let (_dummy_tx, dummy_rx) = tokio::sync::mpsc::channel::<UpdateWithPermit>(1);
        let handle = spawn_task(async {});
        Worker {
            tx,
            rx: Arc::new(tokio::sync::Mutex::new(dummy_rx)),
            handle,
            is_waiting: Arc::new(AtomicBool::new(false)),
            finished_flag: Arc::new(AtomicBool::new(false)),
            finished_notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    /// Shared state of the gated handler used by the concurrency tests:
    /// counts started and currently running handlers, records the order of
    /// the updates that entered the handler.
    #[derive(Default)]
    struct GatedState {
        started: usize,
        running: usize,
        max_running: usize,
        entered: Vec<UpdateId>,
    }

    /// A handler that accepts every update and returns immediately.
    #[cfg(feature = "update-queue-limit")]
    fn echo_handler() -> UpdateHandler<Infallible> {
        dptree::entry().endpoint(|| async { Ok::<(), Infallible>(()) })
    }

    /// A handler that registers itself in `state` and then blocks until the
    /// shared `gate` semaphore lets it through.
    fn gated_handler(
        state: Arc<Mutex<GatedState>>,
        gate: Arc<tokio::sync::Semaphore>,
    ) -> UpdateHandler<Infallible> {
        dptree::entry().endpoint(move |update: Update| {
            let state = Arc::clone(&state);
            let gate = Arc::clone(&gate);
            async move {
                {
                    let mut state = state.lock().expect("test mutex is not poisoned");
                    state.started += 1;
                    state.running += 1;
                    state.max_running = state.max_running.max(state.running);
                    state.entered.push(update.id);
                }
                let _permit = gate.acquire().await.expect("gate is never closed");
                state.lock().expect("test mutex is not poisoned").running -= 1;
                Ok(())
            }
        })
    }

    #[tokio::test]
    async fn update_concurrency_is_unbounded_without_a_global_limit() {
        use tokio::sync::Semaphore;

        let state = Arc::new(Mutex::new(GatedState::default()));
        let gate = Arc::new(Semaphore::new(0));

        // All updates are unkeyed: they are all processed concurrently by the
        // default worker, which is the unbounded path.
        let mut dispatcher = Dispatcher::<_, Infallible, _>::builder(
            Bot::new("test"),
            gated_handler(Arc::clone(&state), Arc::clone(&gate)),
        )
        .distribution_function(|_| None::<()>)
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        for id in 1..=5 {
            dispatcher
                .process_update::<Infallible, _>(Ok(update(id)), &listener_error_handler)
                .await;
        }

        wait_until(|| state.lock().expect("test mutex is not poisoned").started == 5).await;

        let state = state.lock().expect("test mutex is not poisoned");
        // Documents the current behaviour: without a global limit, all five
        // updates run inside handlers at the same time, regardless of the
        // per-worker queue bound.
        assert_eq!(state.max_running, 5);
        assert_eq!(state.running, 5);
        drop(state);

        gate.add_permits(5);
    }

    #[cfg(feature = "update-queue-limit")]
    #[tokio::test]
    async fn update_queue_limit_bounds_concurrent_updates() {
        use tokio::sync::Semaphore;

        let state = Arc::new(Mutex::new(GatedState::default()));
        let gate = Arc::new(Semaphore::new(0));

        let mut dispatcher = Dispatcher::<_, Infallible, _>::builder(
            Bot::new("test"),
            gated_handler(Arc::clone(&state), Arc::clone(&gate)),
        )
        .distribution_function(|_| None::<()>)
        .update_queue_limit(2)
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let dispatching = tokio::spawn(async move {
            for id in 1..=5 {
                dispatcher
                    .process_update::<Infallible, _>(Ok(update(id)), &listener_error_handler)
                    .await;
            }
        });

        // The first two updates enter handlers; the third blocks the
        // dispatching loop on the global limit (backpressure).
        wait_until(|| state.lock().expect("test mutex is not poisoned").started == 2).await;
        tokio::task::yield_now().await;
        {
            let state = state.lock().expect("test mutex is not poisoned");
            assert_eq!(state.started, 2);
            assert_eq!(state.max_running, 2);
            assert_eq!(state.running, 2);
        }

        // Release everything; the remaining updates must keep the global
        // bound while flowing through.
        gate.add_permits(5);
        wait_until(|| state.lock().expect("test mutex is not poisoned").started == 5).await;
        gate.add_permits(5);
        dispatching.await.expect("the dispatching task panicked");

        let state = state.lock().expect("test mutex is not poisoned");
        // The unkeyed path gives no completion-order guarantee; assert the
        // set of processed updates, not an accidental scheduler order.
        assert_eq!(
            state.entered.iter().copied().collect::<std::collections::BTreeSet<_>>(),
            [UpdateId(1), UpdateId(2), UpdateId(3), UpdateId(4), UpdateId(5)].into_iter().collect()
        );
        assert_eq!(state.max_running, 2);
        assert_eq!(state.running, 0);
    }

    #[cfg(feature = "update-queue-limit")]
    #[tokio::test]
    async fn update_queue_limit_is_released_on_handler_panic() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher = Dispatcher::<_, Infallible, _>::builder(
            Bot::new("test"),
            dptree::entry().endpoint(dptree::di::Asyncify({
                let seen_updates = Arc::clone(&seen_updates);
                move |update: Update| -> Result<(), Infallible> {
                    seen_updates.lock().expect("test mutex is not poisoned").push(update.id);
                    if update.id == UpdateId(1) {
                        panic!("test: handler panic under the global limit");
                    }
                    Ok(())
                }
            })),
        )
        .distribution_function(|_| None::<()>)
        .update_queue_limit(1)
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;

        // The limit is 1 and the first handler panicked: processing the
        // second update must still acquire the released permit. With a leak,
        // this would hang; the timeout turns the leak into a failure.
        tokio::time::timeout(
            Duration::from_secs(5),
            dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler),
        )
        .await
        .expect("the global limit permit must be released after a handler panic");

        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 2).await;
        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2)]
        );
    }

    #[cfg(feature = "update-queue-limit")]
    #[tokio::test]
    async fn update_queue_limit_is_released_on_undeliverable_update() {
        let policy_errors = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::<_, Infallible, _>::builder(Bot::new("test"), dptree::entry())
                .worker_error_handler(test_policy(&policy_errors))
                .update_queue_limit(1)
                .build();
        dispatcher.set_worker_factory(dead_worker_factory);

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        // Both the original and the replacement worker are dead on arrival,
        // so the update is reported undeliverable, releasing its permit.
        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;

        // With a permit leak, this second dispatch would hang on the global
        // limit; the timeout turns the leak into a failure.
        tokio::time::timeout(
            Duration::from_secs(5),
            dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler),
        )
        .await
        .expect("the global limit permit must be released after an undeliverable update");

        let policy_errors = policy_errors.lock().expect("test mutex is not poisoned");
        assert_eq!(policy_errors.len(), 2);
        assert!(matches!(policy_errors[0], WorkerError::UpdateUndeliverable { .. }));
        assert!(matches!(policy_errors[1], WorkerError::UpdateUndeliverable { .. }));
    }

    #[cfg(feature = "update-queue-limit")]
    #[tokio::test]
    async fn update_queue_limit_is_released_on_worker_cancellation() {
        use tokio::sync::Semaphore;

        let state = Arc::new(Mutex::new(GatedState::default()));
        let gate = Arc::new(Semaphore::new(0));

        let deps = WorkerDeps::<Infallible> {
            dependencies: Arc::new(DependencyMap::new()),
            handler: Arc::new(gated_handler(Arc::clone(&state), Arc::clone(&gate))),
            default_handler: Arc::new(|_| Box::pin(async {})),
            error_handler: LoggingErrorHandler::new(),
            worker_error_handler: LoggingErrorHandler::new(),
        };

        let semaphore = Arc::new(Semaphore::new(2));
        let worker =
            spawn_worker(deps, Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)), 1, None);

        // Update 1 is picked up by the worker and blocks in its handler;
        // update 2 stays queued in the worker channel behind it. Both hold
        // a permit of the global limit.
        let permit = semaphore.clone().acquire_owned().await.expect("semaphore is open");
        worker
            .tx
            .send(UpdateWithPermit { update: update(1), permit: Some(permit) })
            .await
            .expect("the worker channel is open");
        let permit = semaphore.clone().acquire_owned().await.expect("semaphore is open");
        worker
            .tx
            .send(UpdateWithPermit { update: update(2), permit: Some(permit) })
            .await
            .expect("the worker channel is open");

        wait_until(|| state.lock().expect("test mutex is not poisoned").started == 1).await;
        assert_eq!(semaphore.available_permits(), 0, "queued + running hold all permits");

        // Cancelling the worker task mid-processing must release the running
        // update's permit; otherwise the global limit would leak a slot per
        // cancel. The queued update's permit is released when its item is
        // finally dropped: since B5-D02 the receiver is shared, so the
        // buffered item survives the task abort (a successor worker would
        // drain it in order) and is only dropped once the retaining
        // `Worker` (channel sender + shared receiver) is gone.
        worker.handle.abort();

        let error = tokio::time::timeout(Duration::from_secs(5), worker.handle)
            .await
            .expect("the aborted worker must terminate")
            .expect_err("the blocked worker cannot finish before cancellation");
        assert!(error.is_cancelled());
        assert_eq!(
            semaphore.available_permits(),
            1,
            "running permit released on abort; queued item preserved with the shared receiver"
        );
        drop(worker.tx);
        drop(worker.rx);
        assert_eq!(
            semaphore.available_permits(),
            2,
            "dropping the retained channel owners releases the queued permit (no leak)"
        );
    }

    #[cfg(feature = "update-queue-limit")]
    #[tokio::test]
    async fn update_queue_limit_cancellation_while_waiting_for_admission() {
        let policy_errors = Arc::new(Mutex::new(Vec::new()));
        let mut dispatcher =
            Dispatcher::<_, Infallible, _>::builder(Bot::new("test"), dptree::entry())
                .worker_error_handler(test_policy(&policy_errors))
                .update_queue_limit(1)
                .build();
        dispatcher.set_worker_factory(dead_worker_factory);

        let semaphore = Arc::clone(dispatcher.update_limit.as_ref().expect("limit configured"));
        let held = semaphore.clone().acquire_owned().await.expect("semaphore is open");
        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        {
            let admission = dispatcher.process_update(Ok(update(1)), &listener_error_handler);
            tokio::pin!(admission);
            assert!(futures::poll!(admission.as_mut()).is_pending());
        }
        assert_eq!(semaphore.available_permits(), 0);
        assert!(policy_errors.lock().expect("test mutex is not poisoned").is_empty());

        drop(held);
        assert_eq!(semaphore.available_permits(), 1);
        tokio::time::timeout(
            Duration::from_secs(5),
            dispatcher.process_update(Ok(update(2)), &listener_error_handler),
        )
        .await
        .expect("a cancelled admission must not prevent a later update from entering");

        assert_eq!(semaphore.available_permits(), 1);
        let errors = policy_errors.lock().expect("test mutex is not poisoned");
        assert!(matches!(
            errors.as_slice(),
            [WorkerError::UpdateUndeliverable { update, .. }] if update.id == UpdateId(2)
        ));
    }

    #[tokio::test]
    async fn undeliverable_update_is_reported_to_the_error_policy() {
        let policy_errors = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::<_, Infallible, _>::builder(Bot::new("test"), dptree::entry())
                .worker_error_handler(test_policy(&policy_errors))
                .build();
        dispatcher.set_worker_factory(dead_worker_factory);

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        // Both the original and the replacement worker are dead on arrival, so
        // the update cannot be delivered and must be reported.
        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;

        let policy_errors = policy_errors.lock().expect("test mutex is not poisoned");
        assert_eq!(policy_errors.len(), 1);
        match &policy_errors[0] {
            WorkerError::UpdateUndeliverable { update, first_termination, retry_termination } => {
                assert_eq!(update.id, UpdateId(1));
                assert_eq!(*first_termination, WorkerTermination::Finished);
                assert_eq!(*retry_termination, WorkerTermination::Finished);
            }
            error => panic!("expected UpdateUndeliverable, got {error:?}"),
        }
    }

    #[tokio::test]
    async fn panic_payload_with_panicking_destructor_does_not_kill_the_worker() {
        let seen_updates = Arc::new(Mutex::new(Vec::new()));

        let mut dispatcher =
            Dispatcher::builder(Bot::new("test"), panic_any_handler(Arc::clone(&seen_updates)))
                .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let update_1 = update(1);
        let key = default_distribution_function(&update_1).expect("the fixture has a chat");
        dispatcher.process_update::<Infallible, _>(Ok(update_1), &listener_error_handler).await;

        let worker_id = dispatcher.workers.get(&key).expect("worker exists").handle.id();

        dispatcher.process_update::<Infallible, _>(Ok(update(2)), &listener_error_handler).await;

        wait_until(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 2).await;

        // The panic payload carries a panicking destructor; the same worker
        // must survive both updates.
        assert_eq!(dispatcher.workers.get(&key).expect("worker exists").handle.id(), worker_id);
        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2)]
        );
    }

    /// An error handler that panics synchronously, before returning its
    /// future.
    struct SyncPanickingErrorHandler;

    impl ErrorHandler<String> for SyncPanickingErrorHandler {
        fn handle_error(self: Arc<Self>, _error: String) -> BoxFuture<'static, ()> {
            panic!("test: synchronous listener error handler panic");
        }
    }

    #[tokio::test]
    async fn panicking_listener_error_handler_does_not_terminate_the_dispatcher() {
        let mut dispatcher =
            Dispatcher::<_, Infallible, _>::builder(Bot::new("test"), dptree::entry()).build();

        // A direct `ErrorHandler` implementation that panics synchronously,
        // before returning its future, must not terminate the dispatcher.
        let listener_error_handler = Arc::new(SyncPanickingErrorHandler);

        dispatcher
            .process_update::<String, SyncPanickingErrorHandler>(
                Err("listener error".to_owned()),
                &listener_error_handler,
            )
            .await;

        // The dispatcher keeps dispatching after the contained panic.
        dispatcher
            .process_update::<Infallible, _>(
                Ok(update(1)),
                &Arc::new(|error: Infallible| async move { match error {} }),
            )
            .await;
        assert_eq!(dispatcher.workers.len(), 1);
    }

    #[tokio::test]
    async fn panicking_distribution_function_does_not_terminate_the_dispatcher() {
        let mut dispatcher =
            Dispatcher::<_, Infallible, _>::builder(Bot::new("test"), dptree::entry())
                .distribution_function::<()>(|_| panic!("test: distribution function panic"))
                .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        dispatcher.process_update::<Infallible, _>(Ok(update(1)), &listener_error_handler).await;

        // The unroutable update was dropped, no worker was created, and the
        // dispatcher is still alive.
        assert!(dispatcher.workers.is_empty());
        assert!(dispatcher.default_worker.is_none());
    }

    #[tokio::test]
    async fn worker_termination_extracts_panic_message() {
        let handle = tokio::spawn(async { panic!("worker task panicked") });
        let termination = await_worker_termination(handle).await;
        assert_eq!(
            termination,
            WorkerTermination::Panicked { message: Some("worker task panicked".to_owned()) }
        );
    }

    #[tokio::test]
    async fn worker_termination_reports_cancellation() {
        let handle = tokio::spawn(async { std::future::pending::<()>().await });
        handle.abort();
        let termination = await_worker_termination(handle).await;
        assert!(matches!(termination, WorkerTermination::Cancelled));
    }

    #[tokio::test]
    async fn worker_termination_reports_clean_finish() {
        let handle = tokio::spawn(async {});
        let termination = await_worker_termination(handle).await;
        assert!(matches!(termination, WorkerTermination::Finished));
    }

    /// State of the mock Bot API server used by the restart test.
    struct MockApiState {
        /// How many updates the first `get_updates` call returns as one
        /// batch (1 by default; more to exercise batched delivery).
        first_cycle_batch_size: u32,
        /// How many `getUpdates` requests the server has answered; used to
        /// prove that a backpressured loop does not poll the source again.
        get_updates_requests: u32,
        first_cycle_update_sent: bool,
        second_cycle_enabled: bool,
        second_cycle_update_sent: bool,
    }

    /// Spawns a minimal local Bot API server: `getMe` returns the bot
    /// information, `getUpdates` returns the first update during the first
    /// dispatch cycle and the second update once the test enables the second
    /// cycle, otherwise an empty list. One request per connection.
    /// A bounded mock server: the accept loop checks `stop` between
    /// connections and the thread can be joined by the test.
    struct MockApiServer {
        url: url::Url,
        stop: Arc<AtomicBool>,
        accept_handle: Option<thread::JoinHandle<()>>,
        /// Connection threads spawned so far, joined on teardown so that no
        /// mock thread outlives the test.
        connections: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
    }

    impl MockApiServer {
        fn stop(mut self) {
            self.stop.store(true, Ordering::Relaxed);
            self.accept_handle
                .take()
                .expect("the mock api accept thread handle is present")
                .join()
                .expect("the mock api accept thread panicked");
            let mut connections = self.connections.lock().expect("test mutex is not poisoned");
            for handle in connections.drain(..) {
                handle.join().expect("a mock api connection thread panicked");
            }
        }
    }

    impl Drop for MockApiServer {
        // A panicking test must not leave the accept thread running; the
        // connection threads are bounded by the idle deadline in
        // `serve_one_connection` and finish on their own.
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.accept_handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn spawn_mock_api(state: Arc<Mutex<MockApiState>>) -> MockApiServer {
        let listener = Arc::new(TcpListener::bind("127.0.0.1:0").expect("bind mock api server"));
        let addr = listener.local_addr().expect("mock api server address");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_for_thread = Arc::clone(&stop);
        let listener_for_thread = Arc::clone(&listener);
        let connections: Arc<Mutex<Vec<thread::JoinHandle<()>>>> = Arc::default();
        let connections_for_thread = Arc::clone(&connections);
        let accept_handle = thread::spawn(move || {
            listener_for_thread
                .set_nonblocking(true)
                .expect("set the mock api listener nonblocking");
            loop {
                if stop_for_thread.load(Ordering::Relaxed) {
                    return;
                }
                let stream = match listener_for_thread.accept() {
                    Ok((stream, _)) => stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => continue,
                };
                // Serve connections concurrently: the client may keep an
                // idle pooled connection open, and a sequential accept loop
                // would stall the next request on it. Each connection thread
                // is bounded by the idle deadline in `serve_one_connection`.
                let state = Arc::clone(&state);
                let handle = thread::spawn(move || serve_one_connection(stream, state));
                let mut connections =
                    connections_for_thread.lock().expect("test mutex is not poisoned");
                connections.retain(|handle| !handle.is_finished());
                connections.push(handle);
            }
        });
        MockApiServer {
            url: url::Url::parse(&format!("http://{addr}/")).expect("mock api url"),
            stop,
            accept_handle: Some(accept_handle),
            connections,
        }
    }

    fn serve_one_connection(mut stream: std::net::TcpStream, state: Arc<Mutex<MockApiState>>) {
        // Short timeouts let the loop notice silence; the idle deadline
        // below decides when a silent connection is actually dropped.
        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));

        let mut buf = Vec::new();
        let mut chunk = [0_u8; 4096];
        let mut last_progress = std::time::Instant::now();
        let head_end = loop {
            match stream.read(&mut chunk) {
                Ok(0) => return,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    last_progress = std::time::Instant::now();
                }
                Err(err)
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        || err.kind() == std::io::ErrorKind::TimedOut =>
                {
                    // Give up on a connection that stopped making progress:
                    // an HTTP client may keep one pooled and idle, and a
                    // partial header must not wait forever either.
                    if last_progress.elapsed() > Duration::from_secs(2) {
                        return;
                    }
                    continue;
                }
                Err(_) => return,
            }
            if let Some(pos) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let headers = String::from_utf8_lossy(&buf[..head_end]).to_lowercase();
        let content_length = headers
            .lines()
            .skip(1)
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);
        while buf.len() - head_end < content_length {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }

        let request = String::from_utf8_lossy(&buf).into_owned();
        let request_line = request.lines().next().unwrap_or("");
        let path = request_line
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .split('?')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();

        let body = if path.ends_with("/getme") {
            serde_json::json!({
                "ok": true,
                "result": {
                    "id": 42,
                    "is_bot": true,
                    "first_name": "Mock",
                    "username": "mock_bot",
                    "can_join_groups": false,
                    "can_read_all_group_messages": false,
                    "supports_inline_queries": false,
                    "needs_inline_query_location": false,
                    "can_connect_to_business": false,
                    "supports_guest_queries": false,
                    "supports_join_request_queries": false,
                    "has_topics_enabled": false,
                    "allows_users_to_create_topics": false,
                    "has_topic_sidebar": false,
                    "can_manage_bots": false,
                    "has_main_web_app": false
                }
            })
        } else if path.ends_with("/getupdates") {
            let mut state = state.lock().expect("mock api state is not poisoned");
            state.get_updates_requests += 1;
            let updates: Vec<serde_json::Value> = if !state.first_cycle_update_sent {
                state.first_cycle_update_sent = true;
                (1..=state.first_cycle_batch_size)
                    .map(|id| {
                        serde_json::to_value(update(id)).expect("the fixture update serializes")
                    })
                    .collect()
            } else if state.second_cycle_enabled && !state.second_cycle_update_sent {
                state.second_cycle_update_sent = true;
                vec![serde_json::to_value(update(2)).expect("the fixture update serializes")]
            } else {
                Vec::new()
            };
            serde_json::json!({ "ok": true, "result": updates })
        } else {
            serde_json::json!({ "ok": true, "result": true })
        };
        let body = body.to_string();

        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }

    /// The dispatcher can be fully shut down and started again: both cycles
    /// process their updates, and each shutdown completes for its waiter —
    /// including a waiter first polled after its shutdown has completed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dispatcher_restarts_after_full_shutdown() {
        use crate::update_listeners::Polling;

        let state = Arc::new(Mutex::new(MockApiState {
            first_cycle_batch_size: 1,
            get_updates_requests: 0,
            first_cycle_update_sent: false,
            second_cycle_enabled: false,
            second_cycle_update_sent: false,
        }));
        let server = spawn_mock_api(Arc::clone(&state));
        let url = server.url.clone();

        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let bot = Bot::new("123:test").set_api_url(url);

        let dispatcher =
            Dispatcher::builder(bot.clone(), recording_handler(Arc::clone(&seen_updates))).build();
        let token = dispatcher.shutdown_token();

        let listener_error_handler = Arc::new(|error: teloxide_core::RequestError| async move {
            log::error!("update listener failed: {error}");
        });

        // Cycle 1: process the first update, then shut down.
        let cycle1 = {
            let bot = bot.clone();
            let listener_error_handler = Arc::clone(&listener_error_handler);
            tokio::spawn(async move {
                let mut dispatcher = dispatcher;
                dispatcher
                    .dispatch_with_listener(
                        Polling::builder(bot).timeout(Duration::from_secs(1)).build(),
                        listener_error_handler,
                    )
                    .await;
                dispatcher
            })
        };

        wait_until_io(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 1).await;

        // The shutdown future is not polled until after the shutdown has
        // fully completed: it must still resolve. The dispatch task only
        // finishes once `dispatch_with_listener` has returned, so its
        // completion is a deterministic barrier for the full shutdown.
        let shutdown1 = token.shutdown().expect("the dispatcher is running");
        wait_until_io(|| cycle1.is_finished()).await;
        tokio::time::timeout(Duration::from_secs(5), shutdown1)
            .await
            .expect("the first shutdown future must resolve in time");

        let mut dispatcher = tokio::time::timeout(Duration::from_secs(5), cycle1)
            .await
            .expect("the first dispatch task must finish in time")
            .expect("the first dispatch task panicked");

        // Cycle 2: the dispatcher restarts and processes the second update.
        state.lock().expect("mock api state is not poisoned").second_cycle_enabled = true;
        let cycle2 = {
            let bot = bot.clone();
            let listener_error_handler = Arc::clone(&listener_error_handler);
            tokio::spawn(async move {
                dispatcher
                    .dispatch_with_listener(
                        Polling::builder(bot).timeout(Duration::from_secs(1)).build(),
                        listener_error_handler,
                    )
                    .await;
            })
        };

        wait_until_io(|| seen_updates.lock().expect("test mutex is not poisoned").len() == 2).await;

        let shutdown2 = token.shutdown().expect("the dispatcher runs again after restart");
        wait_until_io(|| cycle2.is_finished()).await;
        tokio::time::timeout(Duration::from_secs(5), shutdown2)
            .await
            .expect("the second shutdown future must resolve in time");
        tokio::time::timeout(Duration::from_secs(5), cycle2)
            .await
            .expect("the second dispatch task must finish in time")
            .expect("the second dispatch task panicked");

        assert_eq!(
            *seen_updates.lock().expect("test mutex is not poisoned"),
            vec![UpdateId(1), UpdateId(2)]
        );

        server.stop();
    }

    /// An update listener whose stream is continuously ready: every poll
    /// immediately yields the next update, until the stop token handed out by
    /// [`crate::update_listeners::UpdateListener::stop_token`] is fired. It
    /// models an eager update source that starves a shutdown check which
    /// polls the update stream before the stop observation.
    ///
    /// The stream yields clones of a single pre-deserialized prototype: the
    /// JSON deserializer must not run on the dispatcher's poll stack, where
    /// the large debug-build frames of the dispatch cycle leave little room
    /// for its recursion.
    struct AlwaysReadyListener {
        stop_token: crate::stop::StopToken,
        stopped: std::sync::Arc<crate::stop::StopFlag>,
        prototype: Update,
    }

    impl AlwaysReadyListener {
        fn new() -> Self {
            let (stop_token, flag) = crate::stop::mk_stop_token();
            Self { stop_token, stopped: std::sync::Arc::new(flag), prototype: update(0) }
        }
    }

    impl crate::update_listeners::UpdateListener for AlwaysReadyListener {
        type Err = Infallible;

        fn stop_token(&mut self) -> crate::stop::StopToken {
            self.stop_token.clone()
        }
    }

    impl<'a> crate::update_listeners::AsUpdateStream<'a> for AlwaysReadyListener {
        type StreamErr = Infallible;
        type Stream =
            std::pin::Pin<Box<dyn futures::Stream<Item = Result<Update, Infallible>> + Send + 'a>>;

        fn as_stream(&'a mut self) -> Self::Stream {
            let stopped = std::sync::Arc::clone(&self.stopped);
            let prototype = self.prototype.clone();
            Box::pin(futures::stream::unfold(
                (stopped, prototype, 1_u32),
                |(stopped, prototype, id)| async move {
                    if stopped.is_stopped() {
                        None
                    } else {
                        let mut upd = prototype.clone();
                        upd.id = UpdateId(id);
                        Some((Ok(upd), (stopped, prototype, id + 1)))
                    }
                },
            ))
        }
    }

    #[tokio::test]
    async fn dropping_dispatch_cycle_releases_admitted_shutdown() {
        use crate::{stop::StopToken, update_listeners::StatefulListener};

        let bot = Bot::new("123:test");
        let mut dispatcher =
            Dispatcher::builder(bot, dptree::endpoint(|| async { Ok::<(), Infallible>(()) }))
                .build();
        let token = dispatcher.shutdown_token();
        let listener = StatefulListener::new(
            crate::stop::mk_stop_token().0,
            |_: &mut StopToken| futures::stream::pending::<Result<Update, Infallible>>(),
            |stop: &mut StopToken| stop.clone(),
        );
        let handler = Arc::new(|err: Infallible| async move { match err {} });
        let mut cycle = Box::pin(dispatcher.start_listening(listener, handler, None));
        assert!(futures::poll!(cycle.as_mut()).is_pending());
        let waiter = token.shutdown().expect("dispatcher is running");
        tokio::pin!(waiter);
        assert!(futures::poll!(waiter.as_mut()).is_pending());
        drop(cycle);
        assert!(futures::poll!(waiter.as_mut()).is_ready());
        assert!(token.shutdown().is_err());
    }

    /// An always-ready update listener must not starve the shutdown
    /// observation: a recorded stop wins over the next ready update, the stop
    /// token is fired, the listener winds down, and the dispatch cycle —
    /// including its admitted updates — finishes within bounded time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_is_observed_despite_an_always_ready_listener() {
        let state = Arc::new(Mutex::new(MockApiState {
            first_cycle_batch_size: 1,
            get_updates_requests: 0,
            first_cycle_update_sent: false,
            second_cycle_enabled: false,
            second_cycle_update_sent: false,
        }));
        let server = spawn_mock_api(Arc::clone(&state));
        let bot = Bot::new("123:test").set_api_url(server.url.clone());

        let seen_updates = Arc::new(Mutex::new(Vec::new()));
        let dispatcher =
            Dispatcher::builder(bot.clone(), recording_handler(Arc::clone(&seen_updates))).build();
        let token = dispatcher.shutdown_token();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let cycle = {
            let mut dispatcher = dispatcher;
            tokio::spawn(async move {
                dispatcher
                    .dispatch_with_listener(AlwaysReadyListener::new(), listener_error_handler)
                    .await;
            })
        };

        // The eager listener floods updates; wait until at least one has been
        // processed, then request the shutdown while the flood continues.
        wait_until_io(|| !seen_updates.lock().expect("test mutex is not poisoned").is_empty())
            .await;
        let shutdown = token.shutdown().expect("the dispatcher is running");

        tokio::time::timeout(Duration::from_secs(5), shutdown)
            .await
            .expect("the shutdown future must resolve despite an always-ready listener");
        tokio::time::timeout(Duration::from_secs(5), cycle)
            .await
            .expect("the dispatch cycle must finish in time")
            .expect("the dispatch task panicked");

        // Every admitted update was processed: the recorded ids are the
        // contiguous range `1..=n`, with no gaps and no duplicates.
        let seen = seen_updates.lock().expect("test mutex is not poisoned").clone();
        let mut sorted = seen.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), seen.len(), "no update may be processed twice");
        let expected: Vec<UpdateId> = (1..=seen.len() as u32).map(UpdateId).collect();
        assert_eq!(sorted, expected, "no admitted update may be lost");

        server.stop();
    }
    /// The global limit counts queued and running updates together: with one
    /// update running in a handler and the next one queued in the same
    /// worker's channel, the semaphore is fully consumed and a third update
    /// is backpressured until both finish.
    #[cfg(feature = "update-queue-limit")]
    #[tokio::test]
    async fn update_queue_limit_counts_queued_and_running_together() {
        use tokio::sync::Semaphore;

        let state = Arc::new(Mutex::new(GatedState::default()));
        let gate = Arc::new(Semaphore::new(0));

        // All updates share one distribution key, so they are served by one
        // worker: a second admitted update is queued in that worker's
        // channel while the first one is still running.
        let mut dispatcher = Dispatcher::<_, Infallible, _>::builder(
            Bot::new("test"),
            gated_handler(Arc::clone(&state), Arc::clone(&gate)),
        )
        .distribution_function(|_| Some(()))
        .update_queue_limit(2)
        .build();

        let listener_error_handler = Arc::new(|error: Infallible| async move { match error {} });

        let semaphore =
            Arc::clone(dispatcher.update_limit.as_ref().expect("the update queue limit is set"));

        let dispatching = tokio::spawn(async move {
            for id in 1..=3 {
                dispatcher
                    .process_update::<Infallible, _>(Ok(update(id)), &listener_error_handler)
                    .await;
            }
        });

        // Update 1 runs; update 2 is admitted and queued in the worker
        // channel; update 3 blocks the loop on the global limit.
        wait_until(|| state.lock().expect("test mutex is not poisoned").started == 1).await;
        wait_until(|| semaphore.available_permits() == 0).await;
        tokio::task::yield_now().await;
        {
            let state = state.lock().expect("test mutex is not poisoned");
            assert_eq!(state.started, 1, "only one update may be running");
            assert_eq!(state.running, 1);
        }
        assert_eq!(semaphore.available_permits(), 0, "queued + running hold all permits");

        // Let everything through: the queued update runs after the running
        // one, then the backpressured update is admitted.
        gate.add_permits(5);
        wait_until(|| state.lock().expect("test mutex is not poisoned").started == 3).await;
        gate.add_permits(5);
        tokio::time::timeout(Duration::from_secs(5), dispatching)
            .await
            .expect("the dispatching task must finish in time")
            .expect("the dispatching task panicked");

        let state = state.lock().expect("test mutex is not poisoned");
        assert_eq!(
            state.entered.iter().copied().collect::<std::collections::BTreeSet<_>>(),
            [UpdateId(1), UpdateId(2), UpdateId(3)].into_iter().collect()
        );
        assert_eq!(state.running, 0);
        // Every permit is back in the semaphore: none leaked.
        assert_eq!(semaphore.available_permits(), 2);
    }

    /// The builder validates the limit eagerly: 0 can never make progress.
    #[cfg(feature = "update-queue-limit")]
    #[test]
    #[should_panic(expected = "the update queue limit must be at least 1")]
    fn update_queue_limit_builder_panics_on_zero() {
        let _ = Dispatcher::<_, Infallible, _>::builder(Bot::new("test"), echo_handler())
            .update_queue_limit(0);
    }

    /// Values above `Semaphore::MAX_PERMITS` cannot be represented by the
    /// backing semaphore and must not panic only later, inside `build`.
    #[cfg(feature = "update-queue-limit")]
    #[test]
    #[should_panic(expected = "the update queue limit must be at least 1")]
    fn update_queue_limit_builder_panics_above_max_permits() {
        let _ = Dispatcher::<_, Infallible, _>::builder(Bot::new("test"), echo_handler())
            .update_queue_limit(tokio::sync::Semaphore::MAX_PERMITS + 1);
    }

    /// The upper boundary itself is accepted.
    #[cfg(feature = "update-queue-limit")]
    #[test]
    fn update_queue_limit_builder_accepts_max_permits() {
        let _ = Dispatcher::<_, Infallible, _>::builder(Bot::new("test"), echo_handler())
            .update_queue_limit(tokio::sync::Semaphore::MAX_PERMITS)
            .build();
    }

    /// The permit option rides along with every worker channel item even
    /// when no limit is configured; keep its cost exactly as documented.
    #[cfg(feature = "update-queue-limit")]
    #[test]
    fn update_queue_limit_idle_overhead_is_the_documented_option_size() {
        assert_eq!(std::mem::size_of::<Option<OwnedSemaphorePermit>>(), 16);
        assert_eq!(
            std::mem::size_of::<UpdateWithPermit>(),
            std::mem::size_of::<Update>() + 16,
            "the permit option must stay the only additional channel item field"
        );
    }

    /// Backpressure over the public API: with a real polling listener and a
    /// batched `get_updates` response, a shutdown requested while the loop
    /// is blocked on the global limit is not lost — the dispatcher finishes
    /// once the blocked admission completes and the remaining update is
    /// processed.
    ///
    /// The test-only admission-attempt signal proves that the backpressured
    /// update was actually pulled and is suspended on the semaphore
    /// acquisition (the earlier version only waited for the first handler
    /// to start, which could not distinguish this from the update never
    /// having been pulled), and the mock server's `getUpdates` counter
    /// proves that the suspended loop does not poll the source again.
    #[cfg(feature = "update-queue-limit")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn update_queue_limit_backpressure_with_public_listener_shutdown() {
        use crate::update_listeners::Polling;
        use tokio::sync::Semaphore;

        let state = Arc::new(Mutex::new(MockApiState {
            // One batch delivering both updates: the first runs, the second
            // is backpressured behind the global limit.
            first_cycle_batch_size: 2,
            get_updates_requests: 0,
            first_cycle_update_sent: false,
            second_cycle_enabled: false,
            second_cycle_update_sent: false,
        }));
        let server = spawn_mock_api(Arc::clone(&state));
        let url = server.url.clone();

        let handler_state = Arc::new(Mutex::new(GatedState::default()));
        let gate = Arc::new(Semaphore::new(0));
        let bot = Bot::new("123:test").set_api_url(url);

        let dispatcher = Dispatcher::builder(
            bot.clone(),
            gated_handler(Arc::clone(&handler_state), Arc::clone(&gate)),
        )
        .distribution_function(|_| None::<()>)
        .update_queue_limit(1)
        .build();
        let token = dispatcher.shutdown_token();
        // The dispatcher is moved into the cycle task; keep a handle to its
        // test-only admission counter for the deterministic observations.
        let admission_attempts = Arc::clone(&dispatcher.admission_attempts);

        let listener_error_handler = Arc::new(|error: teloxide_core::RequestError| async move {
            log::error!("update listener failed: {error}");
        });

        let cycle = {
            let bot = bot.clone();
            let listener_error_handler = Arc::clone(&listener_error_handler);
            tokio::spawn(async move {
                let mut dispatcher = dispatcher;
                dispatcher
                    .dispatch_with_listener(
                        Polling::builder(bot).timeout(Duration::from_secs(1)).build(),
                        listener_error_handler,
                    )
                    .await;
                dispatcher
            })
        };

        // Update 1 runs and blocks in its handler; update 2 waits behind the
        // limit of one. The condition depends on real socket round trips.
        wait_until_io(|| handler_state.lock().expect("test mutex is not poisoned").started == 1)
            .await;

        // Deterministic admission-attempt proof: the loop has pulled update 2
        // from the source and is suspended on the global-limit acquisition —
        // the only permit is held by the blocked handler, so this attempt
        // cannot complete. Without this signal the assertions below would
        // also hold if update 2 had never been pulled.
        wait_until_io(|| admission_attempts.load(std::sync::atomic::Ordering::SeqCst) >= 2).await;
        assert_eq!(
            handler_state.lock().expect("test mutex is not poisoned").started,
            1,
            "update 2 must stay unadmitted while update 1 holds the only permit",
        );

        // Source polling backpressure: the batched response was delivered by
        // a single `getUpdates` request, and the loop suspended on the limit
        // must not poll the source again.
        assert_eq!(
            state.lock().expect("mock api state is not poisoned").get_updates_requests,
            1,
            "the loop suspended on the limit must not poll the update source",
        );

        let shutdown = token.shutdown().expect("the dispatcher is running");
        tokio::pin!(shutdown);

        // Stop observation before the permit is released: the dispatcher
        // cannot have completed while the handler holds the only permit, so
        // the shutdown future is still pending. This is a deterministic
        // negative check, not a sleep.
        assert!(
            futures::poll!(shutdown.as_mut()).is_pending(),
            "the dispatcher must not complete while a backpressured admission is pending"
        );

        // Releasing the handler lets the loop admit update 2, and the
        // level-triggered stop observation then finishes the dispatcher.
        gate.add_permits(10);
        wait_until_io(|| {
            let state = handler_state.lock().expect("test mutex is not poisoned");
            state.entered.len() == 2
        })
        .await;
        gate.add_permits(10);

        tokio::time::timeout(Duration::from_secs(5), shutdown.as_mut())
            .await
            .expect("the shutdown must resolve after the backpressured update is processed");

        // Stop observation after the permit is released: the stop was
        // observed at the top of the loop, not by pulling a further update —
        // exactly two `getUpdates` requests were made: the batched delivery
        // and the listener's graceful-shutdown offset commit (an empty
        // `timeout = 0, limit = 1` request by design); no update was pulled
        // by it, as the admission counter below proves.
        assert_eq!(
            state.lock().expect("mock api state is not poisoned").get_updates_requests,
            2,
            "the stop must be observed without pulling a further update",
        );
        assert_eq!(
            admission_attempts.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "no update beyond the backpressured one may be attempted",
        );
        tokio::time::timeout(Duration::from_secs(5), cycle)
            .await
            .expect("the dispatch task must finish in time")
            .expect("the dispatch task panicked");

        let handler_state = handler_state.lock().expect("test mutex is not poisoned");
        assert_eq!(
            handler_state.entered.iter().copied().collect::<std::collections::BTreeSet<_>>(),
            [UpdateId(1), UpdateId(2)].into_iter().collect()
        );
        assert_eq!(handler_state.running, 0);

        server.stop();
    }
    #[test]
    fn worker_queue_size_accepts_boundaries_without_allocating() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let builder = Dispatcher::builder(Bot::new("test"), panicking_handler(Arc::clone(&seen)));
        let _ = builder.worker_queue_size(1);
        let builder = Dispatcher::builder(Bot::new("test"), panicking_handler(Arc::clone(&seen)));
        let _ = builder.worker_queue_size(tokio::sync::Semaphore::MAX_PERMITS);
    }

    #[test]
    #[should_panic(expected = "worker queue size must be at least 1")]
    fn worker_queue_size_rejects_zero() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let _ = Dispatcher::builder(Bot::new("test"), panicking_handler(seen)).worker_queue_size(0);
    }

    #[test]
    #[should_panic(expected = "exceeds the Tokio channel capacity limit")]
    fn worker_queue_size_rejects_above_tokio_limit() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let _ = Dispatcher::builder(Bot::new("test"), panicking_handler(seen))
            .worker_queue_size(tokio::sync::Semaphore::MAX_PERMITS + 1);
    }
}
