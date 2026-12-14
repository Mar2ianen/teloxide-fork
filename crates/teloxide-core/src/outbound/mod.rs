//! Deterministic outbound scheduling and durable outbox runtime.
//!
//! The scheduler owns only the shared admission/rate/order layer:
//! priorities with aging, per-chat ordering lanes, rolling windows,
//! `RetryAfter` penalties and latest-wins replacement of pending jobs. It
//! never executes requests itself and never retries them (retry remains the
//! policy of the calling layer).

mod actor;
mod adaptor;
pub(crate) mod classify;
mod observability;
mod outbox;
mod scheduler;

#[cfg(feature = "throttle")]
pub(crate) use scheduler::saturating_add;

/// Wake periodically for very distant deadlines without shortening the
/// actual scheduler/monitor deadline. Tokio rounds timer deadlines up
/// internally; passing the greatest representable Instant can panic.
pub(crate) fn timer_recheck_at(
    now: tokio::time::Instant,
    deadline: tokio::time::Instant,
) -> tokio::time::Instant {
    let recheck = now.checked_add(std::time::Duration::from_secs(24 * 60 * 60));
    recheck.map_or(deadline, |recheck| deadline.min(recheck))
}

mod types;

pub use actor::{
    OutboundAcquire, OutboundLane, OutboundOrderedStartLane, OutboundPermit, OutboundQueue,
    OutboundQueueHandle,
};
pub use adaptor::{class, Outbound, OutboundRequestError, ScheduledRequest};
pub use observability::{NoopOutboundObserver, OutboundEvent, OutboundEventKind, OutboundObserver};
pub use outbox::{
    ClaimedOutboxRequest, InMemoryOutboxError, InMemoryOutboxStore, NewOutboxRequest,
    OutboundOutbox, OutboxAttemptStart, OutboxEnqueueResult, OutboxExecutionError, OutboxExecutor,
    OutboxFailure, OutboxFailureKind, OutboxId, OutboxLease, OutboxRetry, OutboxSnapshot,
    OutboxStatus, OutboxStore, OutboxWorkerError, OutboxWorkerId, OutboxWorkerSettings,
};
pub use types::{
    AgingPolicy, OutboundAcquireError, OutboundChatKey, OutboundClass, OutboundClassLimits,
    OutboundClassWindowLimit, OutboundCompletion, OutboundCorrelationId, OutboundHint,
    OutboundLaneMode, OutboundLimits, OutboundMetadata, OutboundOverrides, OutboundPayload,
    OutboundPriority, OutboundQueueError, OutboundResourceKey, OutboundScope,
    OutboundSetLimitsError, OutboundSettings, OutboundSnapshot, SchedulerConfigError,
    WidgetDataEditPayload, WindowChatKind, WindowLimit,
};
