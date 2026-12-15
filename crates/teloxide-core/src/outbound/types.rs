//! Public types of the deterministic outbound scheduling model.

use std::{
    num::{NonZeroU32, NonZeroUsize},
    sync::Arc,
    time::{Duration, Instant},
};

/// Numeric base priority of an outbound request; a higher value means a
/// higher priority. The named levels are just constants: callers may use
/// any value in the full `u8` range.
///
/// Selection is strictly priority-ordered; [`AgingPolicy`] raises the
/// effective priority of long-waiting jobs so that no job can starve
/// indefinitely (the guarantee requires `max_boost` to span the whole
/// range, see [`AgingPolicy`]). Priority orders the heads of different
/// ordering lanes but never reorders a single lane.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct OutboundPriority(u8);

impl OutboundPriority {
    pub const LOWEST: Self = Self(0);
    pub const BACKGROUND: Self = Self(32);
    pub const NORMAL: Self = Self(128);
    pub const INTERACTIVE: Self = Self(192);
    pub const CRITICAL: Self = Self(224);
    pub const HIGHEST: Self = Self(u8::MAX);

    pub const fn new(value: u8) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Where a request applies and which rate limits it consumes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OutboundScope {
    Global,
    Chat(OutboundChatKey),
    /// An independently limited widget or widget message.
    Resource(OutboundResourceKey),
    /// Widget resource with an additional chat rate-limit dimension.
    ///
    /// A resource RetryAfter penalizes only that resource, but this request
    /// also consumes per-chat windows and observes chat penalties.
    ResourceInChat {
        resource: OutboundResourceKey,
        chat: OutboundChatKey,
    },
}

impl OutboundScope {
    /// Parent chat participating in admission, if this target has one.
    pub(crate) fn chat_key(&self) -> Option<&OutboundChatKey> {
        match self {
            Self::Chat(chat) | Self::ResourceInChat { chat, .. } => Some(chat),
            Self::Global | Self::Resource(_) => None,
        }
    }
}

/// Opaque widget resource identity. IDs are preserved exactly, including case.
/// Shared IDs and message addresses occupy separate namespaces.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OutboundResourceKey(WidgetResource);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum WidgetResource {
    Shared(Arc<str>),
    Message { chat: OutboundChatKey, message_id: i32 },
    Inline(Arc<str>),
}

impl OutboundResourceKey {
    /// One shared widget, across all messages and bot instances sharing a
    /// queue.
    #[must_use]
    pub fn shared_widget(id: impl AsRef<str>) -> Self {
        Self(WidgetResource::Shared(Arc::from(id.as_ref())))
    }

    /// A widget message whose shared identity is not known to the caller.
    #[must_use]
    pub fn widget_message(chat: OutboundChatKey, message_id: i32) -> Self {
        Self(WidgetResource::Message { chat, message_id })
    }

    /// A widget in an inline message whose shared identity is unknown.
    #[must_use]
    pub fn inline_widget_message(id: impl AsRef<str>) -> Self {
        Self(WidgetResource::Inline(Arc::from(id.as_ref())))
    }
}

/// Payloads of the two message-addressed widget data edit methods.
/// This sealed marker permits supplying their otherwise unavailable shared ID
/// to the scheduling adaptor without adding a field to the Telegram request.
pub trait WidgetDataEditPayload: OutboundPayload + widget_edit_sealed::Sealed {}
mod widget_edit_sealed {
    pub trait Sealed {}
    impl Sealed for crate::payloads::EditMessageWidgetData {}
    impl Sealed for crate::payloads::EditMessageWidgetDataInline {}
}
impl WidgetDataEditPayload for crate::payloads::EditMessageWidgetData {}
impl WidgetDataEditPayload for crate::payloads::EditMessageWidgetDataInline {}

/// Chat identity used for per-chat windows and penalties.
///
/// Numeric chats keep their raw signed `ChatId`; channel usernames are
/// stored **as text** (canonical lower-case form without the leading `@`),
/// never as a hash: two different usernames can never collide into one
/// scheduling identity, and the key stays readable in diagnostics.
///
/// A username and the numeric id of the same chat are intentionally
/// separate identities and are accounted independently (spec §11.2).
///
/// The representation is closed: identity is only created through
/// [`OutboundChatKey::id`], [`OutboundChatKey::user`], and
/// [`OutboundChatKey::username`]. The
/// username constructor canonicalizes, so `@Foo`, `foo` and `@FOO` always
/// produce the same key — the invariant cannot be bypassed through a
/// public API.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OutboundChatKey(OutboundChatKeyInner);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum OutboundChatKeyInner {
    /// A numeric chat identifier (the original signed `ChatId`).
    Id(i64),
    /// An unsigned user identifier outside the signed chat domain.
    WideUser(u64),
    /// A channel username addressed by `Recipient::ChannelUsername`,
    /// canonicalized to lower case without the leading `@`.
    Username(Arc<str>),
}

impl OutboundChatKey {
    /// A numeric chat identity (the original signed `ChatId`).
    pub const fn id(chat_id: i64) -> Self {
        Self(OutboundChatKeyInner::Id(chat_id))
    }

    /// A user identity. Representable users share the same scope as their
    /// numeric chat ID; other user IDs keep a separate, exact identity.
    pub fn user(user: crate::types::UserId) -> Self {
        match crate::types::ChatId::try_from(user) {
            Ok(chat) => Self::id(chat.0),
            Err(_) => Self(OutboundChatKeyInner::WideUser(user.0)),
        }
    }

    /// A channel-username identity. The username is canonicalized (single
    /// optional leading `@` stripped, ASCII lower-cased), so every
    /// spelling of the same Telegram channel maps to the same key.
    pub fn username(username: impl AsRef<str>) -> Self {
        Self(OutboundChatKeyInner::Username(Arc::from(
            crate::outbound::classify::canonical_username(username.as_ref()),
        )))
    }

    /// The Telegram chat kind of this identity: channel usernames are
    /// always channels, numeric ids follow
    /// [`ChatId::is_channel_or_supergroup`].
    pub(crate) fn window_chat_kind(&self) -> WindowChatKind {
        match &self.0 {
            OutboundChatKeyInner::Id(id)
                if crate::types::ChatId(*id).is_channel_or_supergroup() =>
            {
                WindowChatKind::ChannelOrSupergroup
            }
            OutboundChatKeyInner::Id(_) | OutboundChatKeyInner::WideUser(_) => {
                WindowChatKind::NonChannel
            }
            OutboundChatKeyInner::Username(_) => WindowChatKind::ChannelOrSupergroup,
        }
    }
}

/// Opaque ordering-lane identifier. Every lane is served strictly in enqueue
/// order; its mode controls how many granted requests may remain active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct OutboundLaneKey(pub(crate) u64);

/// Controls when a request releases its ordering lane.
///
/// [`OutboundLaneMode::Serial`] keeps the lane occupied until the request
/// completes. [`OutboundLaneMode::OrderedStart`] releases the lane when the
/// caller explicitly confirms that the request has started, allowing later
/// requests to start in enqueue order while earlier requests are still
/// running. [`OutboundLaneMode::BoundedOrderedStart`] grants in the same FIFO
/// order, but keeps a bounded number of permits active until completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutboundLaneMode {
    Serial,
    OrderedStart,
    BoundedOrderedStart(NonZeroUsize),
}

impl OutboundLaneMode {
    pub(crate) fn has_capacity(self, in_flight: usize) -> bool {
        match self {
            Self::Serial | Self::OrderedStart => in_flight == 0,
            Self::BoundedOrderedStart(max_in_flight) => in_flight < max_in_flight.get(),
        }
    }
}

/// Request class (message send, preview, chat action, ...). Part of
/// the request metadata so that latest-wins slots can never be spoofed with
/// different semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutboundClass(u64);

impl OutboundClass {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Opaque identity of a job inside the scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct JobId(pub(crate) u64);

/// Full request metadata known at enqueue time, including the ordering
/// lane. Built by the actor from the caller's [`OutboundMetadata`] and the
/// lane (if any) the acquire was issued through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutboundMeta {
    pub(crate) scope: OutboundScope,
    pub(crate) lane: Option<OutboundLaneKey>,
    pub(crate) class: OutboundClass,
    pub(crate) priority: OutboundPriority,
    pub(crate) weight: NonZeroU32,
}

/// Classification of a payload for outbound scheduling.
///
/// Implemented for every Bot API payload (generated from the schema). The
/// adaptor computes the hint from the FINAL payload at send time, so
/// setter calls and payload mutations are always reflected in admission,
/// ordering lanes and `RetryAfter` penalties.
pub trait OutboundPayload {
    /// Classifies the payload as it is about to be sent.
    fn outbound_hint(&self) -> OutboundHint;
}

/// What a payload says about itself to the scheduler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboundHint {
    /// The chat, user, or widget resource the request applies to.
    pub scope: OutboundScope,
    /// Request class (message send, mutation, chat action, ...).
    pub class: OutboundClass,
    /// Base priority; callers may override it per request.
    pub priority: OutboundPriority,
    /// Accounting weight in window capacity units.
    pub weight: NonZeroU32,
}

/// Caller-provided metadata of an acquire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboundMetadata {
    pub scope: OutboundScope,
    pub class: OutboundClass,
    pub priority: OutboundPriority,
    /// Accounting weight: the number of window capacity units the request
    /// consumes when granted. It must fit every positive-capacity window that
    /// applies to the scope, otherwise the acquire fails with
    /// [`OutboundQueueError::WeightExceedsWindow`]. A zero-capacity window is
    /// an explicit pause: matching acquires remain pending until `set_limits`
    /// reconfigures it.
    pub weight: NonZeroU32,
}

/// Per-request scheduling overrides applied on top of the payload
/// classification.
///
/// [`OutboundPayload::outbound_hint`] decides the base classification of a
/// payload; a caller that needs different scheduling for the same payload
/// (a Drafter preview vs a final commit, an interactive retry, ...)
/// overrides priority/weight/class here. Arbitrary scope overrides are not
/// supported. Message-addressed widget edits can supply a shared identity
/// through [`super::ScheduledRequest::shared_widget`]; it must describe the
/// actual payload target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutboundOverrides {
    /// Overrides [`OutboundHint::priority`].
    pub priority: Option<OutboundPriority>,
    /// Overrides [`OutboundHint::weight`].
    pub weight: Option<NonZeroU32>,
    /// Overrides [`OutboundHint::class`].
    pub class: Option<OutboundClass>,
}

/// Stable user-provided correlation id carried by an acquire.
///
/// Stable caller-provided identity carried through scheduler lifecycle events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutboundCorrelationId(u64);

impl OutboundCorrelationId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// How a new job relates to already pending jobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutboundEnqueueMode {
    /// Plain FIFO queueing.
    Fifo,
    /// Replace the pending job of the latest-wins slot identified by
    /// `user_key`. The slot itself is derived by the scheduler from the
    /// request metadata (scope, lane, class), so a replacement can never
    /// silently change what the inherited position and budget accounting
    /// mean. Only a job that has not been granted yet is replaced; in-flight
    /// requests are never cancelled by the scheduler. The replacement
    /// inherits the queue position and the scheduling age of the superseded
    /// job.
    ReplacePending { user_key: u64 },
}

/// The outcome of an enqueue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EnqueueOutcome {
    /// The newly created job.
    pub(crate) job: JobId,
    /// The pending job replaced by this enqueue, if any. The actor must
    /// complete its waiter with `Superseded`: it must neither silently
    /// disappear nor receive a fake permit.
    pub(crate) superseded: Option<JobId>,
}

/// Why an enqueue was rejected. The scheduler state is left unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EnqueueError {
    /// The pending backlog is at capacity and this enqueue would grow it
    /// (a latest-wins replacement does not grow the backlog and is admitted
    /// even at capacity).
    QueueFull,
    /// The latest-wins slot exists with a different accounting weight.
    /// Changing the weight of one semantic slot is almost always a
    /// classification error, so it is rejected instead of being silently
    /// turned into a second pending job.
    IncompatibleCoalesceMetadata,
    /// The request weight exceeds a positive-capacity window that applies
    /// to its scope. Such a job could never be granted, so it is rejected at
    /// enqueue time instead of waiting forever. A zero-capacity window is an
    /// explicit pause and does not produce this error.
    WeightExceedsWindow { scope: OutboundScope, weight: NonZeroU32, capacity: u32 },
}

/// Why a queue could not be constructed, or why a settings update was
/// rejected. The settings are invalid.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SchedulerConfigError {
    /// Reserved for strict validation callers; the scheduler itself treats
    /// zero capacity as a valid pause until the next settings update.
    ZeroWindowCapacity,
    /// A window with zero duration never expires its history.
    ZeroWindowDuration,
    /// A window duration whose deadline cannot be represented from the current
    /// instant.
    UnrepresentableWindowDuration,
    /// An aging quantum of zero would divide by zero.
    ZeroAgingQuantum,
    /// `max_boost` cannot lift a [`OutboundPriority::LOWEST`] job to
    /// [`OutboundPriority::HIGHEST`], so the anti-starvation guarantee
    /// cannot hold.
    AgingCannotReachHighest { max_boost: u8 },
    /// A zero queue capacity cannot bound an ingress channel (tokio's
    /// bounded channels require a positive buffer).
    ZeroQueueCapacity,
    /// A pending job would not fit any new window: lowering the limits
    /// below the weight of a pending job would make it ungrantable. The
    /// update is rejected as a whole and the previous limits stay in
    /// effect.
    PendingWeightExceedsWindow { scope: OutboundScope, weight: u32, capacity: u32 },
    /// A global window with a chat-kind filter would be silently skipped
    /// for one kind of chats; global windows must apply to every chat.
    KindSpecificGlobalWindow,
}

impl std::fmt::Display for SchedulerConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ZeroWindowCapacity => {
                f.write_str("zero-capacity windows are reserved for runtime pauses")
            }
            Self::ZeroWindowDuration => {
                f.write_str("outbound windows must have a positive duration")
            }
            Self::UnrepresentableWindowDuration => f.write_str(
                "outbound window duration is not representable from the current instant",
            ),
            Self::ZeroAgingQuantum => f.write_str("outbound aging quantum must be positive"),
            Self::AgingCannotReachHighest { max_boost } => {
                write!(f, "outbound aging max_boost {max_boost} cannot reach the highest priority")
            }
            Self::ZeroQueueCapacity => f.write_str("outbound queue capacity must be positive"),
            Self::PendingWeightExceedsWindow { scope, weight, capacity } => write!(
                f,
                "pending outbound weight {weight} for {scope:?} exceeds window capacity {capacity}"
            ),
            Self::KindSpecificGlobalWindow => {
                f.write_str("global outbound windows cannot filter by chat kind")
            }
        }
    }
}

impl std::error::Error for SchedulerConfigError {}

/// One granted job handed to the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grant {
    pub(crate) job: JobId,
    pub(crate) correlation_id: Option<OutboundCorrelationId>,
}

/// How a granted request ended.
///
/// This is the public completion contract of an
/// [`crate::outbound::OutboundPermit`]; the actor converts the `RetryAfter`
/// duration into an absolute penalty deadline.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutboundCompletion {
    Success,
    /// The request hit a `RetryAfter` limit. The penalty scope is explicit:
    /// a chat-scoped request can report a global flood penalty. The
    /// scheduler penalizes the reported scope for `duration` and never
    /// retries on its own.
    RetryAfter {
        scope: OutboundScope,
        duration: Duration,
    },
    Failed,
    /// The granted permit was dropped without an explicit completion.
    ///
    /// The request may already have started, so the rate budget is not
    /// refunded. The ordering lane is still released.
    CancelledAfterGrant,
    /// No outbound request was started after this permit was granted.
    ///
    /// This is an explicit opt-in completion for local no-op paths; unlike
    /// [`Self::CancelledAfterGrant`], the scheduler may refund its accounting
    /// weight.
    NoRequest,
}

/// Fairness configuration for priority aging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgingPolicy {
    /// One full quantum of waiting raises the effective priority by one
    /// level.
    ///
    /// Aging arithmetic is checked (`u128` nanoseconds); a promotion
    /// wake-up whose instant is not representable (centuries-scale
    /// quanta) is simply not scheduled, instead of wrapping to a
    /// premature promotion.
    pub quantum: Duration,
    /// Maximum number of levels the effective priority can be raised.
    ///
    /// The anti-starvation guarantee holds only when aging can lift a
    /// [`OutboundPriority::LOWEST`] job all the way to
    /// [`OutboundPriority::HIGHEST`]; construction enforces
    /// `max_boost >= HIGHEST - LOWEST`. With the guarantee in place a job
    /// is granted within `max_boost * quantum` plus the drain of the
    /// higher-priority backlog that arrived before its boost matured.
    pub max_boost: u8,
}

/// Which chat identities a [`WindowLimit`] applies to.
///
/// The legacy `Throttle` distinguishes channels/supergroups from other
/// chats (`messages_per_min_channel_or_supergroup` vs
/// `messages_per_min_chat`); a window with a specific kind is only
/// enforced for chats of that kind, while [`WindowChatKind::Any`] applies
/// everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowChatKind {
    /// Every chat identity (the default).
    Any,
    /// Only channels and supergroups: numeric `-100…` ids and channel
    /// usernames.
    ChannelOrSupergroup,
    /// Only non-channel chats: users, basic groups and private chats.
    NonChannel,
}

/// Sliding-window rate limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowLimit {
    pub capacity: u32,
    pub window: Duration,
    /// Which chats this window applies to.
    pub kind: WindowChatKind,
}

impl WindowLimit {
    /// A window applying to every chat.
    pub const fn new(capacity: u32, window: Duration) -> Self {
        Self { capacity, window, kind: WindowChatKind::Any }
    }

    /// A window applying only to chats of `kind`.
    pub const fn for_chat_kind(capacity: u32, window: Duration, kind: WindowChatKind) -> Self {
        Self { capacity, window, kind }
    }
}

/// Global and per-chat window limits. Each entry is one window of a
/// window set: a request must pass every window of the set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboundLimits {
    pub global: Vec<WindowLimit>,
    pub chat: Vec<WindowLimit>,
}

/// A rate window applying only to one outbound request class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutboundClassWindowLimit {
    pub class: OutboundClass,
    pub capacity: u32,
    pub window: Duration,
}

impl OutboundClassWindowLimit {
    pub const fn new(class: OutboundClass, capacity: u32, window: Duration) -> Self {
        Self { class, capacity, window }
    }
}

/// Optional class-specific windows layered on top of the ordinary global and
/// per-chat windows. An empty set preserves the legacy behavior.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutboundClassLimits {
    pub global: Vec<OutboundClassWindowLimit>,
    pub chat: Vec<OutboundClassWindowLimit>,
}

/// Construction settings of an outbound queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboundSettings {
    /// Rate windows.
    pub limits: OutboundLimits,
    /// Maximum number of pending (not yet granted) jobs. Enqueues beyond
    /// the capacity fail fast with [`OutboundQueueError::QueueFull`] and
    /// do not grow the backlog.
    pub queue_capacity: usize,
    /// Priority aging policy. `max_boost` must span the whole priority
    /// range, otherwise construction fails.
    pub aging: AgingPolicy,
}

impl Default for OutboundSettings {
    /// Default settings: no rate windows, a 1024-job backlog and the
    /// minimum aging configuration required by the anti-starvation
    /// guarantee. Suitable for an immediately usable queue.
    fn default() -> Self {
        Self {
            limits: OutboundLimits { global: Vec::new(), chat: Vec::new() },
            queue_capacity: 1024,
            aging: AgingPolicy { quantum: Duration::from_secs(1), max_boost: u8::MAX },
        }
    }
}

/// Actor-level errors.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutboundQueueError {
    /// The queue actor is shut down or dead; the operation was not
    /// performed.
    Closed,
    /// The backlog is at capacity; the acquire was rejected without
    /// growing the queue.
    QueueFull,
    /// The acquire weight exceeds a positive-capacity applicable window.
    WeightExceedsWindow { scope: OutboundScope, weight: NonZeroU32, capacity: u32 },
    /// A latest-wins acquire changed the accounting weight of an existing
    /// slot; the slot was left untouched.
    IncompatibleCoalesceMetadata,
}

/// Errors of an acquire future.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutboundAcquireError {
    /// The queue actor is shut down or dead.
    Closed,
    /// The backlog was at capacity when the acquire was enqueued.
    QueueFull,
    /// The acquire weight exceeds a positive-capacity applicable window.
    WeightExceedsWindow { scope: OutboundScope, weight: NonZeroU32, capacity: u32 },
    /// A latest-wins acquire changed the accounting weight of an existing
    /// slot; the slot was left untouched.
    IncompatibleCoalesceMetadata,
    /// The pending job was replaced by a latest-wins acquire of the same
    /// slot; it is neither granted nor silently dropped.
    Superseded,
}

/// Errors of [`crate::outbound::OutboundQueueHandle::set_limits`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutboundSetLimitsError {
    /// The queue actor is shut down or dead; the update was not performed.
    Closed,
    /// The limits are invalid; the previous limits stay in effect.
    Invalid(SchedulerConfigError),
}

impl std::fmt::Display for OutboundSetLimitsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => f.write_str("the outbound queue is shut down or dead"),
            Self::Invalid(error) => write!(f, "invalid outbound queue limits: {error}"),
        }
    }
}

impl std::error::Error for OutboundSetLimitsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Closed => None,
            Self::Invalid(error) => Some(error),
        }
    }
}

impl std::fmt::Display for OutboundAcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => write!(f, "the outbound queue is shut down or dead"),
            Self::QueueFull => write!(f, "the outbound queue backlog is at capacity"),
            Self::WeightExceedsWindow { scope, weight, capacity } => write!(
                f,
                "request weight {weight} exceeds the capacity {capacity} of a window that applies \
                 to {scope:?}"
            ),
            Self::IncompatibleCoalesceMetadata => write!(
                f,
                "a latest-wins acquire changed the accounting metadata of an existing slot"
            ),
            Self::Superseded => write!(f, "the pending job was replaced by a latest-wins acquire"),
        }
    }
}

impl std::error::Error for OutboundAcquireError {}

impl From<OutboundQueueError> for OutboundAcquireError {
    fn from(error: OutboundQueueError) -> Self {
        match error {
            OutboundQueueError::Closed => Self::Closed,
            OutboundQueueError::QueueFull => Self::QueueFull,
            OutboundQueueError::WeightExceedsWindow { scope, weight, capacity } => {
                Self::WeightExceedsWindow { scope, weight, capacity }
            }
            OutboundQueueError::IncompatibleCoalesceMetadata => Self::IncompatibleCoalesceMetadata,
        }
    }
}

/// A point-in-time view of the queue state, for diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutboundSnapshot {
    /// Pending jobs (enqueued, not yet granted).
    pub pending: usize,
    /// Granted jobs whose permits are still in flight.
    pub in_flight: usize,
    /// Candidates that failed admission and are waiting for a deadline.
    pub blocked: usize,
    /// Jobs waiting for their `not_before` moment.
    pub delayed: usize,
    /// Candidate-heap entries (may include lazy stale entries).
    pub candidates: usize,
    /// Windows held back for blocked top-aged candidates.
    pub reservations: usize,
}

/// What the actor should do after a failed `grant_ready`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SchedulerWakeup {
    /// `grant_ready` should be called again right away. This occurs
    /// when a grant pass rearms a reservation for an already-fitting
    /// queued job (`until <= now`): the next promotion tick is due
    /// immediately, so the wakeup is `Immediate` rather than a future
    /// deadline (audit B3-D01).
    Immediate,
    /// The earliest moment at which something may become grantable.
    At(Instant),
    /// Nothing time-based will change; wait for an external event (an
    /// enqueue, a completion or a penalty).
    ExternalEvent,
}
