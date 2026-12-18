use super::limiter::DrafterAcquireError;

use std::{fmt, time::Duration};

/// A monotonically increasing source revision.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct DraftRevision(pub u64);

impl DraftRevision {
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Error returned synchronously by a producer after its lifecycle has closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DraftPushError {
    Closed,
    ClosedForTransition,
}

impl fmt::Display for DraftPushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("drafter lifecycle is closed"),
            Self::ClosedForTransition => f.write_str("drafter is transitioning between segments"),
        }
    }
}

impl std::error::Error for DraftPushError {}

/// Errors found before a worker is spawned.
///
/// Exhaustive matches must handle an active timer horizon that the clock cannot
/// represent, without treating it as a zero duration or a protocol TTL limit.
///
/// ```compile_fail,E0004
/// use telorite::drafter::DraftConfigError;
/// fn field(error: DraftConfigError) -> Option<&'static str> {
///     match error {
///         DraftConfigError::ZeroDuration(field) => Some(field),
///         DraftConfigError::RetryRange | DraftConfigError::RequestTimeoutNotBelowRefresh
///         | DraftConfigError::RefreshIntervalTooLong => None,
///     }
/// }
/// ```
///
/// ```
/// use telorite::drafter::DraftConfigError;
/// fn field(error: DraftConfigError) -> Option<&'static str> {
///     match error {
///         DraftConfigError::ZeroDuration(field)
///         | DraftConfigError::UnrepresentableDeadline(field) => Some(field),
///         DraftConfigError::RetryRange
///         | DraftConfigError::RequestTimeoutNotBelowRefresh
///         | DraftConfigError::RefreshIntervalTooLong => None,
///     }
/// }
/// assert_eq!(
///     field(DraftConfigError::UnrepresentableDeadline("request_timeout")),
///     Some("request_timeout")
/// );
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DraftConfigError {
    ZeroDuration(&'static str),
    /// An active timer deadline cannot be represented on this clock.
    UnrepresentableDeadline(&'static str),
    RetryRange,
    RequestTimeoutNotBelowRefresh,
    RefreshIntervalTooLong,
}

impl fmt::Display for DraftConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroDuration(name) => write!(f, "{name} must be greater than zero"),
            Self::UnrepresentableDeadline(name) => {
                write!(f, "{name} cannot be represented as a timer deadline")
            }
            Self::RetryRange => f.write_str("retry_initial must not exceed retry_max"),
            Self::RequestTimeoutNotBelowRefresh => {
                f.write_str("request_timeout must be below refresh_interval for expiring backends")
            }
            Self::RefreshIntervalTooLong => {
                f.write_str("refresh_interval must be below Telegram's 30 second draft TTL")
            }
        }
    }
}

impl std::error::Error for DraftConfigError {}

/// Operations that a backend can classify for the scheduler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrafterOperation {
    Preview,
    PreviewFirstSend,
    PreviewEdit,
    Refresh,
    SegmentCommit,
    Final,
    Cleanup,
}

/// A backend's classification of a failed operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrafterErrorClass {
    RetryAfter {
        delay: Duration,
        scope: super::DrafterRateLimitScope,
    },
    Transient {
        retry_safe: bool,
    },
    /// The payload was rejected before it could have an external side effect.
    /// Segment commits keep the worker alive so the caller can submit a
    /// corrected payload.
    InvalidPayload,
    Permanent,
    Ambiguous,
}

/// Certainty about whether an external side effect was applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryCertainty {
    /// The request was rejected locally and never reached the external API.
    NotAttempted,
    /// The remote API explicitly rejected the request.
    Rejected,
    /// The request may have been applied, but confirmation was lost.
    Unknown,
}

/// Retry classification together with the delivery certainty of the failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DrafterErrorDisposition {
    pub class: DrafterErrorClass,
    pub delivery: DeliveryCertainty,
}

/// Error returned by `flush` when the worker cannot deliver the target.
#[derive(Debug)]
#[non_exhaustive]
pub enum DraftFlushError {
    /// The preview send was acknowledged without an addressable message.
    AcceptedWithoutId {
        accepted_revision: DraftRevision,
    },
    WorkerStopped,
    PreviewDisabled,
    RateLimiter(DrafterAcquireError),
}

impl fmt::Display for DraftFlushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AcceptedWithoutId { accepted_revision } => write!(
                f,
                "preview revision {} was accepted without a message identifier",
                accepted_revision.get()
            ),
            Self::WorkerStopped => f.write_str("drafter worker stopped"),
            Self::PreviewDisabled => f.write_str("preview delivery is disabled"),
            Self::RateLimiter(error) => write!(f, "drafter rate limiter failed: {error}"),
        }
    }
}

impl std::error::Error for DraftFlushError {}

/// Error returned by `commit_segment`.
#[derive(Debug)]
#[non_exhaustive]
pub enum DraftCommitError<E> {
    /// No terminal request was sent after a preview was accepted without an ID.
    AcceptedWithoutId,
    WorkerStoppedBeforeCommand,
    RateLimiter(DrafterAcquireError),
    WorkerStoppedAfterCommand {
        delivery: DeliveryCertainty,
    },
    RequestTimeout {
        delivery: DeliveryCertainty,
    },
    DeadlineExceeded {
        delivery: DeliveryCertainty,
    },
    Backend {
        source: E,
        class: DrafterErrorClass,
        delivery: DeliveryCertainty,
    },
}

impl<E: fmt::Display> fmt::Display for DraftCommitError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AcceptedWithoutId => f.write_str(
                "segment not sent: an earlier preview was accepted without a message identifier",
            ),
            Self::WorkerStoppedBeforeCommand => {
                f.write_str("drafter worker stopped before segment commit command")
            }
            Self::RateLimiter(error) => write!(f, "segment commit rate limiter failed: {error}"),
            Self::WorkerStoppedAfterCommand { delivery } => {
                write!(f, "drafter worker stopped after segment commit command ({delivery:?})")
            }
            Self::RequestTimeout { delivery } => {
                write!(f, "segment commit request timed out ({delivery:?})")
            }
            Self::DeadlineExceeded { delivery } => {
                write!(f, "segment commit deadline exceeded ({delivery:?})")
            }
            Self::Backend { source, class, delivery } => {
                write!(f, "segment commit failed ({class:?}, {delivery:?}): {source}")
            }
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for DraftCommitError<E> {}

/// Error returned by `finish`.
#[derive(Debug)]
#[non_exhaustive]
pub enum DraftFinishError<E> {
    /// No terminal request was sent after a preview was accepted without an ID.
    AcceptedWithoutId,
    WorkerStoppedBeforeCommand,
    RateLimiter(DrafterAcquireError),
    WorkerStoppedAfterCommand {
        delivery: DeliveryCertainty,
    },
    RequestTimeout {
        delivery: DeliveryCertainty,
    },
    DeadlineExceeded {
        delivery: DeliveryCertainty,
    },
    Backend {
        source: E,
        class: DrafterErrorClass,
        delivery: DeliveryCertainty,
    },
}

impl<E: fmt::Display> fmt::Display for DraftFinishError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AcceptedWithoutId => f.write_str(
                "final payload not sent: an earlier preview was accepted without a message \
                 identifier",
            ),
            Self::WorkerStoppedBeforeCommand => {
                f.write_str("drafter worker stopped before final command")
            }
            Self::RateLimiter(error) => write!(f, "final delivery rate limiter failed: {error}"),
            Self::WorkerStoppedAfterCommand { delivery } => {
                write!(f, "drafter worker stopped after final command ({delivery:?})")
            }
            Self::RequestTimeout { delivery } => {
                write!(f, "final delivery request timed out ({delivery:?})")
            }
            Self::DeadlineExceeded { delivery } => {
                write!(f, "final delivery deadline exceeded ({delivery:?})")
            }
            Self::Backend { source, class, delivery } => {
                write!(f, "final delivery failed ({class:?}, {delivery:?}): {source}")
            }
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for DraftFinishError<E> {}

/// Error returned by `abort`.
#[derive(Debug)]
pub enum DraftAbortError<E> {
    WorkerStopped,
    RequestTimeout,
    RateLimiter(DrafterAcquireError),
    Backend(E),
}

impl<E: fmt::Display> fmt::Display for DraftAbortError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WorkerStopped => f.write_str("drafter worker stopped"),
            Self::RequestTimeout => f.write_str("abort cleanup request timed out"),
            Self::RateLimiter(error) => write!(f, "abort cleanup rate limiter failed: {error}"),
            Self::Backend(error) => write!(f, "abort cleanup failed: {error}"),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for DraftAbortError<E> {}

/// Error returned if a backend is incompatible with the configured schedule.
#[derive(Debug)]
pub enum DraftStartError {
    InvalidConfig(DraftConfigError),
    UnsupportedTarget(&'static str),
}

impl fmt::Display for DraftStartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(error) => write!(f, "invalid drafter config: {error}"),
            Self::UnsupportedTarget(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for DraftStartError {}
