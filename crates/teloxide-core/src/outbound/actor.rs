//! The outbound queue actor, handle and completion-aware permit.
//!
//! A thin Tokio actor over the pure [`SchedulerState`]. The actor owns the
//! mutable scheduling state and processes commands (enqueue, cancel,
//! complete, penalize, limits, snapshot, shutdown), runs the admission loop
//! on every wake-up and sleeps until the next scheduler deadline — never
//! polling, never scanning all jobs per tick.
//!
//! Backpressure: the enqueue ingress is a bounded channel of capacity
//! [`OutboundSettings::queue_capacity`]; an acquire that cannot be admitted
//! fails fast with [`OutboundQueueError::QueueFull`] instead of growing
//! memory. Inside the scheduler the backlog is bounded the same way (a
//! latest-wins replacement does not grow the backlog and is admitted even
//! at capacity).
//!
//! Lifecycle commands (cancel, complete, penalize, limits, snapshot,
//! shutdown) flow through a separate unbounded channel: `Drop`-based
//! completions are synchronous and can never await a bounded send, and a
//! saturated ingress must not delay them. The actor exits when every
//! external enqueue sender is dropped — it mints permits with its own
//! lifecycle sender, which never keeps the ingress alive.
//!
//! The actor's clock: the scheduler is a pure state machine over
//! `std::time::Instant`. The actor derives its `now` from the Tokio clock,
//! so `#[tokio::test(start_paused = true)]` tests drive the scheduler
//! deterministically.

use std::{
    collections::HashMap,
    future::Future,
    num::NonZeroUsize,
    panic::AssertUnwindSafe,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, AtomicU8, Ordering},
        mpsc::SyncSender,
        Arc,
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};

use futures::FutureExt;
use tokio::sync::{mpsc, oneshot};

use super::{
    observability::{
        OutboundEvent, OutboundEventKind, OutboundObserver, OBSERVER_CHANNEL_CAPACITY,
    },
    scheduler::{EnqueueOptions, SchedulerState},
    types::{
        EnqueueError, Grant, JobId, OutboundAcquireError, OutboundClassLimits, OutboundCompletion,
        OutboundCorrelationId, OutboundEnqueueMode, OutboundLaneKey, OutboundLaneMode,
        OutboundLimits, OutboundMeta, OutboundMetadata, OutboundQueueError, OutboundScope,
        OutboundSetLimitsError, OutboundSettings, OutboundSnapshot, SchedulerConfigError,
        SchedulerWakeup,
    },
};

/// A running outbound queue.
///
/// Clone-friendly facade over the [`OutboundQueueHandle`]; the actor task is
/// spawned by [`OutboundQueue::new_spawn`] or driven by the caller via the
/// future returned from [`OutboundQueue::new`].
#[derive(Clone, Debug)]
pub struct OutboundQueue {
    handle: OutboundQueueHandle,
}

impl OutboundQueue {
    /// Creates the queue and returns the handle plus the actor future.
    /// The caller decides how to drive the future (spawn it, run it in a
    /// background task, or await it).
    pub fn new(
        settings: OutboundSettings,
    ) -> Result<(Self, impl Future<Output = ()>), SchedulerConfigError> {
        let (handle, actor) =
            OutboundQueueHandle::new_with_class_limits(settings, OutboundClassLimits::default())?;
        Ok((Self { handle }, actor.run()))
    }

    /// Creates the queue and spawns the actor on the current Tokio runtime.
    pub fn new_with_class_limits(
        settings: OutboundSettings,
        class_limits: OutboundClassLimits,
    ) -> Result<(Self, impl Future<Output = ()>), SchedulerConfigError> {
        let (handle, actor) = OutboundQueueHandle::new_with_class_limits(settings, class_limits)?;
        Ok((Self { handle }, actor.run()))
    }

    pub fn new_spawn(settings: OutboundSettings) -> Result<Self, SchedulerConfigError> {
        let (queue, actor) = Self::new(settings)?;
        tokio::spawn(actor);
        Ok(queue)
    }

    pub fn new_spawn_with_class_limits(
        settings: OutboundSettings,
        class_limits: OutboundClassLimits,
    ) -> Result<Self, SchedulerConfigError> {
        let (queue, actor) = Self::new_with_class_limits(settings, class_limits)?;
        tokio::spawn(actor);
        Ok(queue)
    }

    pub fn handle(&self) -> &OutboundQueueHandle {
        &self.handle
    }

    pub fn into_handle(self) -> OutboundQueueHandle {
        self.handle
    }

    /// Installs an observer for lifecycle events emitted by this queue.
    pub fn with_observer(self, observer: Arc<dyn OutboundObserver>) -> Self {
        self.handle.set_observer(observer);
        self
    }
}

const TOKEN_PENDING: u8 = 0;
const TOKEN_CANCELLED: u8 = 1;
const TOKEN_ACCEPTED: u8 = 2;
const TOKEN_TERMINAL: u8 = 3;

fn cancel_token(state: &AtomicU8) -> bool {
    state
        .compare_exchange(TOKEN_PENDING, TOKEN_CANCELLED, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
        || state
            .compare_exchange(TOKEN_ACCEPTED, TOKEN_CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
}

/// Command sent to the actor.
enum OutboundCommand {
    Enqueue {
        metadata: OutboundMetadata,
        lane: Option<OutboundLaneKey>,
        lane_mode: Option<OutboundLaneMode>,
        mode: OutboundEnqueueMode,
        correlation_id: Option<OutboundCorrelationId>,
        /// Unique cancellation identity of the acquire future. The caller
        /// can cancel a job with `Cancel { token }` BEFORE the actor has
        /// mapped the token to a `JobId` (the enqueue command may still be
        /// in flight): the actor keeps both directions (`pending_tokens`
        /// in flight); the shared token state linearizes cancellation
        /// against actor acceptance.
        token: u64,
        /// Shared state linearizes cancellation against actor acceptance.
        token_state: Arc<AtomicU8>,
        /// Resolves with the job id (or the enqueue error).
        response: oneshot::Sender<Result<JobId, OutboundQueueError>>,
        /// Resolves when the job is granted (or superseded, or closed).
        /// Created by the acquire future itself, so dropping the future in
        /// ANY state drops this receiver: a grant delivered afterwards
        /// fails to send and the job is completed as cancelled instead of
        /// leaking an in-flight slot.
        granted: oneshot::Sender<AcquireResult>,
    },
    Cancel {
        token: u64,
    },
    Start {
        job_id: JobId,
        correlation_id: Option<OutboundCorrelationId>,
    },
    Complete {
        job_id: JobId,
        correlation_id: Option<OutboundCorrelationId>,
        token_state: Arc<AtomicU8>,
        outcome: OutboundCompletion,
        /// When the caller observed the outcome, on the Tokio clock. The
        /// `RetryAfter` penalty deadline is anchored HERE, so a completion
        /// processed late by the actor cannot extend a freeze beyond what
        /// the caller saw (the legacy worker freezes until the absolute
        /// `until` computed at the error site).
        observed_at: tokio::time::Instant,
        /// Resolved once the completion is applied; used by
        /// [`OutboundPermit::complete_and_await`] as a per-request barrier.
        ack: Option<oneshot::Sender<()>>,
    },
    Penalize {
        scope: OutboundScope,
        duration: Duration,
    },
    GetLimits {
        response: oneshot::Sender<OutboundLimits>,
    },
    SetLimits {
        limits: OutboundLimits,
        response: oneshot::Sender<Result<(), SchedulerConfigError>>,
    },
    GetClassLimits {
        response: oneshot::Sender<OutboundClassLimits>,
    },
    SetClassLimits {
        limits: OutboundClassLimits,
        response: oneshot::Sender<Result<(), SchedulerConfigError>>,
    },
    SetObserver {
        observer: Option<Arc<dyn OutboundObserver>>,
    },
    GetSnapshot {
        response: oneshot::Sender<OutboundSnapshot>,
    },
    Shutdown,
}

/// How a waiter resolves once its job is enqueued.
enum AcquireResult {
    /// The job was granted; the permit is owned by whoever holds this
    /// message. If the acquire future dies before polling it, the buffered
    /// permit is dropped and its `Drop` reports `CancelledAfterGrant` —
    /// an in-flight slot or lane lock can never leak.
    Granted(OutboundPermit),
    /// The job was superseded by a latest-wins replacement.
    Superseded,
    /// The actor shut down before the job was granted.
    Closed,
}

/// Clone-friendly client handle of the outbound queue.
///
/// The handle owns two channels: a **bounded enqueue channel** (capacity
/// `OutboundSettings::queue_capacity`) for new requests and an unbounded
/// lifecycle channel for cancellation, completion, penalties, settings and
/// shutdown. The actor exits when every external enqueue sender is dropped
/// (the lifecycle channel may stay open — the actor mints permits with its
/// own lifecycle sender, but that never keeps the ingress alive).
#[derive(Clone, Debug)]
pub struct OutboundQueueHandle {
    enqueue: mpsc::Sender<OutboundCommand>,
    lifecycle: mpsc::UnboundedSender<OutboundCommand>,
    next_lane_id: Arc<AtomicU64>,
    next_token: Arc<AtomicU64>,
}

impl OutboundQueueHandle {
    fn new_with_class_limits(
        settings: OutboundSettings,
        class_limits: OutboundClassLimits,
    ) -> Result<(Self, OutboundActor), SchedulerConfigError> {
        if settings.queue_capacity == 0 {
            // tokio's bounded channels require a positive buffer; a zero
            // capacity queue could admit nothing anyway.
            return Err(SchedulerConfigError::ZeroQueueCapacity);
        }
        let scheduler =
            SchedulerState::new_with_class_limits(settings.limits, class_limits, settings.aging)?;
        // The enqueue ingress is bounded by the queue capacity: an acquire
        // that cannot be admitted fails fast with `QueueFull` instead of
        // growing the channel without bound. Lifecycle commands (including
        // `Drop`-based completions) flow through an unbounded channel so a
        // synchronous `Drop` can never block.
        let (enqueue, enqueue_rx) = mpsc::channel(settings.queue_capacity);
        let (lifecycle, lifecycle_rx) = mpsc::unbounded_channel();
        let handle = Self {
            enqueue,
            lifecycle: lifecycle.clone(),
            next_lane_id: Arc::new(AtomicU64::new(0)),
            next_token: Arc::new(AtomicU64::new(0)),
        };
        let actor = OutboundActor {
            scheduler,
            waiters: HashMap::new(),
            pending_tokens: HashMap::new(),
            job_tokens: HashMap::new(),
            token_states: HashMap::new(),
            enqueue: enqueue_rx,
            lifecycle: lifecycle_rx,
            // The actor mints permits with this lifecycle sender. It is
            // deliberately not an enqueue sender: dropping every external
            // handle closes the ingress and ends the actor task.
            lifecycle_tx: lifecycle,
            observer: None,
            queue_capacity: settings.queue_capacity,
            base: Instant::now(),
            started_at: tokio::time::Instant::now(),
        };
        Ok((handle, actor))
    }

    /// Acquires a permit for an independent request (no ordering lane).
    ///
    /// The acquire is enqueued immediately; the returned future resolves
    /// with the permit once the scheduler grants it, or with an error if
    /// the queue is full or closed, or the job was superseded. Dropping the
    /// future before it resolves cancels the pending job.
    pub fn acquire(&self, metadata: OutboundMetadata) -> OutboundAcquire {
        self.acquire_inner(metadata, None, None, OutboundEnqueueMode::Fifo, None)
    }

    /// Acquires an independent request and associates it with an observer
    /// correlation id.
    pub fn acquire_with_correlation(
        &self,
        metadata: OutboundMetadata,
        correlation_id: OutboundCorrelationId,
    ) -> OutboundAcquire {
        self.acquire_inner(metadata, None, None, OutboundEnqueueMode::Fifo, Some(correlation_id))
    }

    /// Starts a TWO-PHASE acquire for an independent request (no ordering
    /// lane): the returned future resolves once the ACTOR ACCEPTED the job
    /// into the scheduler backlog — before any rate-limit wait — and hands
    /// the caller an [`OutboundGrant`] to await for the actual permit. The
    /// admission point is observable separately from the grant, e.g. to
    /// report a full backlog the moment the LAST slot is accepted, before
    /// the request is granted. Dropping the future before it resolves
    /// cancels the pending job.
    ///
    /// `pub(crate)` for now: only the `ThrottleCompat` layer needs the
    /// admission point; make it public (and re-export the phase types)
    /// when a second caller appears.
    #[cfg(any(feature = "throttle", test))]
    pub(crate) fn enqueue(&self, metadata: OutboundMetadata) -> OutboundEnqueue {
        self.enqueue_inner(metadata, None, None, OutboundEnqueueMode::Fifo, None)
    }

    /// Acquires a permit for a latest-wins slot: while the job is still
    /// pending, a later acquire with the same `user_key` (and compatible
    /// metadata) replaces it, and the replaced waiter resolves with
    /// [`OutboundAcquireError::Superseded`]. The replacement inherits the
    /// queue position and scheduling age of the superseded job.
    pub fn acquire_latest_wins(
        &self,
        metadata: OutboundMetadata,
        user_key: u64,
    ) -> OutboundAcquire {
        self.acquire_inner(
            metadata,
            None,
            None,
            OutboundEnqueueMode::ReplacePending { user_key },
            None,
        )
    }

    /// Creates a strictly FIFO ordering lane. At most one request of the
    /// lane is in flight at a time, and requests of the lane are granted in
    /// enqueue order regardless of priority. The lane is released on
    /// completion.
    pub fn serial_lane(&self) -> OutboundLane {
        self.new_lane(OutboundLaneMode::Serial)
    }

    /// Creates an ordering lane whose requests start strictly in enqueue
    /// order. Call [`OutboundPermit::start`] immediately before beginning
    /// the actual request; after that confirmation the next lane request may
    /// start while this one is still running.
    pub fn ordered_start_lane(&self) -> OutboundLane {
        self.new_lane(OutboundLaneMode::OrderedStart)
    }

    /// Creates a FIFO lane with bounded concurrent grants. Permit grants are
    /// ordered, while up to `max_in_flight` requests may remain active until
    /// completion. A completed permit frees one slot for the next lane head.
    pub fn bounded_ordered_start_lane(
        &self,
        max_in_flight: NonZeroUsize,
    ) -> OutboundOrderedStartLane {
        let key = OutboundLaneKey(self.next_lane_id.fetch_add(1, Ordering::Relaxed));
        OutboundOrderedStartLane { handle: self.clone(), key, max_in_flight }
    }

    fn new_lane(&self, mode: OutboundLaneMode) -> OutboundLane {
        let key = OutboundLaneKey(self.next_lane_id.fetch_add(1, Ordering::Relaxed));
        OutboundLane { handle: self.clone(), key, mode }
    }

    fn acquire_inner(
        &self,
        metadata: OutboundMetadata,
        lane: Option<OutboundLaneKey>,
        lane_mode: Option<OutboundLaneMode>,
        mode: OutboundEnqueueMode,
        correlation_id: Option<OutboundCorrelationId>,
    ) -> OutboundAcquire {
        OutboundAcquire {
            inner: AcquireInner::Enqueuing(Box::new(self.enqueue_inner(
                metadata,
                lane,
                lane_mode,
                mode,
                correlation_id,
            ))),
        }
    }

    fn enqueue_inner(
        &self,
        metadata: OutboundMetadata,
        lane: Option<OutboundLaneKey>,
        lane_mode: Option<OutboundLaneMode>,
        mode: OutboundEnqueueMode,
        correlation_id: Option<OutboundCorrelationId>,
    ) -> OutboundEnqueue {
        let (response, response_rx) = oneshot::channel();
        let (granted, granted_rx) = oneshot::channel();
        // The token is minted BEFORE the enqueue is sent: a `Cancel`
        // racing the acceptance references this identity, so the actor can
        // match it to the job whichever side arrives first.
        let token = self.next_token();
        let token_state = Arc::new(AtomicU8::new(TOKEN_PENDING));
        let command = OutboundCommand::Enqueue {
            metadata,
            lane,
            lane_mode,
            mode,
            correlation_id,
            token,
            token_state: token_state.clone(),
            response,
            granted,
        };
        let sent = match self.enqueue.try_send(command) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(command)) => {
                // The ingress is at capacity: fail fast, the actor never
                // saw the command. The response receiver is alive and
                // resolves the acquire with `QueueFull`.
                if let OutboundCommand::Enqueue { response, .. } = command {
                    let _ = response.send(Err(OutboundQueueError::QueueFull));
                }
                false
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                // The actor is gone; the acquire resolves with `Closed`
                // through the dropped response receiver.
                false
            }
        };
        OutboundEnqueue {
            handle: self.clone(),
            token,
            granted: Some(granted_rx),
            state: EnqueueState::Enqueuing(response_rx),
            token_state,
            sent,
        }
    }

    /// The current rate limits.
    pub async fn limits(&self) -> Option<OutboundLimits> {
        let (response, response_rx) = oneshot::channel();
        self.lifecycle.send(OutboundCommand::GetLimits { response }).ok()?;
        response_rx.await.ok()
    }

    /// Replaces the rate windows. The command wakes the actor immediately,
    /// so newly admissible candidates are granted without waiting for the
    /// next deadline.
    pub async fn set_limits(&self, limits: OutboundLimits) -> Result<(), OutboundSetLimitsError> {
        let (response, response_rx) = oneshot::channel();
        self.lifecycle
            .send(OutboundCommand::SetLimits { limits, response })
            .map_err(|_| OutboundSetLimitsError::Closed)?;
        match response_rx.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(OutboundSetLimitsError::Invalid(error)),
            Err(_) => Err(OutboundSetLimitsError::Closed),
        }
    }

    /// Replaces optional class-specific windows without changing ordinary
    /// global or per-chat limits.
    pub async fn set_class_limits(
        &self,
        limits: OutboundClassLimits,
    ) -> Result<(), OutboundSetLimitsError> {
        let (response, response_rx) = oneshot::channel();
        self.lifecycle
            .send(OutboundCommand::SetClassLimits { limits, response })
            .map_err(|_| OutboundSetLimitsError::Closed)?;
        match response_rx.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(OutboundSetLimitsError::Invalid(error)),
            Err(_) => Err(OutboundSetLimitsError::Closed),
        }
    }

    /// Returns the active class-specific windows.
    pub async fn class_limits(&self) -> Option<OutboundClassLimits> {
        let (response, response_rx) = oneshot::channel();
        self.lifecycle.send(OutboundCommand::GetClassLimits { response }).ok()?;
        response_rx.await.ok()
    }

    /// Installs or replaces the lifecycle observer.
    pub fn set_observer(&self, observer: Arc<dyn OutboundObserver>) {
        let _ = self.lifecycle.send(OutboundCommand::SetObserver { observer: Some(observer) });
    }

    /// Removes the lifecycle observer.
    pub fn clear_observer(&self) {
        let _ = self.lifecycle.send(OutboundCommand::SetObserver { observer: None });
    }

    /// A point-in-time snapshot of the queue state.
    pub async fn snapshot(&self) -> Option<OutboundSnapshot> {
        let (response, response_rx) = oneshot::channel();
        self.lifecycle.send(OutboundCommand::GetSnapshot { response }).ok()?;
        response_rx.await.ok()
    }

    /// Reports a `RetryAfter`-style penalty for a scope without an in-flight
    /// permit (e.g. after a retry sequence exhausted). The scope is blocked
    /// for the given duration.
    pub fn penalize(&self, scope: OutboundScope, duration: Duration) {
        let _ = self.lifecycle.send(OutboundCommand::Penalize { scope, duration });
    }

    /// Shuts the queue down: all pending waiters resolve with
    /// [`OutboundAcquireError::Closed`] and the actor task ends. Permits
    /// already granted stay valid until dropped; their completion messages
    /// are best-effort.
    pub fn shutdown(&self) {
        let _ = self.lifecycle.send(OutboundCommand::Shutdown);
    }

    fn cancel(&self, token: u64) {
        let _ = self.lifecycle.send(OutboundCommand::Cancel { token });
    }

    fn next_token(&self) -> u64 {
        self.next_token.fetch_add(1, Ordering::Relaxed)
    }
}

/// An ordering lane obtained from [`OutboundQueueHandle::serial_lane`] or
/// [`OutboundQueueHandle::ordered_start_lane`]. Requests are always granted
/// in enqueue order; the release point depends on the lane mode.
#[derive(Clone, Debug)]
pub struct OutboundLane {
    handle: OutboundQueueHandle,
    key: OutboundLaneKey,
    mode: OutboundLaneMode,
}

impl OutboundLane {
    /// Acquires a permit for a request of this lane. Requests are granted
    /// strictly in enqueue order. A serial lane waits for completion; an
    /// ordered-start lane waits until the previous permit is explicitly
    /// started (or cancelled after grant).
    pub fn acquire(&self, metadata: OutboundMetadata) -> OutboundAcquire {
        self.handle.acquire_inner(
            metadata,
            Some(self.key),
            Some(self.mode),
            OutboundEnqueueMode::Fifo,
            None,
        )
    }

    /// Acquires a lane request with an observer correlation id.
    pub fn acquire_with_correlation(
        &self,
        metadata: OutboundMetadata,
        correlation_id: OutboundCorrelationId,
    ) -> OutboundAcquire {
        self.handle.acquire_inner(
            metadata,
            Some(self.key),
            Some(self.mode),
            OutboundEnqueueMode::Fifo,
            Some(correlation_id),
        )
    }

    /// Latest-wins variant for a lane slot: replaces the pending job of the
    /// same `user_key` in this lane.
    pub fn acquire_latest_wins(
        &self,
        metadata: OutboundMetadata,
        user_key: u64,
    ) -> OutboundAcquire {
        self.handle.acquire_inner(
            metadata,
            Some(self.key),
            Some(self.mode),
            OutboundEnqueueMode::ReplacePending { user_key },
            None,
        )
    }
}

/// A FIFO ordering lane with a bounded number of concurrently active
/// permits. Unlike [`OutboundLane`], completions may arrive in any order.
#[derive(Clone, Debug)]
pub struct OutboundOrderedStartLane {
    handle: OutboundQueueHandle,
    key: OutboundLaneKey,
    max_in_flight: NonZeroUsize,
}

impl OutboundOrderedStartLane {
    /// Acquires the next permit in this lane's FIFO grant order.
    pub fn acquire(&self, metadata: OutboundMetadata) -> OutboundAcquire {
        self.handle.acquire_inner(
            metadata,
            Some(self.key),
            Some(OutboundLaneMode::BoundedOrderedStart(self.max_in_flight)),
            OutboundEnqueueMode::Fifo,
            None,
        )
    }

    /// Acquires a permit and associates it with an observer correlation id.
    pub fn acquire_with_correlation(
        &self,
        metadata: OutboundMetadata,
        correlation_id: OutboundCorrelationId,
    ) -> OutboundAcquire {
        self.handle.acquire_inner(
            metadata,
            Some(self.key),
            Some(OutboundLaneMode::BoundedOrderedStart(self.max_in_flight)),
            OutboundEnqueueMode::Fifo,
            Some(correlation_id),
        )
    }

    /// Latest-wins variant for a pending slot in this lane.
    pub fn acquire_latest_wins(
        &self,
        metadata: OutboundMetadata,
        user_key: u64,
    ) -> OutboundAcquire {
        self.handle.acquire_inner(
            metadata,
            Some(self.key),
            Some(OutboundLaneMode::BoundedOrderedStart(self.max_in_flight)),
            OutboundEnqueueMode::ReplacePending { user_key },
            None,
        )
    }
}

/// The pending state of an [`OutboundEnqueue`].
enum EnqueueState {
    /// The enqueue command was sent; waiting for the actor's response.
    Enqueuing(oneshot::Receiver<Result<JobId, OutboundQueueError>>),
    /// The future resolved; polling it again is a panic.
    Done,
}

/// The FIRST phase of a two-phase acquire (see
/// [`OutboundQueueHandle::enqueue`]): resolves once the actor ACCEPTED the
/// job into the scheduler backlog and hands the caller an
/// [`OutboundGrant`] to await for the actual permit. Errors (`QueueFull`,
/// `Closed`, ...) are resolved on this phase, exactly like the combined
/// acquire.
///
/// The grant receiver is owned by the future from the moment of creation,
/// not nested inside the enqueue reply: dropping the future in ANY state
/// drops the receiver, so a grant delivered afterwards is detected by the
/// actor (its waiter send fails) and the job is completed as cancelled
/// instead of leaking an in-flight slot or a lane lock.
pub(crate) struct OutboundEnqueue {
    handle: OutboundQueueHandle,
    token: u64,
    granted: Option<oneshot::Receiver<AcquireResult>>,
    state: EnqueueState,
    token_state: Arc<AtomicU8>,
    /// Whether the enqueue command reached the bounded actor ingress.
    /// Rejected commands must not emit a later cancellation tombstone.
    sent: bool,
}

impl Future for OutboundEnqueue {
    type Output = Result<OutboundGrant, OutboundAcquireError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        // Take the state out so that the response channel can be polled
        // without holding a borrow across the state transition.
        let state = std::mem::replace(&mut this.state, EnqueueState::Done);
        match state {
            EnqueueState::Enqueuing(mut response) => match response.poll_unpin(cx) {
                Poll::Ready(Ok(Ok(_job_id))) => {
                    let granted = this
                        .granted
                        .take()
                        .expect("the grant receiver is present until acceptance");
                    Poll::Ready(Ok(OutboundGrant {
                        handle: this.handle.clone(),
                        token: this.token,
                        token_state: this.token_state.clone(),
                        granted,
                        resolved: false,
                    }))
                }
                Poll::Ready(Ok(Err(error))) => Poll::Ready(Err(error.into())),
                Poll::Ready(Err(_)) => {
                    // The actor died before answering.
                    Poll::Ready(Err(OutboundAcquireError::Closed))
                }
                Poll::Pending => {
                    this.state = EnqueueState::Enqueuing(response);
                    Poll::Pending
                }
            },
            EnqueueState::Done => panic!("polled an outbound enqueue after completion"),
        }
    }
}

impl Drop for OutboundEnqueue {
    fn drop(&mut self) {
        // The job id is unknown until the acceptance, so the cancel
        // references the CLIENT TOKEN: the actor applies it whether the
        // enqueue was already processed (`pending_tokens`) or not yet
        // A resolved future (`Done`) must not cancel
        // anything — its token was handed to the `OutboundGrant` or the
        // job never existed.
        if self.sent
            && matches!(self.state, EnqueueState::Enqueuing(_))
            && cancel_token(&self.token_state)
        {
            self.handle.cancel(self.token);
        }
    }
}

/// The SECOND phase of a two-phase acquire: the job is accepted and
/// pending; this future resolves with the permit once the scheduler grants
/// it, or with `Closed`/`Superseded`. Dropping it cancels the pending job.
pub(crate) struct OutboundGrant {
    handle: OutboundQueueHandle,
    token: u64,
    token_state: Arc<AtomicU8>,
    granted: oneshot::Receiver<AcquireResult>,
    resolved: bool,
}

impl Future for OutboundGrant {
    type Output = Result<OutboundPermit, OutboundAcquireError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if this.resolved {
            panic!("polled an outbound grant after completion");
        }
        match this.granted.poll_unpin(cx) {
            Poll::Ready(Ok(AcquireResult::Granted(permit))) => {
                this.resolved = true;
                Poll::Ready(Ok(permit))
            }
            Poll::Ready(Ok(AcquireResult::Superseded)) => {
                this.resolved = true;
                Poll::Ready(Err(OutboundAcquireError::Superseded))
            }
            Poll::Ready(Ok(AcquireResult::Closed)) | Poll::Ready(Err(_)) => {
                this.resolved = true;
                Poll::Ready(Err(OutboundAcquireError::Closed))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Drop for OutboundGrant {
    fn drop(&mut self) {
        // After a successful resolution the grant is marked resolved; while
        // it is pending the job can be cancelled through its client token
        // (the actor maps it to the `JobId`; a cancel that races the
        // acceptance is remembered and applied on enqueue).
        if !self.resolved && cancel_token(&self.token_state) {
            self.handle.cancel(self.token);
        }
    }
}

/// A future that resolves with a permit once the scheduler grants the job:
/// the combined single-future form of the internal enqueue and grant
/// phases.
///
/// The grant receiver is owned by the future from the moment of creation,
/// not nested inside the enqueue reply: dropping the future in ANY state
/// drops the receiver, so a grant delivered afterwards is detected by the
/// actor (its waiter send fails) and the job is completed as cancelled
/// instead of leaking an in-flight slot or a lane lock.
pub struct OutboundAcquire {
    inner: AcquireInner,
}

enum AcquireInner {
    Enqueuing(Box<OutboundEnqueue>),
    Waiting(Box<OutboundGrant>),
    Done,
}

impl Future for OutboundAcquire {
    type Output = Result<OutboundPermit, OutboundAcquireError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        // Take the state out so that the response channel can be polled
        // without holding a borrow across the state transition.
        let inner = std::mem::replace(&mut this.inner, AcquireInner::Done);
        match inner {
            AcquireInner::Enqueuing(mut enqueue) => match enqueue.poll_unpin(cx) {
                Poll::Ready(Ok(grant)) => poll_new_grant(cx, &mut this.inner, grant),
                Poll::Ready(Err(error)) => Poll::Ready(Err(error)),
                Poll::Pending => {
                    this.inner = AcquireInner::Enqueuing(enqueue);
                    Poll::Pending
                }
            },
            AcquireInner::Waiting(mut grant) => {
                let result = grant.poll_unpin(cx);
                if result.is_pending() {
                    this.inner = AcquireInner::Waiting(grant);
                }
                result
            }
            AcquireInner::Done => panic!("polled an outbound acquire after completion"),
        }
    }
}

/// Polls a grant that may have been delivered in the SAME poll as the
/// acceptance (the actor runs enqueue and admission in one loop
/// iteration): the combined acquire resolves without an extra caller
/// poll. Allocate a waiting box only if this first poll is pending;
/// later polls reuse that box.
fn poll_new_grant(
    cx: &mut Context<'_>,
    inner: &mut AcquireInner,
    mut grant: OutboundGrant,
) -> Poll<Result<OutboundPermit, OutboundAcquireError>> {
    match grant.poll_unpin(cx) {
        Poll::Ready(result) => Poll::Ready(result),
        Poll::Pending => {
            *inner = AcquireInner::Waiting(Box::new(grant));
            Poll::Pending
        }
    }
}

/// A granted outbound slot. The caller holds it while the request runs and
/// reports the outcome with [`OutboundPermit::complete`].
///
/// Dropping the permit without an explicit completion reports
/// [`OutboundCompletion::CancelledAfterGrant`] to the scheduler (best
/// effort): the rate budget is not refunded, but the ordering lane (if any)
/// is released. Callers that prove no request started may report
/// [`OutboundCompletion::NoRequest`] explicitly to refund the accounting
/// weight.
/// The permit owns a lifecycle sender (not the full handle): minting it
/// never keeps the bounded enqueue ingress alive, so the actor can exit
/// when every external handle is dropped even while permits are in flight.
pub struct OutboundPermit {
    job_id: JobId,
    lifecycle: mpsc::UnboundedSender<OutboundCommand>,
    token_state: Arc<AtomicU8>,
    correlation_id: Option<OutboundCorrelationId>,
    completed: bool,
    started: bool,
}

impl OutboundPermit {
    fn new(
        job_id: JobId,
        lifecycle: mpsc::UnboundedSender<OutboundCommand>,
        token_state: Arc<AtomicU8>,
        correlation_id: Option<OutboundCorrelationId>,
    ) -> Self {
        Self { job_id, lifecycle, token_state, correlation_id, completed: false, started: false }
    }

    /// Confirms that the actual outbound request is about to start.
    ///
    /// This is idempotent. It matters for [`OutboundLaneMode::OrderedStart`],
    /// where the confirmation releases the lane for the next request; for a
    /// serial lane it is harmless.
    pub fn start(&mut self) {
        if self.started || self.completed {
            return;
        }
        self.started = true;
        let _ = self.lifecycle.send(OutboundCommand::Start {
            job_id: self.job_id,
            correlation_id: self.correlation_id,
        });
    }

    /// Reports how the request ended and releases the permit.
    ///
    /// A `RetryAfter` completion penalizes the reported scope for the
    /// reported duration (a chat-scoped request may report a global flood
    /// penalty). The rate budget consumed by the grant is refunded only for
    /// an explicit `NoRequest` completion.
    pub fn complete(self, outcome: OutboundCompletion) {
        self.complete_observed_at(outcome, tokio::time::Instant::now());
    }

    /// Like [`OutboundPermit::complete`], but the caller pins the moment
    /// the outcome was OBSERVED: the scheduler anchors a `RetryAfter`
    /// penalty at `observed_at + duration`, so a completion delivered
    /// late (the actor was busy) cannot extend a freeze whose deadline
    /// already passed. Callers that keep their own copy of the observed
    /// timestamp (e.g. to sleep until the freeze ends) must use this
    /// variant so that the scheduler penalty, the local deadline and any
    /// compat-side state share ONE anchor.
    pub(crate) fn complete_observed_at(
        mut self,
        outcome: OutboundCompletion,
        observed_at: tokio::time::Instant,
    ) {
        self.completed = true;
        self.token_state.store(TOKEN_TERMINAL, Ordering::Release);
        let _ = self.lifecycle.send(OutboundCommand::Complete {
            job_id: self.job_id,
            correlation_id: self.correlation_id,
            token_state: self.token_state.clone(),
            outcome,
            observed_at,
            ack: None,
        });
    }

    /// Completes the permit and waits until the actor has applied the
    /// outcome. This is the per-request barrier of the adaptor: when this
    /// future resolves, a `RetryAfter` penalty is already registered, so a
    /// subsequent acquire from the same caller is guaranteed to observe it
    /// (no acquire can overtake the completion that precedes it).
    ///
    /// If the actor is gone the wait is skipped: there is nothing to apply
    /// the outcome to.
    pub async fn complete_and_await(mut self, outcome: OutboundCompletion) {
        let (ack_tx, ack_rx) = oneshot::channel();
        self.completed = true;
        let sent = self.lifecycle.send(OutboundCommand::Complete {
            job_id: self.job_id,
            correlation_id: self.correlation_id,
            token_state: self.token_state.clone(),
            outcome,
            observed_at: tokio::time::Instant::now(),
            ack: Some(ack_tx),
        });
        if sent.is_err() {
            // The actor (and its channel) is gone: the outcome cannot be
            // applied anywhere.
            return;
        }
        // The actor may die after receiving the command but before
        // resolving the ack: the receiver closes and the wait ends.
        let _ = ack_rx.await;
    }
}

impl Drop for OutboundPermit {
    fn drop(&mut self) {
        if !self.completed {
            let _ = self.lifecycle.send(OutboundCommand::Complete {
                job_id: self.job_id,
                correlation_id: self.correlation_id,
                token_state: self.token_state.clone(),
                outcome: OutboundCompletion::CancelledAfterGrant,
                observed_at: tokio::time::Instant::now(),
                ack: None,
            });
        }
    }
}

/// The actor: sole owner of the mutable scheduling state.
pub(crate) struct OutboundActor {
    scheduler: SchedulerState,
    /// Waiters of enqueued jobs: resolved on grant, supersede or shutdown.
    waiters: HashMap<JobId, oneshot::Sender<AcquireResult>>,
    /// Client token -> job id of every accepted, still-pending acquire.
    /// Lets a `Cancel { token }` find the job BEFORE the grant; the token
    /// is the cancellation identity known to the caller from the moment
    /// the enqueue was sent (see [`OutboundCommand::Enqueue`]).
    pending_tokens: HashMap<u64, JobId>,
    /// Reverse index used to remove token mappings in O(1) on completion.
    job_tokens: HashMap<JobId, u64>,
    /// Shared cancellation states of accepted jobs.
    token_states: HashMap<u64, Arc<AtomicU8>>,
    enqueue: mpsc::Receiver<OutboundCommand>,
    lifecycle: mpsc::UnboundedReceiver<OutboundCommand>,
    /// Used to mint permits at grant time; see
    /// [`OutboundActor::deliver_grants`]. Deliberately a lifecycle sender,
    /// never an enqueue sender: the actor must not keep the ingress open.
    lifecycle_tx: mpsc::UnboundedSender<OutboundCommand>,
    observer: Option<SyncSender<OutboundEvent>>,
    queue_capacity: usize,
    /// `std` clock anchor: the scheduler sees `base + tokio_elapsed`, so
    /// paused Tokio time drives the scheduler deterministically in tests.
    base: Instant,
    started_at: tokio::time::Instant,
}

/// Maximum number of lifecycle commands drained per actor loop iteration.
/// The drain gives already-arrived completions/cancellations priority over
/// new enqueues; the bound keeps a busy lifecycle producer from starving
/// the enqueue ingress.
const LIFECYCLE_DRAIN_BATCH: usize = 64;

impl OutboundActor {
    fn now(&self) -> Instant {
        self.base + (tokio::time::Instant::now() - self.started_at)
    }

    fn to_tokio(&self, at: Instant) -> tokio::time::Instant {
        super::scheduler::saturating_add(
            self.started_at,
            at.saturating_duration_since(self.base),
            |at, duration| at.checked_add(duration),
        )
    }

    /// Converts a caller-observed Tokio timestamp into the scheduler's
    /// `std` timeline (the inverse of [`Self::to_tokio`]).
    fn to_std(&self, at: tokio::time::Instant) -> Instant {
        super::scheduler::saturating_add_instant(
            self.base,
            at.saturating_duration_since(self.started_at),
        )
    }

    /// Drops the client-token mapping of a job that no longer exists
    /// (e.g. superseded by a latest-wins replacement): the acquire future
    /// of the superseded job resolved and will never send its `Cancel`.
    fn forget_job(&mut self, job_id: JobId) {
        let Some(token) = self.job_tokens.remove(&job_id) else { return };
        self.pending_tokens.remove(&token);
        if let Some(state) = self.token_states.remove(&token) {
            state.store(TOKEN_TERMINAL, Ordering::Release);
        }
    }

    fn observe(&self, kind: OutboundEventKind, correlation_id: Option<OutboundCorrelationId>) {
        let Some(observer) = &self.observer else { return };
        let event = OutboundEvent { kind, correlation_id, at: Instant::now() };
        let _ = observer.try_send(event);
    }

    fn handle_command(&mut self, command: OutboundCommand) {
        match command {
            OutboundCommand::Enqueue {
                metadata,
                lane,
                lane_mode,
                mode,
                correlation_id,
                token,
                token_state,
                response,
                granted,
            } => {
                if token_state
                    .compare_exchange(
                        TOKEN_PENDING,
                        TOKEN_ACCEPTED,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_err()
                {
                    token_state.store(TOKEN_TERMINAL, Ordering::Release);
                    let _ = response.send(Err(OutboundQueueError::Closed));
                    return;
                }
                let meta = OutboundMeta {
                    scope: metadata.scope,
                    lane,
                    class: metadata.class,
                    priority: metadata.priority,
                    weight: metadata.weight,
                };
                let enqueue = match lane_mode {
                    Some(lane_mode) => self.scheduler.enqueue_with_lane_mode_and_correlation(
                        meta,
                        EnqueueOptions {
                            lane_mode,
                            mode,
                            queue_capacity: self.queue_capacity,
                            not_before: None,
                            now: self.now(),
                            correlation_id,
                        },
                    ),
                    None => self.scheduler.enqueue_with_correlation(
                        meta,
                        mode,
                        self.queue_capacity,
                        None,
                        self.now(),
                        correlation_id,
                    ),
                };
                match enqueue {
                    Ok(outcome) => {
                        if let Some(superseded) = outcome.superseded {
                            if let Some(waiter) = self.waiters.remove(&superseded) {
                                let _ = waiter.send(AcquireResult::Superseded);
                            }
                            self.forget_job(superseded);
                        }
                        self.pending_tokens.insert(token, outcome.job);
                        self.job_tokens.insert(outcome.job, token);
                        self.token_states.insert(token, token_state);
                        self.observe(OutboundEventKind::Enqueued, correlation_id);
                        if response.send(Ok(outcome.job)).is_err() {
                            // The acquire future was dropped before the reply
                            // was delivered. The job is still pending here
                            // (enqueue and admission run sequentially in one
                            // loop iteration), so cancel it: nobody can ever
                            // own the permit, and leaving the job would leak
                            // an in-flight slot and a lane block.
                            self.scheduler.cancel(outcome.job, self.now());
                            self.forget_job(outcome.job);
                            return;
                        }
                        self.waiters.insert(outcome.job, granted);
                    }
                    Err(EnqueueError::QueueFull) => {
                        token_state.store(TOKEN_TERMINAL, Ordering::Release);
                        let _ = response.send(Err(OutboundQueueError::QueueFull));
                    }
                    Err(EnqueueError::IncompatibleCoalesceMetadata) => {
                        token_state.store(TOKEN_TERMINAL, Ordering::Release);
                        let _ =
                            response.send(Err(OutboundQueueError::IncompatibleCoalesceMetadata));
                    }
                    Err(EnqueueError::WeightExceedsWindow { scope, weight, capacity }) => {
                        token_state.store(TOKEN_TERMINAL, Ordering::Release);
                        let _ = response.send(Err(OutboundQueueError::WeightExceedsWindow {
                            scope,
                            weight,
                            capacity,
                        }));
                    }
                }
            }
            OutboundCommand::Cancel { token } => {
                if let Some(job_id) = self.pending_tokens.remove(&token) {
                    self.waiters.remove(&job_id);
                    self.scheduler.cancel(job_id, self.now());
                    self.forget_job(job_id);
                }
            }
            OutboundCommand::Start { job_id, correlation_id } => {
                self.scheduler.start(job_id, self.now());
                self.observe(OutboundEventKind::Started, correlation_id);
            }
            OutboundCommand::Complete {
                token_state,
                job_id,
                correlation_id,
                outcome,
                observed_at,
                ack,
            } => {
                self.scheduler.complete(
                    job_id,
                    outcome.clone(),
                    self.now(),
                    self.to_std(observed_at),
                );
                token_state.store(TOKEN_TERMINAL, Ordering::Release);
                // Keep the token mapping through grant delivery so a
                // buffered grant dropped before polling can still send its
                // cancellation without creating a permanent tombstone.
                // Completion is the terminal point for the token lifecycle.
                self.forget_job(job_id);
                self.observe(OutboundEventKind::Completed { outcome }, correlation_id);
                if let Some(ack) = ack {
                    let _ = ack.send(());
                }
            }
            OutboundCommand::Penalize { scope, duration } => {
                if !duration.is_zero() {
                    let until = super::scheduler::saturating_add_instant(self.now(), duration);
                    self.scheduler.penalize(scope, until);
                }
            }
            OutboundCommand::GetLimits { response } => {
                let limits = OutboundLimits {
                    global: self.scheduler.global_limits().to_vec(),
                    chat: self.scheduler.chat_limits().to_vec(),
                };
                let _ = response.send(limits);
            }
            OutboundCommand::SetLimits { limits, response } => {
                let _ = response.send(self.scheduler.set_limits(limits, self.now()));
            }
            OutboundCommand::GetClassLimits { response } => {
                let _ = response.send(self.scheduler.class_limits().clone());
            }
            OutboundCommand::SetClassLimits { limits, response } => {
                let _ = response.send(self.scheduler.set_class_limits(limits, self.now()));
            }
            OutboundCommand::SetObserver { observer } => {
                self.observer = observer.map(|observer| {
                    let (sender, receiver) =
                        std::sync::mpsc::sync_channel(OBSERVER_CHANNEL_CAPACITY);
                    let thread = std::thread::Builder::new()
                        .name("teloxide-outbound-observer".to_owned())
                        .spawn(move || {
                            while let Ok(event) = receiver.recv() {
                                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    observer.observe(event);
                                }))
                                .is_err()
                                {
                                    log::warn!("outbound observer panicked; event was dropped");
                                }
                            }
                        });
                    if thread.is_err() {
                        log::warn!("failed to start outbound observer consumer");
                    }
                    sender
                });
            }
            OutboundCommand::GetSnapshot { response } => {
                let _ = response.send(self.scheduler.snapshot());
            }
            OutboundCommand::Shutdown => {}
        }
    }

    /// Hands each grant to its waiter as a ready-made permit.
    ///
    /// The permit is the ownership token of the in-flight slot: if the
    /// waiter is gone (the acquire future was dropped in any state, whether
    /// the grant was already buffered in its channel or the waiter send
    /// fails here), the permit is dropped and its `Drop` reports
    /// `CancelledAfterGrant` — the lane is released and the rate budget
    /// stays consumed. A permit can therefore never be lost: it either
    /// reaches the caller or completes the job itself.
    fn deliver_grants(&mut self, grants: Vec<Grant>) {
        for grant in grants {
            // Keep the token mapping until completion: a buffered grant may
            // be dropped before polling and then emit a late cancellation.
            // Completion is the terminal point for the token lifecycle.
            let token = self.job_tokens.get(&grant.job).copied();
            let Some(token) = token else { continue };
            let Some(token_state) = self.token_states.get(&token).cloned() else { continue };
            let permit = OutboundPermit::new(
                grant.job,
                self.lifecycle_tx.clone(),
                token_state,
                grant.correlation_id,
            );
            self.observe(OutboundEventKind::Granted, grant.correlation_id);
            if let Some(waiter) = self.waiters.remove(&grant.job) {
                let _ = waiter.send(AcquireResult::Granted(permit));
            }
        }
    }

    fn shutdown_waiters(&mut self) {
        for waiter in self.waiters.drain() {
            let _ = waiter.1.send(AcquireResult::Closed);
        }
    }

    /// Runs one admission pass and returns the next scheduler deadline.
    fn run_admission(&mut self) -> SchedulerWakeup {
        let now = self.now();
        let grants = self.scheduler.grant_ready(now);
        self.deliver_grants(grants);
        self.scheduler.next_deadline(now)
    }

    fn timer_deadline(&self, wakeup: SchedulerWakeup) -> tokio::time::Instant {
        match wakeup {
            SchedulerWakeup::At(at) => {
                super::timer_recheck_at(tokio::time::Instant::now(), self.to_tokio(at))
            }
            // `Immediate` means "call `grant_ready` again right away".
            // It legitimately follows a grant pass when a reservation
            // rearmed for an already-fitting queued job expires at
            // `now` (audit B3-D01); each such tick strictly drains one
            // queued job, so this cannot spin.
            SchedulerWakeup::Immediate => tokio::time::Instant::now(),
            // Nothing time-based will change: park the timer far in the
            // future and rely on commands to wake the actor.
            SchedulerWakeup::ExternalEvent => {
                tokio::time::Instant::now() + Duration::from_secs(365 * 24 * 3600)
            }
        }
    }

    /// The actor loop: process commands, run admission, sleep until the
    /// next scheduler deadline. Panics inside the loop are contained so
    /// that the task ends cleanly and waiters resolve with `Closed` instead
    /// of hanging.
    async fn run(mut self) {
        let _ = AssertUnwindSafe(async {
            // `tokio::time::Sleep` is `!Unpin`, so it must be pinned in
            // place: `tokio::pin!` keeps the timer stable across the loop
            // iterations and lets `tokio::select!` poll it by reborrow.
            let timer = tokio::time::sleep(Duration::from_secs(0));
            tokio::pin!(timer);
            loop {
                // Bounded lifecycle drain. Lifecycle commands ride their
                // own unbounded channel so that completions, cancellations
                // and shutdown can never be blocked by a saturated enqueue
                // ingress. Draining the already-arrived lifecycle commands
                // BEFORE the `select!` below makes a completion (and its
                // RetryAfter penalty) that was sent before a subsequent
                // acquire from the same caller apply first: both sends are
                // synchronous, so by the time the caller yields both are in
                // their channels, and the drain sees the completion before
                // the acquire is even considered.
                //
                // The drain is BOUNDED: the `select!` below polls the
                // channels fairly, so a busy lifecycle producer (the public
                // handle exposes `penalize`/`snapshot`/`limits` with no
                // admission) can delay but never starve the enqueue
                // ingress.
                let mut drained = 0;
                while drained < LIFECYCLE_DRAIN_BATCH {
                    match self.lifecycle.try_recv() {
                        Ok(OutboundCommand::Shutdown) => {
                            self.shutdown_waiters();
                            return;
                        }
                        Ok(command) => {
                            self.handle_command(command);
                            drained += 1;
                        }
                        Err(_) => break,
                    }
                }

                // Admission AFTER the drain and BEFORE waiting for the
                // next event: drained commands change scheduler state
                // (a completion frees its lane, a cancel wakes the next
                // lane head or releases a reservation, `set_limits` can
                // make pending jobs admissible). Without this pass the
                // actor would go to sleep with ready candidates behind it:
                // e.g. two serial lanes with in-flight heads and pending
                // tails, both completions arriving in one batch — the
                // first is handled by the `select!`, the second by the
                // drain, and the second lane's tail would never be granted
                // until some unrelated event woke the actor.
                let wakeup = self.run_admission();
                timer.as_mut().reset(self.timer_deadline(wakeup));

                tokio::select! {
                    command = self.lifecycle.recv() => {
                        match command {
                            Some(OutboundCommand::Shutdown) => {
                                self.shutdown_waiters();
                                return;
                            }
                            Some(command) => self.handle_command(command),
                            None => {
                                // Defensive: the actor holds its own
                                // lifecycle sender, so every sender can
                                // never be gone.
                                self.shutdown_waiters();
                                return;
                            }
                        }
                    }
                    command = self.enqueue.recv() => {
                        match command {
                            Some(command) => self.handle_command(command),
                            None => {
                                // Every external enqueue sender is gone:
                                // the caller cannot submit new work any
                                // more. Drain the waiters and end the task
                                // (permits already granted stay valid; their
                                // completions are best-effort).
                                self.shutdown_waiters();
                                return;
                            }
                        }
                    }
                    _ = timer.as_mut() => {}
                }
            }
        })
        .catch_unwind()
        .await;
        // The actor ended (cleanly or via a contained panic): its state is
        // dropped, so the command channel closes and every pending waiter
        // resolves with `Closed` from the handle side.
    }
}

#[cfg(test)]
mod tests {
    use std::{
        num::{NonZeroU32, NonZeroUsize},
        sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc, Arc, Mutex,
        },
    };

    use super::*;
    use crate::outbound::types::{
        AgingPolicy, OutboundChatKey, OutboundClass, OutboundClassWindowLimit, OutboundPriority,
        WindowLimit,
    };

    fn settings() -> OutboundSettings {
        OutboundSettings {
            limits: OutboundLimits { global: Vec::new(), chat: Vec::new() },
            queue_capacity: 1024,
            aging: AgingPolicy { quantum: Duration::from_secs(1), max_boost: u8::MAX },
        }
    }

    fn settings_with(global: Vec<WindowLimit>, chat: Vec<WindowLimit>) -> OutboundSettings {
        let mut settings = settings();
        settings.limits = OutboundLimits { global, chat };
        settings
    }

    fn metadata(priority: OutboundPriority) -> OutboundMetadata {
        OutboundMetadata {
            scope: OutboundScope::Global,
            class: OutboundClass::new(0),
            priority,
            weight: NonZeroU32::new(1).unwrap(),
        }
    }

    fn chat_metadata(chat: i64, priority: OutboundPriority) -> OutboundMetadata {
        OutboundMetadata {
            scope: OutboundScope::Chat(OutboundChatKey::id(chat)),
            class: OutboundClass::new(0),
            priority,
            weight: NonZeroU32::new(1).unwrap(),
        }
    }

    fn global_metadata(priority: OutboundPriority, weight: u32) -> OutboundMetadata {
        OutboundMetadata {
            scope: OutboundScope::Global,
            class: OutboundClass::new(0),
            priority,
            weight: NonZeroU32::new(weight).unwrap(),
        }
    }

    /// One window of `capacity` units per `window` seconds.
    fn window(capacity: u32, window: Duration) -> WindowLimit {
        WindowLimit::new(capacity, window)
    }

    #[tokio::test(start_paused = true)]
    async fn higher_priority_is_granted_before_lower_priority() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();
        // Fill the window first so both acquires are pending when it frees:
        // only then does priority decide between them.
        let holder = handle.acquire(metadata(OutboundPriority::CRITICAL)).await.unwrap();
        let mut normal = handle.acquire(metadata(OutboundPriority::NORMAL));
        let mut critical = handle.acquire(metadata(OutboundPriority::CRITICAL));

        holder.complete(OutboundCompletion::Success);
        // Let the actor process the enqueues at t0: otherwise the batch is
        // handled only after the advance, with the window already expired.
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(61)).await;

        // Only one of the two can pass the window; the higher priority must
        // win despite being enqueued second.
        let (winner, permit) = tokio::select! {
            permit = &mut normal => ("normal", permit),
            permit = &mut critical => ("critical", permit),
        };
        assert_eq!(winner, "critical");
        permit.unwrap().complete(OutboundCompletion::Success);

        // The rolling window (capacity 1 / 60 s) frees only when time
        // passes; the blocked lower-priority job is then granted.
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), normal).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn same_priority_jobs_are_granted_in_fifo_order() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();
        let mut first = handle.acquire(metadata(OutboundPriority::NORMAL));
        let mut second = handle.acquire(metadata(OutboundPriority::NORMAL));

        let (winner, permit) = tokio::select! {
            permit = &mut first => ("first", permit),
            permit = &mut second => ("second", permit),
        };
        assert_eq!(winner, "first");
        permit.unwrap().complete(OutboundCompletion::Success);

        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), second).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_penalizes_only_the_reported_chat_scope() {
        let queue = OutboundQueue::new_spawn(settings_with(
            Vec::new(),
            vec![window(1, Duration::from_secs(60))],
        ))
        .unwrap();
        let handle = queue.handle();

        // Chat 1 consumes its window and then reports a chat-scoped penalty.
        let permit = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL)).await.unwrap();
        permit.complete(OutboundCompletion::RetryAfter {
            scope: OutboundScope::Chat(OutboundChatKey::id(1)),
            duration: Duration::from_secs(60),
        });

        // A new chat-1 acquire is blocked by the penalty, chat 2 is not.
        let blocked = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        let other = handle.acquire(chat_metadata(2, OutboundPriority::NORMAL));
        let permit_other =
            tokio::time::timeout(Duration::from_secs(1), other).await.unwrap().unwrap();
        permit_other.complete(OutboundCompletion::Success);

        // After the penalty expires the blocked chat-1 acquire proceeds.
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn overflowing_penalties_do_not_kill_the_actor_or_release_early() {
        for from_completion in [false, true] {
            let queue = OutboundQueue::new_spawn(settings_with(Vec::new(), Vec::new())).unwrap();
            let handle = queue.handle();
            let scope = OutboundScope::Chat(OutboundChatKey::id(1));
            if from_completion {
                let permit =
                    handle.acquire(chat_metadata(1, OutboundPriority::NORMAL)).await.unwrap();
                permit
                    .complete_and_await(OutboundCompletion::RetryAfter {
                        scope,
                        duration: Duration::MAX,
                    })
                    .await;
            } else {
                handle.penalize(scope, Duration::MAX);
            }

            let result = tokio::time::timeout(
                Duration::from_secs(60),
                handle.acquire(chat_metadata(1, OutboundPriority::NORMAL)),
            )
            .await;
            assert!(result.is_err(), "overflow must not resolve the blocked acquire");

            // The timeout drops the cancelled acquire. The actor must remain
            // responsive and another scope must still get its permit.
            let permit = tokio::time::timeout(
                Duration::from_secs(1),
                handle.acquire(chat_metadata(2, OutboundPriority::NORMAL)),
            )
            .await
            .expect("unrelated scope timed out")
            .expect("actor stopped");
            permit.complete(OutboundCompletion::Success);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_of_a_chat_request_can_penalize_the_global_scope() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        // A chat-scoped request reports a *global* flood penalty.
        let permit = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL)).await.unwrap();
        permit.complete(OutboundCompletion::RetryAfter {
            scope: OutboundScope::Global,
            duration: Duration::from_secs(60),
        });

        // Even a global-scope request is now blocked.
        let blocked = handle.acquire(metadata(OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn aging_grants_a_background_job_under_continuous_critical_load() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        // Keep the window occupied from the very start, so the background
        // job cannot be granted at once and has to age while criticals keep
        // arriving.
        let holder = handle.acquire(metadata(OutboundPriority::CRITICAL)).await.unwrap();

        let background = handle.acquire(metadata(OutboundPriority::BACKGROUND));
        tokio::pin!(background);

        // Feed a fresh critical request every simulated second. The
        // background job must still be granted within a bounded time.
        let mut grant = None;
        for _ in 0..300 {
            tokio::time::advance(Duration::from_secs(1)).await;
            if let Poll::Ready(output) = futures::poll!(background.as_mut()) {
                grant = Some(output);
                break;
            }
            let critical = handle.acquire(metadata(OutboundPriority::CRITICAL));
            tokio::pin!(critical);
            if let Poll::Ready(output) = futures::poll!(critical.as_mut()) {
                output.unwrap().complete(OutboundCompletion::Success);
            }
            // If the critical was parked (window reserved for the aged
            // background job), dropping it cancels it.
        }
        holder.complete(OutboundCompletion::Success);
        let grant = grant.expect("the background job starved under critical load");
        grant.unwrap().complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_an_acquire_before_grant_cancels_the_job_without_consuming_budget() {
        // A capacity-2 window: if the cancelled job leaked a consumption,
        // the window would stay full and the third acquire would block.
        let settings = settings_with(vec![window(2, Duration::from_secs(60))], Vec::new());
        let queue = OutboundQueue::new_spawn(settings).unwrap();
        let handle = queue.handle();

        let first = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        // The second acquire can only be pending; dropping it must cancel it.
        let second = handle.acquire(metadata(OutboundPriority::NORMAL));
        drop(second);
        tokio::task::yield_now().await;

        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.in_flight, 1);

        // The cancelled job must not have consumed budget: with only the
        // first permit in the window, the third acquire is granted at once.
        let third = handle.acquire(metadata(OutboundPriority::NORMAL));
        let permit = tokio::time::timeout(Duration::from_secs(1), third).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
        first.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_an_acquire_before_the_enqueue_is_processed_leaves_no_job_behind() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();

        // Fire-and-forget: the acquire is dropped while the enqueue command
        // is still in flight, possibly before the actor processed it.
        drop(handle.acquire(metadata(OutboundPriority::NORMAL)));
        tokio::task::yield_now().await;

        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.in_flight, 0);

        // The queue keeps working normally afterwards.
        let permit = handle.acquire(metadata(OutboundPriority::NORMAL));
        let permit = tokio::time::timeout(Duration::from_secs(1), permit).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[test]
    fn pending_acquire_reuses_its_grant_box_until_completion() {
        let (queue, _actor) = OutboundQueue::new(settings()).unwrap();
        let (result, granted) = oneshot::channel();
        let mut acquire = OutboundAcquire {
            inner: AcquireInner::Waiting(Box::new(OutboundGrant {
                handle: queue.into_handle(),
                token: 0,
                token_state: Arc::new(AtomicU8::new(TOKEN_ACCEPTED)),
                granted,
                resolved: false,
            })),
        };
        let address = match &acquire.inner {
            AcquireInner::Waiting(grant) => std::ptr::from_ref(&**grant),
            _ => unreachable!(),
        };
        let mut context = Context::from_waker(std::task::Waker::noop());
        for _ in 0..64 {
            assert!(Pin::new(&mut acquire).poll(&mut context).is_pending());
            let AcquireInner::Waiting(grant) = &acquire.inner else {
                panic!("pending acquire lost its waiting state");
            };
            assert_eq!(std::ptr::from_ref(&**grant), address);
        }

        assert!(result.send(AcquireResult::Closed).is_ok());
        assert!(matches!(
            Pin::new(&mut acquire).poll(&mut context),
            Poll::Ready(Err(OutboundAcquireError::Closed))
        ));
        assert!(matches!(acquire.inner, AcquireInner::Done));
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_an_acknowledged_acquire_before_polling_releases_the_job() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        // Occupy the window so the second acquire stays pending after its
        // enqueue is acknowledged.
        let holder = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        let mut acquire = handle.acquire(metadata(OutboundPriority::NORMAL));
        tokio::task::yield_now().await;
        // Poll until the enqueue is acknowledged and the future waits for
        // the grant (still pending: the window is full).
        assert!(futures::poll!(&mut acquire).is_pending());

        // Free the window: the actor grants the job and buffers the permit
        // in the acquire's channel. The snapshot proves the grant happened
        // (pending 0, in flight 1) before the acquire is dropped WITHOUT a
        // final poll — the buffered permit must report
        // `CancelledAfterGrant` on its own: no in-flight slot may leak.
        holder.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.in_flight, 1);
        drop(acquire);
        tokio::task::yield_now().await;

        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.in_flight, 0);

        // The window keeps working normally (the cancelled permit's budget
        // was consumed at grant and expires with time).
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = handle.acquire(metadata(OutboundPriority::NORMAL));
        let permit = tokio::time::timeout(Duration::from_secs(1), permit).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_a_permit_releases_the_lane_as_cancelled() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();
        let lane = handle.serial_lane();

        let first = lane.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        let second = lane.acquire(metadata(OutboundPriority::NORMAL));
        tokio::pin!(second);
        tokio::task::yield_now().await;
        assert!(futures::poll!(second.as_mut()).is_pending());

        // Dropping the permit reports `CancelledAfterGrant`: the lane is
        // released, so the second job of the lane proceeds.
        drop(first);
        let permit = tokio::time::timeout(Duration::from_secs(1), second).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn class_limits_are_applied_by_the_actor() {
        let class = OutboundClass::new(7);
        let queue = OutboundQueue::new_spawn_with_class_limits(
            settings(),
            OutboundClassLimits {
                global: vec![OutboundClassWindowLimit::new(class, 1, Duration::from_secs(60))],
                chat: Vec::new(),
            },
        )
        .unwrap();
        let handle = queue.handle();
        let first = handle.acquire(OutboundMetadata {
            scope: OutboundScope::Global,
            class,
            priority: OutboundPriority::NORMAL,
            weight: NonZeroU32::new(1).unwrap(),
        });
        let first = first.await.unwrap();
        let blocked = handle.acquire(OutboundMetadata {
            scope: OutboundScope::Global,
            class,
            priority: OutboundPriority::NORMAL,
            weight: NonZeroU32::new(1).unwrap(),
        });
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());
        assert_eq!(handle.class_limits().await.unwrap().global.len(), 1);
        first.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[derive(Default)]
    struct RecordingObserver {
        events: Mutex<Vec<OutboundEvent>>,
    }

    impl OutboundObserver for RecordingObserver {
        fn observe(&self, event: OutboundEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    async fn wait_for_events(observer: &RecordingObserver, count: usize) {
        let received = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if observer.events.lock().unwrap().len() >= count {
                    return;
                }
                // The observer runs on a separate OS thread. Yielding the
                // current-thread Tokio runtime alone can exhaust a fixed
                // number of polls before that thread is scheduled.
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await;
        assert!(received.is_ok(), "observer did not receive {count} events");
    }

    struct PanickingObserver {
        calls: Arc<AtomicUsize>,
        events: tokio::sync::mpsc::UnboundedSender<()>,
    }

    impl OutboundObserver for PanickingObserver {
        fn observe(&self, _event: OutboundEvent) {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let _ = self.events.send(());
            panic!("observer failure must stay inside the consumer thread");
        }
    }

    struct BlockingObserver {
        first: Mutex<Option<(tokio::sync::oneshot::Sender<()>, mpsc::Receiver<()>)>>,
    }

    impl OutboundObserver for BlockingObserver {
        fn observe(&self, _event: OutboundEvent) {
            let first = self.first.lock().unwrap().take();
            if let Some((entered, release)) = first {
                let _ = entered.send(());
                // Dropping the test's sender (even on panic) releases this callback.
                let _ = release.recv();
            }
        }
    }

    #[tokio::test]
    async fn observer_lifecycle_preserves_correlation_and_is_panic_isolated() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();
        let first = Arc::new(RecordingObserver::default());
        handle.set_observer(first.clone());
        assert!(handle.snapshot().await.is_some());

        let correlation_id = OutboundCorrelationId::new(42);
        let mut permit = handle
            .acquire_with_correlation(metadata(OutboundPriority::NORMAL), correlation_id)
            .await
            .unwrap();
        permit.start();
        permit.complete(OutboundCompletion::Success);
        assert!(handle.snapshot().await.is_some());
        wait_for_events(&first, 4).await;

        let events = first.events.lock().unwrap().clone();
        assert!(matches!(
            events.first().map(|event| &event.kind),
            Some(OutboundEventKind::Enqueued)
        ));
        assert!(matches!(events.get(1).map(|event| &event.kind), Some(OutboundEventKind::Granted)));
        assert!(matches!(events.get(2).map(|event| &event.kind), Some(OutboundEventKind::Started)));
        assert!(matches!(
            events.get(3).map(|event| &event.kind),
            Some(OutboundEventKind::Completed { outcome: OutboundCompletion::Success })
        ));
        assert!(events.iter().all(|event| event.correlation_id == Some(correlation_id)));

        let second = Arc::new(RecordingObserver::default());
        handle.set_observer(second.clone());
        assert!(handle.snapshot().await.is_some());
        handle.clear_observer();
        assert!(handle.snapshot().await.is_some());
        let panicking_calls = Arc::new(AtomicUsize::new(0));
        let (panic_events_tx, mut panic_events_rx) = tokio::sync::mpsc::unbounded_channel();
        handle.set_observer(Arc::new(PanickingObserver {
            calls: panicking_calls.clone(),
            events: panic_events_tx,
        }));
        assert!(handle.snapshot().await.is_some());
        let permit = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        permit.complete(OutboundCompletion::Success);
        assert!(handle.snapshot().await.is_some());
        let received = tokio::time::timeout(Duration::from_secs(1), async {
            panic_events_rx.recv().await.expect("first observer callback");
            panic_events_rx.recv().await.expect("second observer callback");
        })
        .await;
        assert!(received.is_ok());
        assert!(panicking_calls.load(Ordering::SeqCst) >= 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn slow_observer_does_not_block_actor_commands() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle().clone();
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = mpsc::channel();
        handle.set_observer(Arc::new(BlockingObserver {
            first: Mutex::new(Some((entered_tx, release_rx))),
        }));

        let result = tokio::time::timeout(Duration::from_secs(5), async {
            assert!(handle.snapshot().await.is_some());
            let permit = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
            entered_rx.await.expect("observer callback did not start");

            permit.complete(OutboundCompletion::Success);
            for _ in 0..(OBSERVER_CHANNEL_CAPACITY + 8) {
                let permit = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
                permit.complete(OutboundCompletion::Success);
            }
            assert_eq!(handle.snapshot().await.unwrap().pending, 0);
        })
        .await;
        drop(release_tx);
        result.expect("observer did not start or blocked actor commands");
    }

    #[tokio::test(start_paused = true)]
    async fn runtime_class_limits_reconfiguration_carries_history_and_pause() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();
        let class = OutboundClass::new(8);
        let limits = OutboundClassLimits {
            global: vec![OutboundClassWindowLimit::new(class, 1, Duration::from_secs(60))],
            chat: Vec::new(),
        };
        handle.set_class_limits(limits.clone()).await.unwrap();
        let first = handle
            .acquire(OutboundMetadata {
                scope: OutboundScope::Global,
                class,
                priority: OutboundPriority::NORMAL,
                weight: NonZeroU32::new(1).unwrap(),
            })
            .await
            .unwrap();
        let blocked = handle.acquire(OutboundMetadata {
            scope: OutboundScope::Global,
            class,
            priority: OutboundPriority::NORMAL,
            weight: NonZeroU32::new(1).unwrap(),
        });
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        handle.set_class_limits(limits.clone()).await.unwrap();
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());
        first.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(2)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);

        handle
            .set_class_limits(OutboundClassLimits {
                global: vec![OutboundClassWindowLimit::new(class, 0, Duration::from_secs(60))],
                chat: Vec::new(),
            })
            .await
            .unwrap();
        let paused = handle.acquire(OutboundMetadata {
            scope: OutboundScope::Global,
            class,
            priority: OutboundPriority::NORMAL,
            weight: NonZeroU32::new(1).unwrap(),
        });
        tokio::pin!(paused);
        tokio::task::yield_now().await;
        assert!(futures::poll!(paused.as_mut()).is_pending());
        handle.set_class_limits(OutboundClassLimits::default()).await.unwrap();
        let permit = tokio::time::timeout(Duration::from_secs(1), paused).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn ordered_start_lane_grants_next_before_first_completion() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();
        let lane = handle.ordered_start_lane();

        let mut first = lane.acquire(metadata(OutboundPriority::NORMAL));
        let second = lane.acquire(metadata(OutboundPriority::NORMAL));
        let mut first =
            tokio::time::timeout(Duration::from_secs(1), &mut first).await.unwrap().unwrap();
        let mut second = Box::pin(second);
        tokio::task::yield_now().await;
        assert!(futures::poll!(second.as_mut()).is_pending());

        first.start();
        let second = tokio::time::timeout(Duration::from_secs(1), second).await.unwrap().unwrap();
        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.in_flight, 2);

        first.complete(OutboundCompletion::Success);
        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.in_flight, 1);
        second.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn bounded_ordered_start_lane_grants_fifo_up_to_bound() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();
        let lane = handle.bounded_ordered_start_lane(NonZeroUsize::new(2).unwrap());

        let mut first = lane.acquire(metadata(OutboundPriority::NORMAL));
        let mut second = lane.acquire(metadata(OutboundPriority::NORMAL));
        let mut third = Box::pin(lane.acquire(metadata(OutboundPriority::NORMAL)));
        let first =
            tokio::time::timeout(Duration::from_secs(1), &mut first).await.unwrap().unwrap();
        let second =
            tokio::time::timeout(Duration::from_secs(1), &mut second).await.unwrap().unwrap();
        tokio::task::yield_now().await;
        assert!(futures::poll!(third.as_mut()).is_pending());
        assert_eq!(handle.snapshot().await.unwrap().in_flight, 2);

        // Completion order is independent of FIFO grant order: releasing the
        // second permit admits the third lane head without waiting for the
        // first request.
        second.complete(OutboundCompletion::Success);
        let third = tokio::time::timeout(Duration::from_secs(1), third).await.unwrap().unwrap();
        assert_eq!(handle.snapshot().await.unwrap().in_flight, 2);

        first.complete(OutboundCompletion::Success);
        third.complete(OutboundCompletion::Success);
        assert_eq!(handle.snapshot().await.unwrap().in_flight, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn drained_completions_wake_all_serial_lanes() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();
        let lane_a = handle.serial_lane();
        let lane_b = handle.serial_lane();

        // Каждая lane: in-flight head + pending tail.
        let a1 = lane_a.acquire(chat_metadata(1, OutboundPriority::NORMAL)).await.unwrap();
        let b1 = lane_b.acquire(chat_metadata(2, OutboundPriority::NORMAL)).await.unwrap();
        let a2 = lane_a.acquire(chat_metadata(1, OutboundPriority::NORMAL));
        let b2 = lane_b.acquire(chat_metadata(2, OutboundPriority::NORMAL));
        tokio::pin!(a2);
        tokio::pin!(b2);
        assert!(futures::poll!(a2.as_mut()).is_pending());
        assert!(futures::poll!(b2.as_mut()).is_pending());

        // Барьер: оба хвоста уже обработаны actor-ом и лежат в pending
        // (иначе complete'ы могли бы обработаться раньше enqueue, и тест
        // не детерминированно попадал бы в drained batch).
        for _ in 0..100 {
            tokio::task::yield_now().await;
            let snapshot = handle.snapshot().await.unwrap();
            if snapshot.pending == 2 {
                break;
            }
        }
        assert_eq!(handle.snapshot().await.unwrap().pending, 2);

        // Оба completion'а отправляются синхронно, до следующего yield:
        // один обрабатывается `select!`, второй — следующим lifecycle
        // drain. Admission после drain обязан выдать ОБА хвоста, иначе
        // вторая lane навсегда уснёт (регрессия: drained lifecycle batch
        // без сопровождающего admission pass).
        a1.complete(OutboundCompletion::Success);
        b1.complete(OutboundCompletion::Success);

        // Никаких команд между получениями хвостов: завершение первого
        // permit'а само бы разбудило actor и замаскировало регрессию
        // (admission после этого события выдал бы и второй хвост).
        let a2_permit = tokio::time::timeout(Duration::from_secs(1), a2).await.unwrap().unwrap();
        let wait_b2 = tokio::time::timeout(Duration::from_secs(1), b2);
        tokio::pin!(wait_b2);
        // Прокручиваем время после создания deadline, чтобы регрессия
        // упала на timeout, а не висела (paused clock не тикает сам).
        tokio::time::advance(Duration::from_secs(2)).await;
        let b2_permit = wait_b2.await.unwrap().unwrap();
        a2_permit.complete(OutboundCompletion::Success);
        b2_permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn drained_set_limits_wakes_newly_admissible_jobs() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(2, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        // used = 2 (два permit'а weight 1); pending weight 2 не влезает.
        let h1 = handle.acquire(global_metadata(OutboundPriority::NORMAL, 1)).await.unwrap();
        let h2 = handle.acquire(global_metadata(OutboundPriority::NORMAL, 1)).await.unwrap();
        let pending = handle.acquire(global_metadata(OutboundPriority::NORMAL, 2));
        tokio::pin!(pending);
        assert!(futures::poll!(pending.as_mut()).is_pending());
        for _ in 0..100 {
            tokio::task::yield_now().await;
            let snapshot = handle.snapshot().await.unwrap();
            if snapshot.pending == 1 {
                break;
            }
        }
        assert_eq!(handle.snapshot().await.unwrap().pending, 1);

        // Синхронная пара: complete уходит в `select!`, set_limits — в
        // следующий lifecycle drain. После h1.complete used=1, и даже
        // с ним pending (weight 2) не влезает в окно capacity 2; только
        // drained set_limits(capacity 4) делает job допустимым — admission
        // после drain обязан выдать его (регрессия: drained batch без
        // сопровождающего admission pass усыпила бы actor).
        h1.complete(OutboundCompletion::Success);
        let set = handle.set_limits(OutboundLimits {
            global: vec![window(4, Duration::from_secs(60))],
            chat: Vec::new(),
        });
        tokio::pin!(set);
        let _ = futures::poll!(set.as_mut()); // команда отправлена, ответ не получен

        let wait = tokio::time::timeout(Duration::from_secs(1), pending);
        tokio::pin!(wait);
        tokio::time::advance(Duration::from_secs(2)).await;
        let permit = wait.await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
        tokio::time::timeout(Duration::from_secs(1), set).await.unwrap().unwrap();
        h2.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn drained_cancellation_wakes_a_parked_reservation_job() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(10, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        // used = 9; heavy (weight 10) становится owner резервации окна,
        // light (weight 1) паркуется за ней.
        for _ in 0..9 {
            let permit =
                handle.acquire(global_metadata(OutboundPriority::NORMAL, 1)).await.unwrap();
            permit.complete(OutboundCompletion::Success);
        }
        // Барьер: все завершения обработаны (иначе heavy был бы выдан как
        // permit, а не стал бы блокированным owner резервации).
        for _ in 0..100 {
            tokio::task::yield_now().await;
            let snapshot = handle.snapshot().await.unwrap();
            if snapshot.in_flight == 0 {
                break;
            }
        }
        assert_eq!(handle.snapshot().await.unwrap().in_flight, 0);
        let mut heavy = Box::pin(handle.acquire(global_metadata(OutboundPriority::NORMAL, 10)));
        let light = handle.acquire(global_metadata(OutboundPriority::NORMAL, 1));
        tokio::pin!(light);
        tokio::task::yield_now().await;
        assert!(futures::poll!(heavy.as_mut()).is_pending());
        assert!(futures::poll!(light.as_mut()).is_pending());
        for _ in 0..100 {
            tokio::task::yield_now().await;
            let snapshot = handle.snapshot().await.unwrap();
            if snapshot.pending == 2 {
                break;
            }
        }
        assert_eq!(handle.snapshot().await.unwrap().pending, 2);

        // Синхронная пара: no-op penalize уходит в `select!`, cancel
        // владельца резервации (drop acquire-будущего) — в следующий
        // lifecycle drain. Admission после drain обязан немедленно выдать
        // parked light.
        handle.penalize(OutboundScope::Global, Duration::ZERO);
        drop(heavy);

        let wait = tokio::time::timeout(Duration::from_secs(1), light);
        tokio::pin!(wait);
        tokio::time::advance(Duration::from_secs(2)).await;
        let permit = wait.await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn public_actor_releases_rearmed_reservation_at_fresh_expiry_for_all_window_families() {
        let span = Duration::from_secs(5);
        let class = OutboundClass::new(7);
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));

        async fn until_pending(handle: &OutboundQueueHandle, expected: usize) {
            // Snapshot runs on the lifecycle channel, which can be serviced
            // ahead of acquire ingress. Poll only until the intended phase.
            for _ in 0..32 {
                if handle.snapshot().await.unwrap().pending == expected {
                    return;
                }
                tokio::task::yield_now().await;
            }
            panic!("actor did not reach {expected} pending requests");
        }

        for (name, scope, limits, class_limits) in [
            (
                "global",
                OutboundScope::Global,
                settings_with(vec![window(3, span)], Vec::new()),
                OutboundClassLimits::default(),
            ),
            (
                "class/global",
                OutboundScope::Global,
                settings(),
                OutboundClassLimits {
                    global: vec![OutboundClassWindowLimit::new(class, 3, span)],
                    chat: Vec::new(),
                },
            ),
            (
                "chat",
                chat.clone(),
                settings_with(Vec::new(), vec![window(3, span)]),
                OutboundClassLimits::default(),
            ),
            (
                "class/chat",
                chat.clone(),
                settings(),
                OutboundClassLimits {
                    global: Vec::new(),
                    chat: vec![OutboundClassWindowLimit::new(class, 3, span)],
                },
            ),
        ] {
            let queue = OutboundQueue::new_spawn_with_class_limits(limits, class_limits).unwrap();
            let handle = queue.handle();
            let request = |weight, priority| OutboundMetadata {
                scope: scope.clone(),
                class,
                priority,
                weight: NonZeroU32::new(weight).unwrap(),
            };
            let start = tokio::time::Instant::now();
            let holder = handle.acquire(request(1, OutboundPriority::NORMAL)).await.unwrap();
            assert!(start.elapsed() < Duration::from_secs(1), "{name}: holder did not start");
            let heavy = handle.acquire(request(3, OutboundPriority::NORMAL));
            tokio::pin!(heavy);
            assert!(futures::poll!(heavy.as_mut()).is_pending());
            until_pending(&handle, 1).await;

            let light = handle.acquire(request(1, OutboundPriority::HIGHEST));
            tokio::pin!(light);
            assert!(futures::poll!(light.as_mut()).is_pending());
            until_pending(&handle, 2).await;

            // The refund lets the heavy owner grant before the original expiry,
            // so its new debit must now delay the parked light request.
            tokio::time::advance(Duration::from_secs(4)).await;
            holder.complete_and_await(OutboundCompletion::NoRequest).await;
            let heavy_permit = tokio::time::timeout(Duration::from_millis(100), heavy)
                .await
                .expect("refund must release the heavy owner before the original expiry")
                .unwrap();
            heavy_permit.complete_and_await(OutboundCompletion::Success).await;

            tokio::time::advance(Duration::from_secs(2)).await;
            assert!(
                futures::poll!(light.as_mut()).is_pending(),
                "{name}: old expiry released light"
            );
            // Do not send any actor command now. Its own wake-up timer must
            // release the parked request when the new debit expires.
            let light_permit = tokio::time::timeout(Duration::from_secs(4), light)
                .await
                .expect("actor timer must release the parked request")
                .unwrap();
            assert!(
                (Duration::from_secs(9)..Duration::from_secs(10)).contains(&start.elapsed()),
                "{name}: light released at {:?}, expected the fresh debit's expiry",
                start.elapsed(),
            );
            light_permit.complete_and_await(OutboundCompletion::Success).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_a_permit_keeps_the_consumed_window_budget() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        // A granted permit consumes the window; dropping it without an
        // explicit completion must NOT refund the budget (spec: rate
        // reservation is never rolled back).
        let permit = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        drop(permit);
        tokio::task::yield_now().await;

        let blocked = handle.acquire(metadata(OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        // Only time frees the window.
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn lane_is_strictly_fifo_across_priorities() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();
        let lane = handle.serial_lane();

        // The lane must not reorder: the low-priority head is granted before
        // the high-priority tail.
        let mut first = lane.acquire(metadata(OutboundPriority::BACKGROUND));
        let mut second = lane.acquire(metadata(OutboundPriority::CRITICAL));

        let (winner, permit) = tokio::select! {
            permit = &mut first => ("first", permit),
            permit = &mut second => ("second", permit),
        };
        assert_eq!(winner, "first");
        permit.unwrap().complete(OutboundCompletion::Success);

        // Completion releases the lane, so the tail is granted next.
        let permit = tokio::time::timeout(Duration::from_secs(1), second).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn queue_capacity_backpressure_rejects_new_acquires() {
        let mut settings = settings_with(vec![window(1, Duration::from_secs(60))], Vec::new());
        settings.queue_capacity = 2;
        let queue = OutboundQueue::new_spawn(settings).unwrap();
        let handle = queue.handle();

        // One in flight, two pending: the backlog is at capacity.
        let first = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        let second = handle.acquire(metadata(OutboundPriority::NORMAL));
        let third = handle.acquire(metadata(OutboundPriority::NORMAL));

        let error = match handle.acquire(metadata(OutboundPriority::NORMAL)).await {
            Ok(_permit) => panic!("acquire unexpectedly succeeded beyond the queue capacity"),
            Err(error) => error,
        };
        assert_eq!(error, OutboundAcquireError::QueueFull);

        drop(second);
        drop(third);
        first.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_resolves_pending_acquires_with_closed() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        let first = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        let pending = handle.acquire(metadata(OutboundPriority::NORMAL));

        handle.shutdown();

        let error = match tokio::time::timeout(Duration::from_secs(5), pending).await {
            Ok(Ok(_permit)) => panic!("pending acquire resolved with a permit after shutdown"),
            Ok(Err(error)) => error,
            Err(_) => panic!("pending acquire hung after shutdown"),
        };
        assert_eq!(error, OutboundAcquireError::Closed);

        // Acquires after the shutdown fail fast with `Closed` as well.
        let error = match handle.acquire(metadata(OutboundPriority::NORMAL)).await {
            Ok(_permit) => panic!("acquire unexpectedly succeeded after shutdown"),
            Err(error) => error,
        };
        assert_eq!(error, OutboundAcquireError::Closed);

        // Completion of an already granted permit is best-effort.
        first.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn snapshot_reports_pending_and_in_flight_counts() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        let first = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        let second = handle.acquire(metadata(OutboundPriority::NORMAL));
        tokio::task::yield_now().await;

        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.pending, 1);
        assert_eq!(snapshot.in_flight, 1);

        first.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let second = tokio::time::timeout(Duration::from_secs(1), second).await.unwrap().unwrap();
        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.in_flight, 1);
        second.complete(OutboundCompletion::Success);

        let snapshot = handle.snapshot().await.unwrap();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.in_flight, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn latest_wins_supersedes_the_replaced_waiter_and_inherits_its_position() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        // Consume the window so the latest-wins jobs stay pending.
        let in_flight = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();

        let replaced = handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7);
        let replacement = handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7);
        let fifo = handle.acquire(metadata(OutboundPriority::NORMAL));

        // The replaced waiter resolves explicitly, not with a fake permit.
        let error = match tokio::time::timeout(Duration::from_secs(1), replaced).await {
            Ok(Ok(_permit)) => panic!("replaced acquire resolved with a permit"),
            Ok(Err(error)) => error,
            Err(_) => panic!("replaced acquire hung"),
        };
        assert_eq!(error, OutboundAcquireError::Superseded);

        // The replacement inherited the queue position of the superseded
        // job: when the window frees, it is granted before the later FIFO
        // job.
        in_flight.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let mut replacement = replacement;
        let mut fifo = fifo;
        let winner = tokio::select! {
            _ = &mut replacement => "replacement",
            _ = &mut fifo => "fifo",
        };
        assert_eq!(winner, "replacement");
    }

    #[tokio::test(start_paused = true)]
    async fn latest_wins_replacement_is_admitted_at_queue_capacity() {
        let mut settings = settings_with(vec![window(1, Duration::from_secs(60))], Vec::new());
        settings.queue_capacity = 1;
        let queue = OutboundQueue::new_spawn(settings).unwrap();
        let handle = queue.handle();

        // One in-flight permit, one pending latest-wins job: the backlog is
        // at capacity. A replacement of the pending job does not grow the
        // backlog and must be admitted, not rejected with `QueueFull`.
        let in_flight = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        let replaced = handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7);
        // The enqueue ingress has the capacity of one command: let the
        // actor dequeue `replaced` before the replacement is submitted.
        tokio::task::yield_now().await;
        let replacement = handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7);

        let error = match tokio::time::timeout(Duration::from_secs(1), replaced).await {
            Ok(Ok(_permit)) => panic!("replaced acquire resolved with a permit"),
            Ok(Err(error)) => error,
            Err(_) => panic!("replaced acquire hung"),
        };
        assert_eq!(error, OutboundAcquireError::Superseded);

        in_flight.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit =
            tokio::time::timeout(Duration::from_secs(1), replacement).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn fresh_latest_wins_key_at_queue_capacity_is_rejected() {
        let mut settings = settings_with(vec![window(1, Duration::from_secs(60))], Vec::new());
        settings.queue_capacity = 1;
        let queue = OutboundQueue::new_spawn(settings).unwrap();
        let handle = queue.handle();

        let in_flight = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        let pending = handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7);
        tokio::pin!(pending);
        tokio::task::yield_now().await;
        assert!(futures::poll!(pending.as_mut()).is_pending());

        // A *new* latest-wins key would grow the backlog at capacity.
        let error = match handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 8).await {
            Ok(_permit) => panic!("acquire unexpectedly succeeded beyond the queue capacity"),
            Err(error) => error,
        };
        assert_eq!(error, OutboundAcquireError::QueueFull);

        in_flight.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn latest_wins_never_touches_an_in_flight_job() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        let in_flight =
            handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7).await.unwrap();
        // Latest-wins acquires with the same user key while the first job
        // is in flight: the in-flight permit is never replaced, only the
        // pending job is.
        let superseded = handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7);
        let pending = handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7);
        let error = match tokio::time::timeout(Duration::from_secs(1), superseded).await {
            Ok(Ok(_permit)) => panic!("superseded acquire resolved with a permit"),
            Ok(Err(error)) => error,
            Err(_) => panic!("superseded acquire hung"),
        };
        assert_eq!(error, OutboundAcquireError::Superseded);
        tokio::pin!(pending);
        assert!(futures::poll!(pending.as_mut()).is_pending());

        // The in-flight permit still completes normally; once the window
        // frees, the latest pending job is granted.
        in_flight.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), pending).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn pre_cancelled_latest_wins_replacement_keeps_predecessor() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        // Keep the first request in flight and the predecessor pending
        // behind the exhausted window.
        let first =
            handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7).await.unwrap();
        let predecessor = handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7);
        tokio::pin!(predecessor);
        tokio::task::yield_now().await;
        assert!(futures::poll!(predecessor.as_mut()).is_pending());

        // Put the replacement into the ingress, then cancel it before the
        // actor accepts it. The predecessor must not be superseded.
        {
            let mut replacement =
                Box::pin(handle.acquire_latest_wins(metadata(OutboundPriority::NORMAL), 7));
            assert!(futures::poll!(replacement.as_mut()).is_pending());
        }
        tokio::task::yield_now().await;
        assert_eq!(handle.snapshot().await.unwrap().pending, 1);

        first.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit =
            tokio::time::timeout(Duration::from_secs(1), predecessor).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn independent_chats_do_not_block_each_other() {
        let queue = OutboundQueue::new_spawn(settings_with(
            Vec::new(),
            vec![window(1, Duration::from_secs(60))],
        ))
        .unwrap();
        let handle = queue.handle();

        let first_chat = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL)).await.unwrap();
        // Chat 2 is not blocked by chat 1's window.
        let second_chat = handle.acquire(chat_metadata(2, OutboundPriority::NORMAL)).await.unwrap();
        // A second chat-1 request is blocked by chat 1's window.
        let blocked = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        second_chat.complete(OutboundCompletion::Success);
        first_chat.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn enqueue_ingress_is_bounded_by_the_channel_capacity() {
        let mut settings = settings();
        settings.queue_capacity = 4;
        let queue = OutboundQueue::new_spawn(settings).unwrap();
        let handle = queue.handle();

        // Не yield-им: актор не обработает команды, пока тест крутится на
        // single-thread runtime. Канал ёмкости 4 принимает 4 команды,
        // пятая падает fast-fail с `QueueFull`.
        let acquires: Vec<OutboundAcquire> =
            (0..4).map(|_| handle.acquire(metadata(OutboundPriority::NORMAL))).collect();
        let overflow = handle.acquire(metadata(OutboundPriority::NORMAL));
        let error = match tokio::time::timeout(Duration::from_secs(1), overflow).await {
            Ok(Ok(_permit)) => panic!("acquire unexpectedly succeeded beyond the ingress capacity"),
            Ok(Err(error)) => error,
            Err(_) => panic!("overflow acquire hung"),
        };
        assert_eq!(error, OutboundAcquireError::QueueFull);
        drop(acquires);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_enqueue_before_observing_acceptance_cancels_the_job() {
        // The actor resolves the enqueue reply and keeps the job pending
        // even if the caller never polls the `OutboundEnqueue` again: a
        // `Drop` in that window must cancel the job through its CLIENT
        // TOKEN (the `JobId` is unknown to the caller until the
        // acceptance is observed). Without this the job would sit
        // ghost-pending until its own grant and block the backlog.
        let (queue, actor) =
            OutboundQueue::new(settings_with(Vec::new(), vec![window(1, Duration::from_secs(1))]))
                .unwrap();
        let handle = queue.handle();
        let mut actor = Box::pin(actor);

        // R0 consumes the per-chat window at t=0 and stays in flight.
        let r0 = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL));
        tokio::pin!(r0);
        let _ = futures::poll!(r0.as_mut());
        let _ = futures::poll!(actor.as_mut());
        match futures::poll!(r0.as_mut()) {
            Poll::Ready(Ok(_permit0)) => {}
            _other => panic!("R0 должен получить grant"),
        }

        // R1 is accepted but its grant is blocked by the window: the
        // enqueue future is polled ONCE and dropped WITHOUT observing the
        // acceptance reply. (`Box::pin`, not `tokio::pin!`: the drop must
        // reach the future itself, not just the pinning wrapper.)
        let mut enq = Box::pin(handle.enqueue(chat_metadata(1, OutboundPriority::NORMAL)));
        let _ = futures::poll!(enq.as_mut());
        let _ = futures::poll!(actor.as_mut()); // acceptance: reply sent, job pending
        drop(enq); // dropped after acceptance, before the reply is observed

        let snapshot = handle.snapshot();
        tokio::pin!(snapshot);
        // Drive the actor until the cancel and the snapshot reply are
        // processed (a bounded loop: each command is handled by one
        // poll).
        let mut snapshot_value = None;
        for _ in 0..8 {
            let _ = futures::poll!(actor.as_mut());
            if snapshot_value.is_none() {
                if let Poll::Ready(Some(value)) = futures::poll!(snapshot.as_mut()) {
                    snapshot_value = Some(value);
                }
            }
        }
        let snapshot = snapshot_value.expect("snapshot должен ответить");
        assert_eq!(snapshot.pending, 0, "ghost-job отменён через клиентский token: {snapshot:?}");
    }

    #[tokio::test]
    async fn dropping_the_last_external_handle_ends_the_actor_task() {
        // Реальное время: bounded timeout, а не paused clock.
        let (queue, actor) = OutboundQueue::new(settings()).unwrap();
        let acquire = queue.handle().acquire(metadata(OutboundPriority::NORMAL));
        drop(queue);
        drop(acquire);
        // Все внешние enqueue sender-ы упали: актор завершается сам.
        tokio::time::timeout(Duration::from_secs(5), actor)
            .await
            .expect("the actor task did not terminate after the last handle was dropped");
    }

    #[tokio::test(start_paused = true)]
    async fn set_limits_with_unchanged_values_keeps_the_consumed_budget() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        let permit = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        // Тот же набор лимитов: история должна сохраниться, burst невозможен.
        let limits = handle.limits().await.unwrap();
        handle.set_limits(limits).await.unwrap();

        let blocked = handle.acquire(metadata(OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        permit.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn set_limits_below_pending_weight_is_rejected() {
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(10, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        let heavy = OutboundMetadata {
            weight: NonZeroU32::new(10).unwrap(),
            ..metadata(OutboundPriority::NORMAL)
        };
        let holder = handle.acquire(heavy.clone()).await.unwrap();
        let pending = handle.acquire(heavy);
        tokio::task::yield_now().await;

        let error = handle
            .set_limits(OutboundLimits {
                global: vec![window(1, Duration::from_secs(60))],
                chat: Vec::new(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            OutboundSetLimitsError::Invalid(
                SchedulerConfigError::PendingWeightExceedsWindow { .. }
            )
        ));

        // Старые лимиты остаются в силе, очередь продолжает работать.
        let limits = handle.limits().await.unwrap();
        assert_eq!(limits.global, vec![window(10, Duration::from_secs(60))]);
        drop(pending);
        holder.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn set_limits_preserves_history_of_unequal_global_windows() {
        // Два окна разной длительности: короткое уже prune-нуло событие,
        // длинное — нет. Ledger обязан браться из самого длинного окна,
        // иначе тот же набор лимитов сбросит budget длинного окна.
        let queue = OutboundQueue::new_spawn(settings_with(
            vec![window(1, Duration::from_secs(1)), window(1, Duration::from_secs(60))],
            Vec::new(),
        ))
        .unwrap();
        let handle = queue.handle();

        let permit = handle.acquire(metadata(OutboundPriority::NORMAL)).await.unwrap();
        // Короткое окно (1s) истекло, длинное (60s) ещё держит событие.
        tokio::time::advance(Duration::from_secs(2)).await;
        let limits = handle.limits().await.unwrap();
        handle.set_limits(limits).await.unwrap();

        let blocked = handle.acquire(metadata(OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        permit.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn set_limits_preserves_history_of_unequal_chat_windows() {
        let queue = OutboundQueue::new_spawn(settings_with(
            Vec::new(),
            vec![window(1, Duration::from_secs(1)), window(1, Duration::from_secs(60))],
        ))
        .unwrap();
        let handle = queue.handle();

        let permit = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL)).await.unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        let limits = handle.limits().await.unwrap();
        handle.set_limits(limits).await.unwrap();

        let blocked = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        permit.complete(OutboundCompletion::Success);
        tokio::time::advance(Duration::from_secs(61)).await;
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test]
    async fn zero_queue_capacity_is_rejected() {
        let mut settings = settings();
        settings.queue_capacity = 0;
        let error = match OutboundQueue::new_spawn(settings) {
            Ok(_queue) => panic!("zero queue capacity unexpectedly accepted"),
            Err(error) => error,
        };
        assert_eq!(error, SchedulerConfigError::ZeroQueueCapacity);
    }

    #[tokio::test(start_paused = true)]
    async fn set_limits_accepts_zero_capacity_and_rearms_after_pause() {
        let queue = OutboundQueue::new_spawn(settings()).unwrap();
        let handle = queue.handle();

        handle
            .set_limits(OutboundLimits {
                global: vec![window(0, Duration::from_secs(60))],
                chat: Vec::new(),
            })
            .await
            .unwrap();

        let blocked = handle.acquire(metadata(OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        handle.set_limits(OutboundLimits { global: Vec::new(), chat: Vec::new() }).await.unwrap();
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
    }

    #[tokio::test(start_paused = true)]
    async fn set_limits_wakes_up_blocked_candidates() {
        let queue = OutboundQueue::new_spawn(settings_with(
            Vec::new(),
            vec![window(1, Duration::from_secs(60))],
        ))
        .unwrap();
        let handle = queue.handle();

        let first = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL)).await.unwrap();
        let blocked = handle.acquire(chat_metadata(1, OutboundPriority::NORMAL));
        tokio::pin!(blocked);
        tokio::task::yield_now().await;
        assert!(futures::poll!(blocked.as_mut()).is_pending());

        // Removing the windows must wake the actor and grant the blocked
        // candidate immediately (no waiting for the window to expire).
        handle.set_limits(OutboundLimits { global: Vec::new(), chat: Vec::new() }).await.unwrap();
        let permit = tokio::time::timeout(Duration::from_secs(1), blocked).await.unwrap().unwrap();
        permit.complete(OutboundCompletion::Success);
        first.complete(OutboundCompletion::Success);
    }
}
