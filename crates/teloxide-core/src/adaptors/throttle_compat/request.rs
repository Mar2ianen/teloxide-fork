use std::{
    future::{Future, IntoFuture},
    num::NonZeroU32,
    pin::Pin,
    sync::{atomic::Ordering, Arc},
};

use crate::{
    adaptors::throttle_compat::CompatState,
    errors::AsResponseParameters,
    outbound::{
        OutboundAcquireError, OutboundCompletion, OutboundMetadata, OutboundPayload,
        OutboundPermit, OutboundPriority, OutboundQueue, OutboundScope,
    },
    requests::{HasPayload, Output, Payload, Request},
};

/// Request returned by [`ThrottleCompat`](super::ThrottleCompat) methods.
///
/// Like the previous throttle request wrapper, the inner request is shared
/// through an `Arc`: an outer `send_ref()` (and a retried owned request)
/// re-sends the same payload without consuming it and without cloning the
/// inner request itself (an arbitrary `R::clone()` may carry side
/// effects, and the legacy layer never calls it).
#[must_use = "Requests are lazy and do nothing unless sent"]
#[derive(Clone)]
pub struct CompatRequest<R: HasPayload> {
    pub(super) request: Arc<R>,
    pub(super) queue: OutboundQueue,
    pub(super) state: Arc<CompatState>,
}

/// The boxed send future of [`CompatRequest`]. On wasm32 targets other
/// than Emscripten+workers the inner request future is `!Send` (host
/// Fetch), so the bound is dropped there.
#[cfg(not(all(target_arch = "wasm32", not(all(target_os = "emscripten", feature = "workers")))))]
type BoxedSend<R> = Pin<Box<dyn Future<Output = Result<Output<R>, <R as Request>::Err>> + Send>>;
#[cfg(all(target_arch = "wasm32", not(all(target_os = "emscripten", feature = "workers"))))]
type BoxedSend<R> = Pin<Box<dyn Future<Output = Result<Output<R>, <R as Request>::Err>> + 'static>>;

/// Future returned by [`CompatRequest`].
pub struct CompatSend<R: Request>(BoxedSend<R>);

/// How the inner request is shared between the wrapper and the send
/// future, mirroring the legacy `ShareableRequest` exactly: an owned
/// `send()` first tries to unwrap the `Arc` — if another wrapper clone
/// exists, the request is SHARED and even `retry = false` runs the inner
/// `send_ref()`; an outer `send_ref()` always shares the `Arc`.
enum ShareableRequest<R> {
    Shared(Arc<R>),
    Owned(R),
}

impl<R> ShareableRequest<R> {
    fn request(&self) -> &R {
        match self {
            Self::Shared(shared) => shared,
            Self::Owned(owned) => owned,
        }
    }
}

impl<R: Request> ShareableRequest<R> {
    async fn send_once(self) -> Result<Output<R>, R::Err> {
        match self {
            Self::Shared(shared) => shared.send_ref().await,
            // A custom requester can distinguish IntoFuture from Request::send.
            Self::Owned(owned) => owned.await,
        }
    }
}

impl<R: HasPayload + Clone> HasPayload for CompatRequest<R> {
    type Payload = R::Payload;

    fn payload_mut(&mut self) -> &mut Self::Payload {
        Arc::make_mut(&mut self.request).payload_mut()
    }

    fn payload_ref(&self) -> &Self::Payload {
        self.request.payload_ref()
    }
}

impl<R> Request for CompatRequest<R>
where
    R: Request + Clone + Send + Sync + 'static,
    R::Err: AsResponseParameters,
    R::Payload: Payload<Output: Send> + OutboundPayload,
{
    type Err = R::Err;
    type Send = CompatSend<R>;
    type SendRef = CompatSend<R>;

    fn send(self) -> Self::Send {
        // The legacy `Arc::try_unwrap`: an owned send only stays owned
        // when no wrapper clone shares the request.
        let request = match Arc::try_unwrap(self.request) {
            Ok(owned) => ShareableRequest::Owned(owned),
            Err(shared) => ShareableRequest::Shared(shared),
        };
        CompatSend(Box::pin(compat_send(request, self.queue, self.state)))
    }

    fn send_ref(&self) -> Self::SendRef {
        // Only the `Arc` is cloned — never the inner request itself.
        CompatSend(Box::pin(compat_send(
            ShareableRequest::Shared(Arc::clone(&self.request)),
            self.queue.clone(),
            self.state.clone(),
        )))
    }
}

impl<R> IntoFuture for CompatRequest<R>
where
    R: Request + Clone + Send + Sync + 'static,
    R::Err: AsResponseParameters,
    R::Payload: Payload<Output: Send> + OutboundPayload,
{
    type Output = Result<Output<Self>, <Self as Request>::Err>;
    type IntoFuture = <Self as Request>::Send;

    fn into_future(self) -> Self::IntoFuture {
        self.send()
    }
}

impl<R: Request> Future for CompatSend<R> {
    type Output = Result<Output<R>, R::Err>;

    fn poll(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        self.0.as_mut().poll(cx)
    }
}

/// The scheduler metadata of one throttled request: the payload's scope
/// and class, the legacy-compatible NORMAL priority and weight 1 (the
/// previous worker contract counts API calls, not messages).
fn compat_metadata<R>(request: &ShareableRequest<R>) -> OutboundMetadata
where
    R: Request,
    R::Payload: OutboundPayload,
{
    let hint = request.request().payload_ref().outbound_hint();
    OutboundMetadata {
        scope: hint.scope,
        class: hint.class,
        priority: OutboundPriority::NORMAL,
        weight: NonZeroU32::new(1).unwrap(),
    }
}

/// Executes one throttled request through the outbound queue.
///
/// The capacity semaphore plays the role of the legacy bounded channel: a
/// request that finds the backlog full parks on it (tokio's FIFO waitlist)
/// instead of erroring, and a slot freed by a grant, a cancellation or the
/// actor's death automatically wakes the next waiter — no lost wakeups, no
/// dead waiters blocking the queue. The permit is held while the job is
/// pending and released when the grant arrives, exactly like the legacy
/// worker popping a request from its queue before sending it. The outcome
/// is classified like the previous worker contract's request loop (see
/// [`finish_attempt`]).
async fn compat_send<R>(
    request: ShareableRequest<R>,
    queue: OutboundQueue,
    state: Arc<CompatState>,
) -> Result<Output<R>, R::Err>
where
    R: Request + Clone + Send + Sync + 'static,
    R::Err: AsResponseParameters,
    R::Payload: Payload<Output: Send> + OutboundPayload,
{
    let retry = state.retry;
    let metadata = compat_metadata(&request);
    loop {
        // FIFO admission: one permit per backlog slot. A SINGLE
        // `acquire_owned` future is used: registering in the semaphore's
        // FIFO waitlist is atomic, so a permit released between a failed
        // `try_acquire` and the waitlist registration can never be taken
        // by a newer request.
        let slot = state
            .pending_slots
            .clone()
            .acquire_owned()
            .await
            .expect("the pending-slots semaphore is never closed");
        // The previous worker contract fires the callback when its queue REACHES the
        // capacity (the N-th pending request), NOT when the N-th request
        // is granted: the check runs before the rate limits are applied.
        // The compatibility layer therefore fires it on the ENQUEUE
        // ACCEPTANCE — the moment the actor put the job into the backlog —
        // and not on the grant: a last pending request that is cancelled
        // before its grant must not erase the full-backlog event that
        // already happened, and a request granted at t=0 must report the
        // full backlog of t=0, not of its own grant instant.
        let was_last_slot = state.pending_slots.available_permits() == 0;
        // Phase 1: enqueue acceptance. The job enters the scheduler
        // backlog; `QueueFull` can only follow a cancel the actor has not
        // processed yet (the semaphore permits == the queue's own backlog
        // bound, held while the jobs are pending): the slot stays with
        // THIS request, so keep it and retry until the actor drains the
        // cancel — dropping the slot would hand it to the next waiter and
        // invert the FIFO order.
        let grant = loop {
            match queue.handle().enqueue(metadata.clone()).await {
                Ok(grant) => break grant,
                Err(OutboundAcquireError::QueueFull) => {
                    tokio::task::yield_now().await;
                }
                Err(_) => {
                    // The actor is shut down (or an impossible
                    // configuration slipped through): send directly, like
                    // the previous worker contract dying before draining its queue.
                    // The slot is released BEFORE the direct send, so the
                    // other parked requests are woken immediately — a
                    // slow or hanging direct send must not hold them.
                    log::error!("ThrottleCompat: outbound queue unavailable, sending directly");
                    drop(slot);
                    return request.send_once().await;
                }
            }
        };
        if was_last_slot {
            // The backlog is full NOW (before any grant): fire the
            // callback at the legacy timing. The previous worker contract does not
            // run its checks while frozen, so the callback stays silent
            // during a freeze — but the messages are already in its
            // bounded channel, and it WILL report the full backlog after
            // the thaw even if every pending request was cancelled before
            // it. The event is therefore deferred and emitted exactly
            // once at the thaw boundary; the monitor is still started and
            // sleeps until the freeze ends.
            if !super::freeze_active(&state) {
                super::notify_queue_full(&state);
            } else {
                state.deferred_full.store(true, Ordering::SeqCst);
            }
            super::ensure_saturation_monitor(&state);
        }
        // Phase 2: the grant. The slot is held while the job is pending
        // and handed to the next waiter on the grant, exactly like the
        // previous worker contract popping a request from its queue before sending
        // it.
        let permit = match grant.await {
            Ok(permit) => permit,
            Err(_) => {
                // The actor died between the acceptance and the
                // grant: send directly (see above). A full-backlog event
                // deferred during a freeze is cleared: the previous worker contract
                // is dead and would never run the callback again.
                state.deferred_full.store(false, Ordering::SeqCst);
                log::error!("ThrottleCompat: outbound queue unavailable, sending directly");
                drop(slot);
                return request.send_once().await;
            }
        };
        drop(slot);

        // With retries off the request is terminal and can be consumed.
        // On the retry path it stays intact across every new admission.
        if !retry {
            // Keep a shared request alive until finish_attempt has called the
            // error's response-parameter hook. send_once would drop it early.
            let outcome = match request {
                ShareableRequest::Shared(ref shared) => shared.send_ref().await,
                ShareableRequest::Owned(owned) => owned.await,
            };
            return finish_attempt(permit, outcome, &state).0;
        }

        let outcome = request.request().send_ref().await;
        let (outcome, retry_until) = finish_attempt(permit, outcome, &state);
        match retry_until {
            // Sleep outside the queue so new arrivals keep their place ahead
            // of any retry, which holds no pending slot while it sleeps.
            Some(until) => tokio::time::sleep_until(until).await,
            None => return outcome,
        }
    }
}

/// Finishes one attempt without awaiting an actor round-trip. The actor
/// drains the lifecycle command before considering a later enqueue.
fn finish_attempt<T, E: AsResponseParameters>(
    permit: OutboundPermit,
    outcome: Result<T, E>,
    state: &CompatState,
) -> (Result<T, E>, Option<tokio::time::Instant>) {
    // The classification may be stateful. Freeze, scheduler completion and
    // retry therefore share one RetryAfter observation and timestamp.
    let retry_after = outcome.as_ref().err().and_then(AsResponseParameters::retry_after);
    let observed_at = tokio::time::Instant::now();
    let (completion, retry_until) = match retry_after {
        Some(seconds) => {
            let duration = seconds.duration();
            super::record_freeze_at(state, observed_at, duration);
            (
                OutboundCompletion::RetryAfter { scope: OutboundScope::Global, duration },
                Some(observed_at + duration),
            )
        }
        None if outcome.is_ok() => (OutboundCompletion::Success, None),
        None => (OutboundCompletion::Failed, None),
    };
    permit.complete_observed_at(completion, observed_at);
    (outcome, retry_until)
}
