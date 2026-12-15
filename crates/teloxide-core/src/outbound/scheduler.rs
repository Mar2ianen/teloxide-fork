//! Deterministic outbound scheduling model.
//!
//! This module contains the pure state machine: time is passed as a parameter,
//! with no Tokio actor or transport dependency. The actor and public permits
//! drive this model from the surrounding outbound runtime.
//!
//! Invariants:
//!
//! - one enqueue yields at most one permit;
//! - FIFO within the same effective priority; ordering lanes are strictly FIFO
//!   in enqueue order regardless of priority or `not_before`;
//! - only the lane head can be granted; `Serial` lanes keep their lock until
//!   completion, while `OrderedStart` lanes release it at start;
//! - cancelling a waiting job removes it without a phantom lock;
//! - rolling-window budget is debited at grant time; it is refunded only for an
//!   explicit `NoRequest` completion when no outbound request started;
//! - `RetryAfter` penalties carry an explicit scope and are never derived from
//!   the request scope;
//! - the scheduler never retries requests on its own;
//! - pending jobs of the same latest-wins slot are replaced (the replacement
//!   inherits the queue position and the scheduling age of the superseded job),
//!   and incompatible metadata is rejected instead of silently creating a
//!   second pending job;
//! - a job whose weight fits no positive applicable window is rejected at
//!   enqueue; a zero-capacity window instead blocks it until `set_limits`;
//! - a top-aged candidate blocked by window capacity reserves the window: later
//!   jobs consuming the same window are held back until the blocked candidate
//!   can be granted, so a heavy job cannot starve behind a stream of lighter
//!   ones;
//! - arbitration is event-driven: a persistent candidate heap is popped
//!   incrementally, failed candidates sleep in a blocked deadline heap, and a
//!   full collect+sort pass never happens per tick.

use std::{
    cmp::{Ordering, Reverse},
    collections::{BTreeSet, BinaryHeap, HashMap, VecDeque},
    num::NonZeroU32,
    time::{Duration, Instant},
};

const BLOCKED_FOREVER_DELAY: Duration = Duration::from_secs(365 * 24 * 3600);

use super::types::{
    AgingPolicy, EnqueueError, EnqueueOutcome, Grant, JobId, OutboundChatKey, OutboundClass,
    OutboundClassLimits, OutboundClassWindowLimit, OutboundCompletion, OutboundCorrelationId,
    OutboundEnqueueMode, OutboundLaneKey, OutboundLaneMode, OutboundLimits, OutboundMeta,
    OutboundPriority, OutboundResourceKey, OutboundScope, OutboundSnapshot, SchedulerConfigError,
    SchedulerWakeup, WindowChatKind, WindowLimit,
};

/// A granted job whose permit is still in flight. Its lane may already be
/// released for an `OrderedStart` request; the penalty scope is carried by
/// the completion itself, so it is not stored here.
struct InFlight {
    lane: Option<OutboundLaneKey>,
    scope: OutboundScope,
    class: super::types::OutboundClass,
    weight: u32,
}

/// A live job that has not been granted yet.
pub(crate) struct EnqueueOptions {
    pub(crate) lane_mode: OutboundLaneMode,
    pub(crate) mode: OutboundEnqueueMode,
    pub(crate) queue_capacity: usize,
    pub(crate) not_before: Option<Instant>,
    pub(crate) now: Instant,
    pub(crate) correlation_id: Option<OutboundCorrelationId>,
}

struct Job {
    meta: OutboundMeta,
    correlation_id: Option<OutboundCorrelationId>,
    sequence: u64,
    /// The moment the job became ready; aging is measured from this instant.
    ready_at: Instant,
    /// The delay deadline, if the job is still waiting for time. Cleared when
    /// the job becomes ready.
    not_before: Option<Instant>,
    /// The latest-wins slot this job belongs to, if any. Used to clean up
    /// the coalesce map when the job is granted or cancelled.
    coalesce_key: Option<InternalCoalesceKey>,
    /// The job's position inside its ordering lane, assigned from the
    /// lane's own counter at enqueue (and inherited by a replacement).
    /// The lane counter is independent of the global sequence, so lane
    /// FIFO survives the global sequence wraparound. `None` for unlaned
    /// jobs.
    lane_order: Option<u64>,
    /// Whether the job's freshest candidate entry is still in the
    /// candidate heap (cleared when it pops, granted, parked or blocked).
    in_candidate_heap: bool,
    /// The effective priority of the freshest candidate entry for this
    /// job; entries with a lower effective are stale and skipped on pop.
    candidate_effective: u8,
    /// Whether the job currently sleeps in the blocked heap. Its entry is
    /// dropped lazily when it surfaces and counted in `stale_blocked`, so
    /// the accounting never underflows and the heap can be compacted.
    in_blocked_heap: bool,
    /// The reservation queue this job is parked in, if any. Parked
    /// entries are dropped lazily and counted in the reservation's
    /// `stale` counter.
    parked_in: Option<WindowRef>,
    /// The window this job's block reserved (the job is the reservation
    /// owner). When the owner dies the hold is released and the parked
    /// queue is woken immediately.
    reservation_owner: Option<WindowRef>,
}

/// An ordering lane: strictly FIFO in sequence order. The lane head is the
/// only job that can be granted while the lane is locked; `Serial` keeps the
/// lock until completion and `OrderedStart` releases it at explicit start.
/// The head can still be delayed, which blocks the whole lane until ready.
///
/// Pending jobs are keyed by `(lane order, job id)` for O(log N) insertion
/// and head removal. The order comes from the lane's own counter, so lane
/// FIFO is immune to the global sequence wraparound. Cancelled or
/// superseded entries are dropped lazily when they reach the head and
/// counted in `stale` for periodic compaction.
struct LaneState {
    pending: BTreeSet<(u64, JobId)>,
    mode: OutboundLaneMode,
    in_flight: Option<JobId>,
    /// Active permit count for bounded concurrent lanes. Serial and
    /// explicit-start lanes use `in_flight` as their lock owner.
    in_flight_count: usize,
    /// Order counter of the next enqueued job; wraps after 2^64 enqueues
    /// to this lane (unobservable in practice).
    next_order: u64,
    /// Lane-pending entries whose job is gone; compacted when they
    /// dominate the pending set.
    stale: usize,
    /// Whether the current head is already represented in the candidate
    /// heap; prevents duplicate lane entries.
    in_candidate_heap: bool,
    /// Whether the lane's blocked-heap entry is still pending. Tracked so
    /// that cancelling the lane head can account the stale blocked entry.
    in_blocked_heap: bool,
    /// Generation of the lane's current blocked node; a node with a lower
    /// generation is stale and ignored when it surfaces.
    blocked_generation: u64,
    /// The effective priority of the freshest candidate entry for this
    /// lane; entries with a lower effective are stale and skipped on pop.
    candidate_effective: u8,
}

impl LaneState {
    fn has_capacity(&self) -> bool {
        self.mode.has_capacity(self.in_flight_count)
    }

    fn is_idle(&self) -> bool {
        let active_permits = match self.mode {
            OutboundLaneMode::BoundedOrderedStart(_) => self.in_flight_count,
            OutboundLaneMode::Serial | OutboundLaneMode::OrderedStart => {
                usize::from(self.in_flight.is_some())
            }
        };
        policy::retire_lane(self.pending.is_empty(), active_permits)
    }
}

struct DelayedJob {
    not_before: Instant,
    sequence: u64,
    job: JobId,
}

impl Ord for DelayedJob {
    fn cmp(&self, other: &Self) -> Ordering {
        self.not_before
            .cmp(&other.not_before)
            .then_with(|| self.sequence.cmp(&other.sequence))
            .then_with(|| self.job.cmp(&other.job))
    }
}

impl PartialOrd for DelayedJob {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for DelayedJob {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for DelayedJob {}

/// Identity of a latest-wins slot, derived by the scheduler from the request
/// metadata. The caller only supplies the `user_key`; scope, lane and class
/// always come from the `OutboundMeta`, so a replacement can never change
/// them. The accounting weight is deliberately not part of the key: a weight
/// change on an existing slot is rejected with an explicit error.
#[derive(Clone, PartialEq, Eq, Hash)]
struct InternalCoalesceKey {
    scope: OutboundScope,
    lane: Option<OutboundLaneKey>,
    class: OutboundClass,
    user_key: u64,
}

mod policy;
mod window;
use window::{chat_window_applies, WindowEvent, WindowSet};

#[derive(Clone, PartialEq, Eq, Hash)]
enum PenaltyKey {
    Global,
    Chat(OutboundChatKey),
    Resource(OutboundResourceKey),
}

/// A job that is ready to be granted: either an unlaned job or the head of
/// a free ordering lane.
#[derive(Clone)]
struct Candidate {
    job: JobId,
    weight: NonZeroU32,
    scope: OutboundScope,
}

/// What a candidate-heap entry refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum CandidateRef {
    Job(JobId),
    Lane(OutboundLaneKey),
}

/// Persistent candidate key: highest effective priority first, FIFO by
/// sequence within one level. The key is validated lazily on pop (aging may
/// have raised the effective priority, the lane head may have changed).
#[derive(Clone, Copy, PartialEq, Eq)]
struct CandidateKey {
    effective: u8,
    sequence: u64,
    reference: CandidateRef,
}

impl Ord for CandidateKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.effective
            .cmp(&other.effective)
            .then_with(|| other.sequence.cmp(&self.sequence))
            .then_with(|| self.reference.cmp(&other.reference))
    }
}

impl PartialOrd for CandidateKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn class_window_sets(
    limits: &[OutboundClassWindowLimit],
) -> HashMap<super::types::OutboundClass, WindowSet> {
    let mut grouped: HashMap<super::types::OutboundClass, Vec<OutboundClassWindowLimit>> =
        HashMap::new();
    for limit in limits {
        grouped.entry(limit.class).or_default().push(*limit);
    }
    grouped
        .into_iter()
        .map(|(class, limits)| (class, WindowSet::new_class(&limits, class)))
        .collect()
}

/// A candidate that failed admission: it sleeps until `until` and is then
/// re-inserted into the candidate heap. The reference is re-validated on
/// promotion, so a lane entry whose head changed wakes the current head.
#[derive(Clone, Copy, PartialEq, Eq)]
struct BlockedJob {
    until: Instant,
    /// A permanent block is lifted only by a settings update. Its deadline is
    /// intentionally not exposed as a timer wake-up.
    permanent: bool,
    /// Ownership token of the node. Lane nodes carry the lane's blocked
    /// generation: a node whose generation does not match the lane's
    /// current one is stale (replaced by a fresh wake node) and never
    /// touches the lane when it surfaces.
    generation: u64,
    reference: CandidateRef,
}

impl Ord for BlockedJob {
    fn cmp(&self, other: &Self) -> Ordering {
        // `blocked` is a min-heap through `Reverse`: finite deadlines must
        // always precede permanent nodes, regardless of the sentinel
        // deadline used by a permanent node.
        self.permanent
            .cmp(&other.permanent)
            .then_with(|| self.until.cmp(&other.until))
            .then_with(|| self.generation.cmp(&other.generation))
            .then_with(|| self.reference.cmp(&other.reference))
    }
}

impl PartialOrd for BlockedJob {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The moment a candidate's effective priority rises by one level, so that
/// the candidate heap can be re-keyed by event instead of by a full
/// recomputation per tick.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct AgingEvent {
    at: Instant,
    reference: CandidateRef,
}

/// A window that a top-aged candidate could not fit: it is held back until
/// `until`, and the candidates that consume it are parked in `queue` so
/// that lighter traffic cannot starve the blocked candidate.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum WindowRef {
    Global,
    ClassGlobal(OutboundClass),
    Chat(OutboundChatKey),
    ClassChat(OutboundChatKey, OutboundClass),
}

/// A window held back for a blocked top-aged candidate. `until` is the
/// moment the hold ends (re-armed when the head is granted or a candidate
/// is re-blocked); while the hold is active every consumer of the window is
/// parked in `queue`. On expiry exactly the head is promoted per tick, so a
/// rate-limited drain stays linear instead of re-pushing the whole queue.
///
/// `owner` is the candidate whose block created (or last extended) the
/// hold; when it dies the hold is released and the parked queue is woken
/// immediately, because the new state of the window may admit the parked
/// jobs right away. `stale` counts parked entries whose job is gone; the
/// queue is rebuilt when they dominate, so a hot latest-wins slot cannot
/// grow a reservation queue without bound.
struct Reservation {
    owner: Option<CandidateRef>,
    until: Instant,
    queue: VecDeque<CandidateRef>,
    stale: usize,
}

/// The verdict of the admission check for one candidate.
#[derive(Clone)]
enum Admission {
    /// The candidate can be granted right now.
    Pass,
    /// The candidate cannot be granted before `until`; `reserve` is the
    /// window (if any) that must be held back until `until` so that the
    /// candidate is not starved by lighter traffic.
    Blocked { until: Instant, reserve: Option<WindowRef> },
    /// The candidate is blocked by a zero-capacity window. It is re-armed
    /// only by a settings update; no timer deadline can make it grantable.
    BlockedForever,
    /// The candidate consumes a window that is already reserved for an
    /// older blocked candidate; it is parked without further processing.
    Reserved,
}

/// The aging quantum in nanoseconds, in `u128` so quanta above
/// `u64::MAX` nanoseconds (~584 years) are not silently truncated.
fn quantum_nanos(quantum: Duration) -> u128 {
    quantum.as_nanos().max(1)
}

/// Priority levels gained after `waited`, capped at `max_boost`. This is
/// the single aging policy shared by [`effective_priority`] and the
/// wake-up scheduling in `schedule_aging`, so the two can never disagree
/// by narrowing the quantum (#324).
fn boost_levels(waited: Duration, quantum: Duration, max_boost: u8) -> u64 {
    (waited.as_nanos() / quantum_nanos(quantum)).min(u128::from(max_boost)) as u64
}

/// The delay after which `steps` aging quanta have elapsed, computed in
/// checked `u128` nanosecond arithmetic. Returns `None` when the delay
/// is not representable as a [`Duration`]; callers treat that (and an
/// unrepresentable wake-up instant) as "no wake-up scheduled" rather
/// than silently wrapping to a near-instant promotion.
fn aging_delay(steps: u64, quantum: Duration) -> Option<Duration> {
    let nanos = u128::from(steps).checked_mul(quantum_nanos(quantum))?;
    let secs = u64::try_from(nanos / 1_000_000_000).ok()?;
    let subsec_nanos = (nanos % 1_000_000_000) as u32;
    Some(Duration::new(secs, subsec_nanos))
}

/// Adds `duration` to `at`, saturating to the largest representable
/// instant when the exact sum overflows (#325). Used for penalty
/// deadlines: an absurd `RetryAfter` duration must neither panic nor
/// silently become an immediate deadline — the saturated result is the
/// farthest representable deadline, so the penalty effectively never
/// expires within any realistic horizon. The result is maximal and
/// monotonic in `duration`: binary search narrows to the largest
/// representable offset ≤ `duration` (repeated halving is neither,
/// and could penalize a larger RetryAfter for less time than a
/// smaller one).
pub(crate) fn saturating_add_instant(at: Instant, duration: Duration) -> Instant {
    saturating_add(at, duration, |at, d| at.checked_add(d))
}

/// Generic saturating addition over an instant type with checked
/// addition. Binary-searches the largest representable offset not
/// exceeding `duration`.
pub(crate) fn saturating_add<T: Copy>(
    at: T,
    duration: Duration,
    checked_add: impl Fn(T, Duration) -> Option<T>,
) -> T {
    if let Some(v) = checked_add(at, duration) {
        return v;
    }
    // Invariant: `lo` is representable, `hi` is not, `lo < hi`.
    let (mut lo, mut hi) = (Duration::ZERO, duration);
    while hi > lo + Duration::from_nanos(1) {
        let mid = lo + (hi - lo) / 2;
        if checked_add(at, mid).is_some() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    checked_add(at, lo).expect("lo is representable by construction")
}

/// Validates rolling-window durations against the representability
/// policy (#325): positive, and `base + window` must be representable.
/// Validation runs before any state is committed, so a rejected update
/// leaves the previous limits in effect.
fn validate_window_durations(
    windows: impl Iterator<Item = Duration>,
    base: Instant,
) -> Result<(), SchedulerConfigError> {
    for window in windows {
        if window.is_zero() {
            return Err(SchedulerConfigError::ZeroWindowDuration);
        }
        if base.checked_add(window).is_none() {
            return Err(SchedulerConfigError::UnrepresentableWindowDuration);
        }
    }
    Ok(())
}

/// Effective priority: base priority raised by aging, capped at the highest
/// level. Aging is measured from the moment the job became ready.
fn effective_priority(job: &Job, aging: &AgingPolicy, now: Instant) -> u8 {
    let base = u64::from(job.meta.priority.get());
    let waited = now.saturating_duration_since(job.ready_at);
    let boost = boost_levels(waited, aging.quantum, aging.max_boost);
    (base + boost).min(u64::from(OutboundPriority::HIGHEST.get())) as u8
}

/// Deterministic outbound scheduling state machine.
pub(crate) struct SchedulerState {
    jobs: HashMap<JobId, Job>,
    /// Persistent candidate heap: unlaned ready jobs and free lane heads,
    /// ordered by (effective priority desc, sequence asc). Entries are
    /// validated lazily on pop; dead entries are counted and compacted.
    candidates: BinaryHeap<CandidateKey>,
    /// Candidates that failed admission, ordered by their earliest
    /// eligibility.
    blocked: BinaryHeap<Reverse<BlockedJob>>,
    /// Aging deadlines: when a candidate's effective priority rises, its
    /// heap entry is re-keyed by event.
    aging_events: BinaryHeap<Reverse<AgingEvent>>,
    /// Windows held back for a top-aged candidate that could not fit; the
    /// consumers of a reserved window sleep in its queue.
    reservations: HashMap<WindowRef, Reservation>,
    delayed: BinaryHeap<Reverse<DelayedJob>>,
    lanes: HashMap<OutboundLaneKey, LaneState>,
    coalesce: HashMap<InternalCoalesceKey, JobId>,
    global_windows: WindowSet,
    chat_window_sets: HashMap<OutboundChatKey, WindowSet>,
    class_global_windows: HashMap<super::types::OutboundClass, WindowSet>,
    class_chat_window_sets: HashMap<(OutboundChatKey, super::types::OutboundClass), WindowSet>,
    class_limits: OutboundClassLimits,
    penalties: HashMap<PenaltyKey, Instant>,
    in_flight: HashMap<JobId, InFlight>,
    /// Trigger counter for candidate-heap compaction (#341): counts
    /// candidate invalidation events since the last rebuild
    /// (cancellation of a job with an outstanding entry via
    /// `had_candidate_entry`, superseded keys dropped at pop). It is
    /// a heuristic only and must never be used for admission
    /// decisions. Lane-head cancellations are NOT counted here (their
    /// orphaned lane entry is accounted in `lane_state.stale` and
    /// dropped via the lane drain), and compaction resets this counter
    /// to zero rather than recounting retained-but-obsolete keys of
    /// live references: counting those could keep the trigger
    /// condition true after a rebuild and make every enqueue pay a
    /// full rebuild with no progress (see
    /// `compact_candidate_heap_if_needed`).
    stale_candidates: usize,
    /// Blocked-heap entries whose job/lane is gone; dropped lazily on pop.
    stale_blocked: usize,
    /// Number of delayed-heap entries whose job is gone; compacted
    /// opportunistically so that a hot latest-wins key cannot grow the heap.
    stale_delayed: usize,
    next_sequence: u64,
    next_job_id: u64,
    aging: AgingPolicy,
    chat_limits: Vec<WindowLimit>,
    global_limits: Vec<WindowLimit>,
}

/// Canonical weight-fit policy (#353): the capacity of the first
/// positive-capacity *applicable* window that cannot fit `weight`, in
/// the established family order global → class-global → chat →
/// class-chat; `None` when the weight fits everywhere or only
/// zero-capacity (pause) windows apply. Zero capacity is an explicit
/// pause, never a fit failure. Used identically by enqueue admission
/// and by settings-update preflight (with the unchecked families
/// passed as empty slices), so the two policies cannot drift; runtime
/// applicability additionally goes through the same
/// `chat_window_applies` predicate used to build window sets.
fn first_unfittable_capacity(
    global: &[WindowLimit],
    class_global: &[OutboundClassWindowLimit],
    chat: &[WindowLimit],
    class_chat: &[OutboundClassWindowLimit],
    scope: &OutboundScope,
    class: OutboundClass,
    weight: u32,
) -> Option<u32> {
    if let Some(window) = global.iter().find(|w| w.capacity != 0 && weight > w.capacity) {
        return Some(window.capacity);
    }
    if let Some(window) = class_global
        .iter()
        .filter(|window| window.class == class && window.capacity != 0)
        .find(|window| weight > window.capacity)
    {
        return Some(window.capacity);
    }
    if let Some(chat_key) = scope.chat_key() {
        let kind = chat_key.window_chat_kind();
        if let Some(window) = chat
            .iter()
            .filter(|w| chat_window_applies(w.kind, kind))
            .find(|w| w.capacity != 0 && weight > w.capacity)
        {
            return Some(window.capacity);
        }
        if let Some(window) = class_chat
            .iter()
            .filter(|window| window.class == class && window.capacity != 0)
            .find(|window| weight > window.capacity)
        {
            return Some(window.capacity);
        }
    }
    None
}

impl SchedulerState {
    #[cfg(test)]
    pub(crate) fn new(
        limits: OutboundLimits,
        aging: AgingPolicy,
    ) -> Result<Self, SchedulerConfigError> {
        Self::new_with_class_limits(limits, OutboundClassLimits::default(), aging)
    }

    pub(crate) fn new_with_class_limits(
        limits: OutboundLimits,
        class_limits: OutboundClassLimits,
        aging: AgingPolicy,
    ) -> Result<Self, SchedulerConfigError> {
        validate_window_durations(
            limits.global.iter().chain(limits.chat.iter()).map(|window| window.window),
            Instant::now(),
        )?;
        // Global windows apply to every request regardless of its chat
        // kind; a kind-specific global window would be silently filtered
        // out for one kind, so it is a configuration error.
        if limits.global.iter().any(|w| w.kind != WindowChatKind::Any) {
            return Err(SchedulerConfigError::KindSpecificGlobalWindow);
        }
        validate_window_durations(
            class_limits.global.iter().chain(class_limits.chat.iter()).map(|window| window.window),
            Instant::now(),
        )?;
        if aging.quantum.is_zero() {
            return Err(SchedulerConfigError::ZeroAgingQuantum);
        }
        // Anti-starvation is a guarantee only if aging can lift a LOWEST
        // job all the way to HIGHEST; otherwise an endless stream of
        // higher-priority jobs could starve it forever.
        if u16::from(aging.max_boost)
            < u16::from(OutboundPriority::HIGHEST.get() - OutboundPriority::LOWEST.get())
        {
            return Err(SchedulerConfigError::AgingCannotReachHighest {
                max_boost: aging.max_boost,
            });
        }
        let global_limits = limits.global;
        let chat_limits = limits.chat;
        let global_windows = WindowSet::new(&global_limits, WindowChatKind::Any);
        let class_global_windows = class_window_sets(&class_limits.global);
        Ok(Self {
            jobs: HashMap::new(),
            candidates: BinaryHeap::new(),
            blocked: BinaryHeap::new(),
            aging_events: BinaryHeap::new(),
            reservations: HashMap::new(),
            delayed: BinaryHeap::new(),
            lanes: HashMap::new(),
            coalesce: HashMap::new(),
            global_windows,
            chat_window_sets: HashMap::new(),
            class_global_windows,
            class_chat_window_sets: HashMap::new(),
            class_limits,
            penalties: HashMap::new(),
            in_flight: HashMap::new(),
            stale_candidates: 0,
            stale_blocked: 0,
            stale_delayed: 0,
            next_sequence: 0,
            next_job_id: 0,
            aging,
            chat_limits,
            global_limits,
        })
    }

    /// Enqueues a job. With [`OutboundEnqueueMode::ReplacePending`] a still
    /// pending job of the same latest-wins slot is superseded: the new job
    /// inherits its queue position and scheduling age, the old job id is
    /// invalidated, and the superseded id is reported in the outcome. A
    /// weight change on an existing slot is rejected, as is a weight that
    /// never fits an applicable window.
    #[cfg(test)]
    pub(crate) fn enqueue(
        &mut self,
        meta: OutboundMeta,
        mode: OutboundEnqueueMode,
        queue_capacity: usize,
        not_before: Option<Instant>,
        now: Instant,
    ) -> Result<EnqueueOutcome, EnqueueError> {
        self.enqueue_with_lane_mode_and_correlation(
            meta,
            EnqueueOptions {
                lane_mode: OutboundLaneMode::Serial,
                mode,
                queue_capacity,
                not_before,
                now,
                correlation_id: None,
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn enqueue_with_lane_mode(
        &mut self,
        meta: OutboundMeta,
        lane_mode: OutboundLaneMode,
        mode: OutboundEnqueueMode,
        queue_capacity: usize,
        not_before: Option<Instant>,
        now: Instant,
    ) -> Result<EnqueueOutcome, EnqueueError> {
        self.enqueue_with_lane_mode_and_correlation(
            meta,
            EnqueueOptions {
                lane_mode,
                mode,
                queue_capacity,
                not_before,
                now,
                correlation_id: None,
            },
        )
    }

    pub(crate) fn enqueue_with_correlation(
        &mut self,
        meta: OutboundMeta,
        mode: OutboundEnqueueMode,
        queue_capacity: usize,
        not_before: Option<Instant>,
        now: Instant,
        correlation_id: Option<OutboundCorrelationId>,
    ) -> Result<EnqueueOutcome, EnqueueError> {
        self.enqueue_with_lane_mode_and_correlation(
            meta,
            EnqueueOptions {
                lane_mode: OutboundLaneMode::Serial,
                mode,
                queue_capacity,
                not_before,
                now,
                correlation_id,
            },
        )
    }

    pub(crate) fn enqueue_with_lane_mode_and_correlation(
        &mut self,
        meta: OutboundMeta,
        options: EnqueueOptions,
    ) -> Result<EnqueueOutcome, EnqueueError> {
        let EnqueueOptions { lane_mode, mode, queue_capacity, not_before, now, correlation_id } =
            options;
        // A job that exceeds a positive-capacity applicable window could
        // never be granted; reject it at enqueue time instead of parking it
        // forever. A zero-capacity window is an explicit pause.
        if let Some(capacity) = first_unfittable_capacity(
            &self.global_limits,
            &self.class_limits.global,
            &self.chat_limits,
            &self.class_limits.chat,
            &meta.scope,
            meta.class,
            meta.weight.get(),
        ) {
            return Err(EnqueueError::WeightExceedsWindow {
                scope: meta.scope,
                weight: meta.weight,
                capacity,
            });
        }

        let coalesce_key = match mode {
            OutboundEnqueueMode::Fifo => None,
            OutboundEnqueueMode::ReplacePending { user_key } => Some(InternalCoalesceKey {
                scope: meta.scope.clone(),
                lane: meta.lane,
                class: meta.class,
                user_key,
            }),
        };

        let mut superseded = None;
        let mut inherited_ready_at = None;
        let mut inherited_lane_order = None;
        let sequence = match coalesce_key.as_ref() {
            Some(key) => match self.coalesce.get(key).copied() {
                Some(old) if self.jobs.contains_key(&old) && !self.in_flight.contains_key(&old) => {
                    if self.jobs[&old].meta.weight != meta.weight {
                        return Err(EnqueueError::IncompatibleCoalesceMetadata);
                    }
                    let old_job = &self.jobs[&old];
                    let sequence = old_job.sequence;
                    // Age is inherited only for ready -> ready replacements:
                    // a delayed job's age has not started yet, so the
                    // replacement starts aging when it actually becomes
                    // ready.
                    inherited_ready_at = old_job.not_before.is_none().then_some(old_job.ready_at);
                    inherited_lane_order = old_job.lane_order;
                    self.remove_waiting(old, now);
                    superseded = Some(old);
                    sequence
                }
                _ => self.take_sequence(),
            },
            None => self.take_sequence(),
        };

        // Backlog bound. A latest-wins replacement removed the superseded
        // job already and does not grow the backlog, so it is admitted even
        // at capacity; a brand-new job is rejected when the backlog is
        // full.
        if superseded.is_none() && self.jobs.len() >= queue_capacity {
            return Err(EnqueueError::QueueFull);
        }

        let job = JobId(self.next_job_id);
        self.next_job_id += 1;
        // A replacement of a ready job keeps its scheduling age, so a hot
        // latest-wins slot cannot starve by resetting its own aging. A
        // delayed job restarts aging when it becomes ready (at promotion).
        let ready_at = match (not_before, inherited_ready_at) {
            (None, Some(ready_at)) => ready_at,
            _ => now,
        };
        // A replacement of a laned job inherits the lane order, keeping
        // its position in the lane FIFO.
        let lane = meta.lane;
        let lane_order = match (lane, inherited_lane_order) {
            (Some(_), Some(order)) => Some(order),
            _ => None,
        };
        self.jobs.insert(
            job,
            Job {
                meta,
                correlation_id,
                sequence,
                ready_at,
                not_before,
                coalesce_key: coalesce_key.clone(),
                lane_order,
                in_candidate_heap: false,
                candidate_effective: 0,
                in_blocked_heap: false,
                parked_in: None,
                reservation_owner: None,
            },
        );
        if let Some(until) = not_before {
            self.delayed.push(Reverse(DelayedJob { not_before: until, sequence, job }));
        }
        match lane {
            Some(lane) => {
                let order = self.insert_lane_pending(lane, job, lane_order, lane_mode);
                self.jobs.get_mut(&job).expect("job exists").lane_order = Some(order);
                // A replacement of the queued head may change its priority:
                // drop the lane's candidate state so that the fresh key
                // reflects the new head (the old heap entry is skipped as
                // stale by its effective mismatch).
                if superseded.is_some_and(|old| {
                    self.lanes
                        .get(&lane)
                        .is_some_and(|l| l.pending.first().is_some_and(|&(_, id)| id == old))
                }) {
                    if let Some(lane_state) = self.lanes.get_mut(&lane) {
                        lane_state.in_candidate_heap = false;
                        lane_state.candidate_effective = 0;
                    }
                }
                self.push_lane_head_candidate(lane, now);
                // push_lane_head_candidate early-returns for lanes at
                // capacity or represented by a blocked node; a newly
                // enqueued head of such a lane must still become the
                // reservation carrier (hunt H12, seed 0xdead_beef).
                self.restore_lane_head_carrier(lane);
            }
            None if not_before.is_none() => self.push_job_candidate(job, now),
            None => {} // unlaned delayed: only the heap
        }
        if let Some(key) = coalesce_key {
            self.coalesce.insert(key, job);
        }

        self.compact_delayed_if_needed();
        self.compact_candidate_heap_if_needed();
        self.compact_blocked_if_needed();
        Ok(EnqueueOutcome { job, superseded })
    }

    /// Issues the next global sequence number. Before the counter wraps,
    /// all live sequences are rebased so that no data structure holds
    /// values from both sides of the wrap.
    fn take_sequence(&mut self) -> u64 {
        if self.next_sequence == u64::MAX {
            self.rebase_sequences();
        }
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1);
        sequence
    }

    fn rebase_sequences(&mut self) {
        let Some(min) = self.jobs.values().map(|job| job.sequence).min() else {
            self.next_sequence = 0; // no live jobs: the counter restarts
            return;
        };
        if min == 0 {
            // A live job holds sequence 0 while the counter is about to
            // wrap: renumber all live sequences densely in their current
            // (FIFO) order, so that newly issued sequences continue after
            // them instead of colliding with sequence 0.
            let mut ordered: Vec<u64> = self.jobs.values().map(|job| job.sequence).collect();
            ordered.sort_unstable();
            let mut renumbered: HashMap<u64, u64> = HashMap::with_capacity(ordered.len());
            for (new, &old) in ordered.iter().enumerate() {
                renumbered.insert(old, new as u64);
            }
            for job in self.jobs.values_mut() {
                job.sequence = renumbered[&job.sequence];
            }
        } else {
            for job in self.jobs.values_mut() {
                job.sequence = policy::shifted_sequence(job.sequence, min)
                    .expect("live sequence is at least the live minimum");
            }
        }
        // Both branches rebuild the sequence-keyed heaps from live jobs
        // only. Stale entries (cancelled jobs, superseded replacements)
        // can carry sequences below the live minimum — lazy cancellation
        // retains them — so subtracting `min` from every stored key
        // would underflow (debug) or wrap (release) and corrupt the heap
        // order (#330). Filtering by sequence alone is also wrong: a
        // stale entry can share its sequence with a latest-wins
        // replacement, which would keep the dead entry and break the
        // stale counter. Re-key each surviving entry from its live job
        // (lane entries from their current head).
        self.delayed = self
            .delayed
            .drain()
            .filter_map(|Reverse(mut delayed)| {
                let job = self.jobs.get(&delayed.job)?;
                delayed.sequence = job.sequence;
                Some(Reverse(delayed))
            })
            .collect();
        self.stale_delayed = 0; // the rebuild dropped the stale entries
        self.stale_candidates = 0; // ditto for the candidate rebuild below
        let mut rebuilt = BinaryHeap::new();
        for mut key in self.candidates.drain() {
            match key.reference {
                CandidateRef::Job(job_id) => {
                    if let Some(job) = self.jobs.get(&job_id) {
                        key.sequence = job.sequence;
                        rebuilt.push(key);
                    }
                }
                CandidateRef::Lane(lane) => {
                    let live_head_sequence = {
                        let Some(lane_state) = self.lanes.get_mut(&lane) else {
                            continue;
                        };
                        // drop stale heads first, exactly like
                        // push_lane_head_candidate does, so that a
                        // cancelled head cannot hide the live one
                        while let Some(&(_, job_id)) = lane_state.pending.first() {
                            if self.jobs.contains_key(&job_id) {
                                break;
                            }
                            lane_state.pending.pop_first();
                            lane_state.stale -= 1;
                        }
                        lane_state
                            .pending
                            .first()
                            .and_then(|&(_, job_id)| self.jobs.get(&job_id))
                            .map(|head| head.sequence)
                    };
                    match live_head_sequence {
                        Some(sequence) => {
                            key.sequence = sequence;
                            rebuilt.push(key);
                        }
                        None => {
                            // no live head: the lane entry is gone;
                            // release the candidate state so that a
                            // future push can represent the lane again
                            if let Some(lane_state) = self.lanes.get_mut(&lane) {
                                lane_state.in_candidate_heap = false;
                                lane_state.candidate_effective = 0;
                            }
                            if self.lanes.get(&lane).is_some_and(LaneState::is_idle) {
                                self.lanes.remove(&lane);
                            }
                        }
                    }
                }
            }
        }
        self.candidates = rebuilt;
        self.next_sequence = self.jobs.values().map(|job| job.sequence).max().unwrap() + 1;
    }
    /// Releases a reservation owned by `owner` and wakes its parked FIFO.
    ///
    /// A job may own at most one reservation. This helper is also used when
    /// an owner is re-evaluated and its blocking window changes, so an old
    /// hold cannot become a phantom lock after the job moves to another
    /// window.
    fn release_reservation(&mut self, window: &WindowRef, owner: CandidateRef, now: Instant) {
        if self.reservations.get(window).is_none_or(|reservation| reservation.owner != Some(owner))
        {
            return;
        }
        let Some(reservation) = self.reservations.remove(window) else { return };
        for reference in reservation.queue {
            if let CandidateRef::Job(job_id) = reference {
                if let Some(job) = self.jobs.get_mut(&job_id) {
                    if job.parked_in.as_ref() == Some(window) {
                        job.parked_in = None;
                    }
                }
            }
            self.push_reference(reference, now);
        }
    }

    /// Removes a job that has not been granted yet. All removal is lazy:
    /// the delayed-heap, blocked-heap and candidate-heap entries are
    /// skipped when they surface, the lane-pending entry is dropped when it
    /// reaches the head, and the coalesce entry is removed eagerly because
    /// a stale slot must never be reused.
    ///
    /// Stale accounting (#341, see `stale_candidates`): a cancelled
    /// non-lane job with an outstanding candidate entry counts there;
    /// lane-head cancellations count in `lane_state.stale` instead;
    /// superseded keys are counted when dropped at pop time. If the job
    /// was the owner of a window
    /// hold, the hold is released and every parked job is woken
    /// immediately.
    fn remove_waiting(&mut self, job: JobId, now: Instant) {
        let Some(job_struct) = self.jobs.get(&job) else { return };
        let coalesce_key = job_struct.coalesce_key.clone();
        let was_delayed = job_struct.not_before.is_some();
        let had_candidate_entry = job_struct.in_candidate_heap;
        let lane = job_struct.meta.lane;
        if was_delayed {
            self.stale_delayed += 1;
        }
        if job_struct.in_blocked_heap {
            self.stale_blocked += 1;
        }
        if let Some(window) = job_struct.parked_in.clone() {
            if let Some(reservation) = self.reservations.get_mut(&window) {
                reservation.stale += 1;
            }
        }
        // Hunt H5: lane queue entries have no parked_in backlink;
        // count the entry stale when this was the lane's last live job
        // so compaction can reclaim dead lane refs behind a live front.
        if let Some(lane_key) = lane {
            let lane_has_live = self.lanes.get(&lane_key).is_some_and(|state| {
                state.pending.iter().any(|&(_, id)| id != job && self.jobs.contains_key(&id))
            });
            if !lane_has_live {
                for reservation in self.reservations.values_mut() {
                    if reservation.queue.contains(&CandidateRef::Lane(lane_key)) {
                        reservation.stale = reservation.stale.saturating_add(1);
                    }
                }
            }
        }
        if let Some(window) = job_struct.reservation_owner.clone() {
            let owner = match lane {
                Some(lane) => CandidateRef::Lane(lane),
                None => CandidateRef::Job(job),
            };
            // The candidate the window was held back for is gone: release
            // the hold and wake every parked job now — the window state
            // may admit them immediately.
            self.release_reservation(&window, owner, now);
        }
        self.remove_coalesce_entry(job, coalesce_key);
        self.jobs.remove(&job);
        // Count the entry that stays behind in the candidate heap or lane
        // queue; it is dropped when it surfaces.
        match lane {
            Some(lane) => {
                if let Some(lane_state) = self.lanes.get_mut(&lane) {
                    lane_state.stale += 1;
                    if lane_state.in_blocked_heap {
                        if lane_state.pending.iter().any(|&(_, id)| self.jobs.contains_key(&id)) {
                            // A successor survives, but the current node's
                            // deadline was computed for the cancelled
                            // head's weight/scope and would hold the
                            // successor back. Wake the lane immediately
                            // with a fresh node; the old node is accounted
                            // stale (its generation no longer matches) and
                            // never touches the lane when it surfaces.
                            // The counter wraps after 2^64 wake nodes
                            // (astronomically unreachable); in the wrap
                            // epoch a very old node could collide with a
                            // fresh generation, which would only re-push a
                            // lane head early once - acceptable for the
                            // draft model.
                            lane_state.blocked_generation =
                                lane_state.blocked_generation.wrapping_add(1);
                            self.stale_blocked += 1;
                            self.blocked.push(Reverse(BlockedJob {
                                until: now,
                                permanent: false,
                                generation: lane_state.blocked_generation,
                                reference: CandidateRef::Lane(lane),
                            }));
                        } else {
                            // No live pending job left: the node is dead
                            // and accounted for compaction. Clear the
                            // lane's blocked flag together with the node:
                            // a later job on the same lane must be able to
                            // become a candidate again.
                            self.stale_blocked += 1;
                            lane_state.in_blocked_heap = false;
                        }
                    }
                }
            }
            // Only an outstanding candidate entry can go stale: delayed
            // (still in the delayed heap), blocked or parked jobs have
            // none, and counting them would inflate the trigger.
            None if had_candidate_entry => self.stale_candidates += 1,
            None => {}
        }
    }

    /// Cancels a job that has not been granted yet. Granted jobs are
    /// cancelled through their permit completion instead.
    pub(crate) fn cancel(&mut self, job: JobId, now: Instant) {
        self.remove_waiting(job, now);
        // A cancel-only churn must not leave a bloated delayed or blocked
        // heap behind.
        self.compact_delayed_if_needed();
        self.compact_blocked_if_needed();
    }

    fn remove_coalesce_entry(&mut self, job: JobId, key: Option<InternalCoalesceKey>) {
        if let Some(key) = key {
            if self.coalesce.get(&key) == Some(&job) {
                self.coalesce.remove(&key);
            }
        }
    }

    /// Pushes an unlaned job into the candidate heap and schedules its
    /// next aging deadline.
    fn push_job_candidate(&mut self, job_id: JobId, now: Instant) {
        let Some(job) = self.jobs.get(&job_id) else { return };
        let effective = effective_priority(job, &self.aging, now);
        let sequence = job.sequence;
        let base = job.meta.priority.get();
        let ready_at = job.ready_at;
        let job_struct = self.jobs.get_mut(&job_id).expect("job exists");
        job_struct.in_candidate_heap = true;
        job_struct.candidate_effective = effective;
        self.candidates.push(CandidateKey {
            effective,
            sequence,
            reference: CandidateRef::Job(job_id),
        });
        self.schedule_aging(CandidateRef::Job(job_id), effective, base, ready_at);
    }

    /// Schedules the moment the candidate's effective priority rises above
    /// `keyed_effective` (one aging quantum later), unless it is already at
    /// the highest level.
    fn schedule_aging(
        &mut self,
        reference: CandidateRef,
        keyed_effective: u8,
        base: u8,
        ready_at: Instant,
    ) {
        if keyed_effective >= OutboundPriority::HIGHEST.get() {
            return;
        }
        let target = u64::from(keyed_effective) + 1;
        let base = u64::from(base);
        if target <= base {
            return; // defensive: effective can never drop below base
        }
        // Checked u128 arithmetic shared with `effective_priority`:
        // a quantum (or step multiple) that is not representable as a
        // delay, or whose wake-up instant overflows `Instant`, simply
        // schedules no wake-up instead of wrapping to a premature
        // promotion. Such quanta are centuries-scale; ordinary policies
        // are unaffected.
        let Some(delay) = aging_delay(target - base, self.aging.quantum) else {
            return;
        };
        let Some(at) = ready_at.checked_add(delay) else {
            return;
        };
        self.aging_events.push(Reverse(AgingEvent { at, reference }));
    }

    /// Re-keys candidates whose aging deadline has passed, so that the
    /// candidate heap stays ordered without recomputing every job on every
    /// tick.
    fn promote_aging(&mut self, now: Instant) {
        while let Some(top) = self.aging_events.peek() {
            if top.0.at > now {
                break;
            }
            let AgingEvent { reference, .. } = self.aging_events.pop().unwrap().0;
            match reference {
                CandidateRef::Job(job_id) => {
                    let Some(job) = self.jobs.get(&job_id) else { continue };
                    if !job.in_candidate_heap {
                        continue; // granted, blocked or parked; its wake-up
                                  // is managed by its current structure
                    }
                    let effective = effective_priority(job, &self.aging, now);
                    if effective <= job.candidate_effective {
                        continue; // the event fired early (timing slop)
                    }
                    let sequence = job.sequence;
                    let base = job.meta.priority.get();
                    let ready_at = job.ready_at;
                    let job_struct = self.jobs.get_mut(&job_id).expect("job exists");
                    job_struct.candidate_effective = effective;
                    self.candidates.push(CandidateKey {
                        effective,
                        sequence,
                        reference: CandidateRef::Job(job_id),
                    });
                    self.schedule_aging(reference, effective, base, ready_at);
                }
                CandidateRef::Lane(lane) => {
                    let Some(lane_state) = self.lanes.get_mut(&lane) else { continue };
                    if !lane_state.in_candidate_heap {
                        continue;
                    }
                    let Some(&(_, job_id)) = lane_state.pending.first() else { continue };
                    let Some(job) = self.jobs.get(&job_id) else { continue };
                    if job.not_before.is_some_and(|not_before| not_before > now) {
                        continue;
                    }
                    let effective = effective_priority(job, &self.aging, now);
                    if effective <= lane_state.candidate_effective {
                        // The head changed or the event fired early: re-arm
                        // the event for the current head's maturity so that
                        // its aging is never lost.
                        self.schedule_aging(
                            reference,
                            effective,
                            job.meta.priority.get(),
                            job.ready_at,
                        );
                        continue;
                    }
                    lane_state.candidate_effective = effective;
                    self.candidates.push(CandidateKey {
                        effective,
                        sequence: job.sequence,
                        reference: CandidateRef::Lane(lane),
                    });
                    self.schedule_aging(
                        reference,
                        effective,
                        job.meta.priority.get(),
                        job.ready_at,
                    );
                }
            }
        }
    }

    /// Pushes the head of a free ordering lane into the candidate heap,
    /// unless it is already represented, delayed, or the lane is in flight.
    /// Stale heads are drained first; a lane left without pending jobs is
    /// removed.
    /// Hunt H12: a reservation owned by this lane may outlive the
    /// lane incarnation that acquired it (owner head granted and
    /// completed with no successor; the FWD entry stays until
    /// expiry). When a later job is the lane's first live pending
    /// head — possibly a delayed reuse of the lane key — it must
    /// become the reservation carrier via its backlink, otherwise
    /// cancelling it could never release a hold its lane still
    /// owns. Only a missing backlink is restored; a head already
    /// carrying a (different) window is left untouched.
    fn restore_lane_head_carrier(&mut self, lane: OutboundLaneKey) {
        let head_id = self.lanes.get(&lane).and_then(|state| {
            state.pending.iter().find_map(|&(_, id)| self.jobs.get(&id).map(|_| id))
        });
        let Some(head_id) = head_id else { return };
        if self.jobs.get(&head_id).is_none_or(|job| job.reservation_owner.is_some()) {
            return;
        }
        let owned_window = self.reservations.iter().find_map(|(window, reservation)| {
            (reservation.owner == Some(CandidateRef::Lane(lane))).then(|| window.clone())
        });
        if let Some(window) = owned_window {
            if let Some(job) = self.jobs.get_mut(&head_id) {
                job.reservation_owner = Some(window);
            }
        }
    }

    fn push_lane_head_candidate(&mut self, lane: OutboundLaneKey, now: Instant) {
        let (head_id, delayed, already_queued) = {
            let Some(lane_state) = self.lanes.get_mut(&lane) else { return };
            if !lane_state.has_capacity() {
                return;
            }
            if lane_state.in_blocked_heap {
                // The lane is already represented by a blocked-heap node;
                // pushing a candidate entry too would duplicate the lane
                // and double-account its cancellation. The blocked node
                // wakes the current head when it surfaces.
                return;
            }
            while let Some(&(_, job_id)) = lane_state.pending.first() {
                if self.jobs.contains_key(&job_id) {
                    break;
                }
                lane_state.pending.pop_first();
                lane_state.stale -= 1;
            }
            match lane_state.pending.first() {
                Some(&(_, job_id)) => {
                    let delayed = self
                        .jobs
                        .get(&job_id)
                        .is_some_and(|job| job.not_before.is_some_and(|nb| nb > now));
                    (Some(job_id), delayed, lane_state.in_candidate_heap)
                }
                None => (None, false, lane_state.in_candidate_heap),
            }
        };
        let Some(job_id) = head_id else {
            // No live pending head: remove the lane only when genuinely
            // idle. A bounded lane may still hold active permits whose
            // count must survive until their completions arrive (#346);
            // removing it would forget the bound and reset FIFO order.
            if self.lanes.get(&lane).is_some_and(LaneState::is_idle) {
                self.lanes.remove(&lane);
            }
            return;
        };
        self.restore_lane_head_carrier(lane);
        if delayed || already_queued {
            return; // delayed head (promotion will push) or already queued
        }
        let Some(job) = self.jobs.get(&job_id) else {
            if self.lanes.get(&lane).is_some_and(LaneState::is_idle) {
                self.lanes.remove(&lane);
            }
            return;
        };
        let effective = effective_priority(job, &self.aging, now);
        let sequence = job.sequence;
        let base = job.meta.priority.get();
        let ready_at = job.ready_at;
        let lane_state = self.lanes.get_mut(&lane).expect("lane exists");
        lane_state.in_candidate_heap = true;
        lane_state.candidate_effective = effective;
        self.candidates.push(CandidateKey {
            effective,
            sequence,
            reference: CandidateRef::Lane(lane),
        });
        self.schedule_aging(CandidateRef::Lane(lane), effective, base, ready_at);
    }

    fn insert_lane_pending(
        &mut self,
        lane: OutboundLaneKey,
        job: JobId,
        inherited_order: Option<u64>,
        mode: OutboundLaneMode,
    ) -> u64 {
        let lane_state = self.lanes.entry(lane).or_insert_with(|| LaneState {
            pending: BTreeSet::new(),
            mode,
            in_flight: None,
            in_flight_count: 0,
            next_order: 0,
            stale: 0,
            in_candidate_heap: false,
            in_blocked_heap: false,
            blocked_generation: 0,
            candidate_effective: 0,
        });
        debug_assert_eq!(lane_state.mode, mode, "a lane cannot change ordering mode");
        let order = match inherited_order {
            Some(order) => order,
            None => {
                // The per-lane counter wraps after 2^64 enqueues; rebase
                // the pending window densely to 0..len so that numeric key
                // order stays equal to FIFO order across the wrap. The
                // dense form cannot overflow (unlike a window shift by the
                // head order, which wraps when the head order is 0).
                if lane_state.next_order == 0 && !lane_state.pending.is_empty() {
                    let mut rebuilt = BTreeSet::new();
                    for (new_order, &(_, job_id)) in lane_state.pending.iter().enumerate() {
                        let new_order = new_order as u64;
                        rebuilt.insert((new_order, job_id));
                        if let Some(job_struct) = self.jobs.get_mut(&job_id) {
                            job_struct.lane_order = Some(new_order);
                        }
                    }
                    lane_state.pending = rebuilt;
                    lane_state.next_order = lane_state.pending.len() as u64;
                }
                let order = lane_state.next_order;
                lane_state.next_order = lane_state.next_order.wrapping_add(1);
                order
            }
        };
        lane_state.pending.insert((order, job));
        order
    }

    fn promote_delayed(&mut self, now: Instant) {
        while let Some(top) = self.delayed.peek() {
            if top.0.not_before > now {
                break;
            }
            let DelayedJob { job, .. } = self.delayed.pop().unwrap().0;
            let Some(meta) = self.jobs.get(&job).map(|job| job.meta.clone()) else {
                self.stale_delayed -= 1; // cancelled or superseded while delayed
                continue;
            };
            let job_struct = self.jobs.get_mut(&job).expect("job exists");
            job_struct.ready_at = now;
            job_struct.not_before = None;
            match meta.lane {
                Some(lane) => self.push_lane_head_candidate(lane, now),
                None => self.push_job_candidate(job, now),
            }
        }
    }

    /// Re-arms only the owner of a reservation affected by a refund. The
    /// reservation and its parked FIFO remain intact, so newer consumers
    /// cannot overtake a heavy owner merely because one debit disappeared.
    fn rearm_reservation_owner(&mut self, window: &WindowRef, now: Instant) {
        let Some(owner) = self.reservations.get(window).and_then(|reservation| reservation.owner)
        else {
            return;
        };
        match owner {
            CandidateRef::Job(job_id) => {
                let rearm = self.jobs.get_mut(&job_id).is_some_and(|job| {
                    if job.in_blocked_heap {
                        job.in_blocked_heap = false;
                        true
                    } else {
                        false
                    }
                });
                if rearm {
                    self.stale_blocked += 1;
                    self.push_job_candidate(job_id, now);
                }
            }
            CandidateRef::Lane(lane) => {
                let rearm = self.lanes.get_mut(&lane).is_some_and(|lane_state| {
                    if lane_state.in_blocked_heap {
                        lane_state.in_blocked_heap = false;
                        lane_state.blocked_generation =
                            lane_state.blocked_generation.wrapping_add(1);
                        true
                    } else {
                        false
                    }
                });
                if rearm {
                    self.stale_blocked += 1;
                    self.push_lane_head_candidate(lane, now);
                }
            }
        }
    }

    /// Recomputes a refunded window's reservation deadline when its
    /// owner is gone (`owner == None` or the owner candidate no longer
    /// exists): the hold's deadline was derived from the refunded debit,
    /// so it must be recomputed from the first live parked candidate
    /// instead of stranding the queue until the original expiry
    /// (audit B3R-08 residual on the canonical scheduler). Live owners
    /// keep the rearm-only behaviour of [`Self::rearm_reservation_owner`].
    fn recompute_ownerless_reservation_after_refund(&mut self, window: &WindowRef, now: Instant) {
        let owner_gone = match self.reservations.get(window) {
            Some(reservation) => match reservation.owner {
                None => true,
                Some(reference) => !reference_alive(reference, &self.jobs, &self.lanes),
            },
            None => return,
        };
        if !owner_gone {
            return;
        }
        // Drop dead parked fronts, mirroring `promote_reservations`.
        let head_ref = {
            let Some(reservation) = self.reservations.get_mut(window) else { return };
            while let Some(&reference) = reservation.queue.front() {
                if reference_alive(reference, &self.jobs, &self.lanes) {
                    break;
                }
                reservation.queue.pop_front();
                reservation.stale = reservation.stale.saturating_sub(1);
            }
            reservation.queue.front().copied()
        };
        let Some(head_ref) = head_ref else {
            self.reservations.remove(window);
            return;
        };
        let Some(weight) = reference_weight(head_ref, &self.jobs, &self.lanes) else {
            return;
        };
        // An absent window set was just removed as idle by the refund
        // path in `complete` — that means unconstrained, i.e. `now`.
        let until = match window {
            WindowRef::Global => self.global_windows.earliest_for(now, weight),
            WindowRef::ClassGlobal(class) => self
                .class_global_windows
                .get(class)
                .map_or(Some(now), |set| set.earliest_for(now, weight)),
            WindowRef::Chat(chat) => self
                .chat_window_sets
                .get(chat)
                .map_or(Some(now), |set| set.earliest_for(now, weight)),
            WindowRef::ClassChat(chat, class) => self
                .class_chat_window_sets
                .get(&(chat.clone(), *class))
                .map_or(Some(now), |set| set.earliest_for(now, weight)),
        };
        let mut assigned_owner = false;
        if let (Some(until), Some(reservation)) = (until, self.reservations.get_mut(window)) {
            reservation.until = until.max(now);
            reservation.owner = Some(head_ref);
            // Hunt H9: the successor becomes owner and leaves the
            // queue (owner is never also queued, mirroring the
            // grant-pass model), so cancelling it cannot self-wake
            // via release_reservation's queue iteration.
            let popped = reservation.queue.pop_front();
            debug_assert_eq!(popped, Some(head_ref));
            assigned_owner = true;
        }
        // Keep the owner back-pointer consistent with the forward
        // pointer (mirroring the grant-pass assignment): without it,
        // cancelling the successor before the next grant pass would
        // not release the hold via `remove_waiting`, stranding a
        // phantom reservation with a dead owner. Gated on the forward
        // assignment above so the pointers never diverge in the
        // never-fits corner (`earliest_for` is None).
        if !assigned_owner {
            return;
        }
        let head_job = match head_ref {
            CandidateRef::Job(job_id) => Some(job_id),
            CandidateRef::Lane(lane) => self.lanes.get(&lane).and_then(|state| {
                state
                    .pending
                    .iter()
                    .find_map(|&(_, job)| self.jobs.contains_key(&job).then_some(job))
            }),
        };
        if let Some(job_id) = head_job {
            if let Some(job) = self.jobs.get_mut(&job_id) {
                job.reservation_owner = Some(window.clone());
                job.parked_in = None;
            }
        }
        self.push_reference(head_ref, now);
    }

    /// Rebuilds the blocked heap when stale entries dominate, so that a
    /// hot latest-wins slot cannot grow the heap without bound while a
    /// long penalty or window keeps the slot blocked.
    fn compact_blocked_if_needed(&mut self) {
        if self.stale_blocked == 0 || self.stale_blocked * 2 < self.blocked.len() {
            return;
        }
        self.blocked = self
            .blocked
            .drain()
            .filter(|entry| blocked_node_alive(entry.0, &self.jobs, &self.lanes))
            .collect();
        self.stale_blocked = 0;
    }

    /// Whether a blocked node is still live: a job node dies with its job;
    /// a lane node dies when the lane has no live pending job or when its
    /// generation no longer matches the lane's current blocked node.
    fn blocked_node_alive(&self, node: BlockedJob) -> bool {
        blocked_node_alive(node, &self.jobs, &self.lanes)
    }

    /// Wakes candidates whose blocked deadline has passed and re-inserts
    /// them (re-validating the reference: a lane entry wakes its current
    /// head, a dead job is skipped).
    fn promote_blocked(&mut self, now: Instant) {
        while let Some(top) = self.blocked.peek() {
            if top.0.permanent || top.0.until > now {
                break;
            }
            let BlockedJob { reference, generation, .. } = self.blocked.pop().unwrap().0;
            match reference {
                CandidateRef::Job(job_id) => {
                    // A dead reference was already counted in
                    // `stale_blocked` when its job died; drop it here.
                    if !self.jobs.contains_key(&job_id) {
                        self.stale_blocked = self.stale_blocked.saturating_sub(1);
                        continue;
                    }
                    let Some(job) = self.jobs.get(&job_id) else { continue };
                    if job.not_before.is_some() {
                        continue; // re-delayed somehow; the heap will wake it
                    }
                    if !job.in_blocked_heap {
                        // A refund may have re-armed this owner while its old
                        // deadline was still in the heap.
                        self.stale_blocked = self.stale_blocked.saturating_sub(1);
                        continue;
                    }
                    self.jobs.get_mut(&job_id).expect("job exists").in_blocked_heap = false;
                    self.push_job_candidate(job_id, now);
                }
                CandidateRef::Lane(lane) => {
                    let Some(lane_state) = self.lanes.get_mut(&lane) else {
                        self.stale_blocked = self.stale_blocked.saturating_sub(1);
                        continue;
                    };
                    if generation != lane_state.blocked_generation {
                        // A stale node (replaced by a fresh wake node): it
                        // was accounted when it was superseded and must
                        // never touch the lane's current blocked state.
                        self.stale_blocked = self.stale_blocked.saturating_sub(1);
                        continue;
                    }
                    if !lane_state.in_blocked_heap {
                        // A refund re-armed the current lane head while this
                        // old deadline was still waiting in the heap.
                        self.stale_blocked = self.stale_blocked.saturating_sub(1);
                        continue;
                    }
                    if !lane_state.pending.iter().any(|&(_, id)| self.jobs.contains_key(&id)) {
                        // The current node of a lane with no live pending
                        // job left: accounted when the last job died. The
                        // lane flag is cleared defensively so the state is
                        // self-healing even on unexpected paths.
                        lane_state.in_blocked_heap = false;
                        self.stale_blocked = self.stale_blocked.saturating_sub(1);
                        continue;
                    }
                    lane_state.in_blocked_heap = false;
                    self.push_lane_head_candidate(lane, now);
                }
            }
        }
    }

    /// Releases expired window reservations: exactly the head of each
    /// parked queue is re-inserted per tick (the hold is re-armed when it
    /// is granted or blocked again), so a rate-limited drain stays linear
    /// instead of re-pushing the whole queue on every tick.
    /// Promotes the head of each expired reservation queue into the
    /// candidate heap and returns each promoted window, reference and job
    /// identity for this pass. The caller keeps the promoted head at the
    /// front of its queue if it is re-parked by a Reserved verdict in
    /// the same pass (#373 succession); pass-local state cannot leak
    /// into later ticks or match unrelated candidates of the same lane.
    fn promote_reservations(&mut self, now: Instant) -> Vec<(WindowRef, CandidateRef, JobId)> {
        let mut promoted = Vec::new();
        let expired: Vec<WindowRef> = self
            .reservations
            .iter()
            .filter(|(_, reservation)| reservation.until <= now)
            .map(|(window, _)| window.clone())
            .collect();
        for window in expired {
            let mut remove = false;
            let (head, expired_owner) = {
                let Some(reservation) = self.reservations.get_mut(&window) else { continue };
                // drop parked references that no longer point at a live
                // job; a lane reference stays valid as long as the lane
                // has a live head (the wake-up below uses the current one)
                while let Some(&reference) = reservation.queue.front() {
                    if reference_alive(reference, &self.jobs, &self.lanes) {
                        break;
                    }
                    reservation.queue.pop_front();
                    reservation.stale = reservation.stale.saturating_sub(1);
                }
                let popped = match reservation.queue.pop_front() {
                    Some(reference) => {
                        if let CandidateRef::Job(job_id) = reference {
                            if let Some(job) = self.jobs.get_mut(&job_id) {
                                job.parked_in = None;
                            }
                        }
                        Some(reference)
                    }
                    None => {
                        remove = true;
                        None
                    }
                };
                (popped, reservation.owner)
            };
            if remove {
                self.reservations.remove(&window);
                // Hunt invariant (wide-alphabet driver): dropping the
                // forward reservation must clear the owner's backlink.
                // Otherwise the dangling backlink outlives the FWD
                // entry and diverges as soon as another candidate
                // legitimately becomes the window's owner.
                let owner_job = match expired_owner {
                    Some(CandidateRef::Job(id)) => Some(id),
                    Some(CandidateRef::Lane(lane)) => self.lanes.get(&lane).and_then(|state| {
                        state
                            .pending
                            .iter()
                            .find_map(|&(_, id)| self.jobs.contains_key(&id).then_some(id))
                    }),
                    None => None,
                };
                if let Some(job_id) = owner_job {
                    if let Some(job) = self.jobs.get_mut(&job_id) {
                        if job.reservation_owner.as_ref() == Some(&window) {
                            job.reservation_owner = None;
                        }
                    }
                }
            } else if let Some(reference) = head {
                let job = match reference {
                    CandidateRef::Job(job) => Some(job),
                    CandidateRef::Lane(lane) => self.lanes.get(&lane).and_then(|state| {
                        state
                            .pending
                            .iter()
                            .find_map(|&(_, job)| self.jobs.contains_key(&job).then_some(job))
                    }),
                };
                if let Some(job) = job {
                    promoted.push((window, reference, job));
                }
                self.push_reference(reference, now);
            }
        }
        promoted
    }

    /// Re-inserts a reference into the candidate heap: a lane reference
    /// wakes its current head (a cancelled head falls through to the next
    /// pending job of the lane).
    fn push_reference(&mut self, reference: CandidateRef, now: Instant) {
        match reference {
            CandidateRef::Job(job_id) => self.push_job_candidate(job_id, now),
            CandidateRef::Lane(lane) => self.push_lane_head_candidate(lane, now),
        }
    }

    /// Returns every ordinary and class-specific window applicable to a
    /// candidate. Keeping this list in one place prevents class windows from
    /// being accidentally skipped by reservations or re-arming.
    fn applicable_windows(&self, candidate: &Candidate) -> Vec<WindowRef> {
        let Some(job) = self.jobs.get(&candidate.job) else { return vec![WindowRef::Global] };
        let class = job.meta.class;
        match &candidate.scope {
            OutboundScope::Global | OutboundScope::Resource(_) => {
                vec![WindowRef::Global, WindowRef::ClassGlobal(class)]
            }
            OutboundScope::Chat(chat) | OutboundScope::ResourceInChat { chat, .. } => vec![
                WindowRef::Global,
                WindowRef::ClassGlobal(class),
                WindowRef::Chat(chat.clone()),
                WindowRef::ClassChat(chat.clone(), class),
            ],
        }
    }

    /// After a grant consumed a window, extends the window's hold (if any)
    /// to the moment the next parked candidate fits, so the parked queue
    /// paces itself through the window instead of being re-pushed.
    fn rearm_reservations(&mut self, windows: &[WindowRef], now: Instant) {
        for window in windows {
            let window = window.clone();
            let until = {
                let Some(reservation) = self.reservations.get(&window) else { continue };
                let Some(&head_ref) = reservation.queue.front() else { continue };
                let Some(weight) = reference_weight(head_ref, &self.jobs, &self.lanes) else {
                    continue; // dead parked candidate; dropped on promotion
                };
                match &window {
                    WindowRef::Global => self.global_windows.earliest_for(now, weight),
                    WindowRef::ClassGlobal(class) => self
                        .class_global_windows
                        .get(class)
                        .and_then(|set| set.earliest_for(now, weight)),
                    WindowRef::Chat(chat) => self
                        .chat_window_sets
                        .get(chat)
                        .and_then(|set| set.earliest_for(now, weight)),
                    WindowRef::ClassChat(chat, class) => self
                        .class_chat_window_sets
                        .get(&(chat.clone(), *class))
                        .and_then(|set| set.earliest_for(now, weight)),
                }
            };
            let Some(until) = until else { continue };
            if let Some(reservation) = self.reservations.get_mut(&window) {
                reservation.until = until.max(now);
            }
        }
    }

    /// Rebuilds the delayed heap when stale entries dominate, so that a hot
    /// latest-wins key cannot grow the heap without bound.
    fn compact_delayed_if_needed(&mut self) {
        if self.stale_delayed == 0 || self.stale_delayed * 2 <= self.delayed.len() {
            return;
        }
        self.delayed =
            self.delayed.drain().filter(|node| self.jobs.contains_key(&node.0.job)).collect();
        self.stale_delayed = 0;
    }

    /// Whether a candidate-heap key is still the current key for its
    /// reference: the job/lane exists, the entry is the represented one,
    /// and its effective priority/sequence match the freshest keyed
    /// state. Distinct from mere reference liveness used for retention
    /// during compaction (#341).
    #[cfg(test)]
    fn candidate_key_is_current(&self, key: &CandidateKey) -> bool {
        match key.reference {
            CandidateRef::Job(job_id) => self.jobs.get(&job_id).is_some_and(|job| {
                job.in_candidate_heap
                    && key.effective >= job.candidate_effective
                    && job.sequence == key.sequence
            }),
            CandidateRef::Lane(lane) => self.lanes.get(&lane).is_some_and(|state| {
                state.in_candidate_heap
                    && key.effective >= state.candidate_effective
                    && state
                        .pending
                        .iter()
                        .find_map(|&(_, id)| self.jobs.get(&id))
                        .is_some_and(|head| head.sequence == key.sequence)
            }),
        }
    }

    /// Rebuilds the candidate heap when stale entries dominate.
    /// Retention stays liveness-based (preserving heap ordering and
    /// never discarding the only entry for a live reference); obsolete
    /// keys of live references are retained and re-keyed lazily at pop.
    /// The trigger counter resets to zero afterwards: retained obsolete
    /// keys are deliberately not recounted, because an exact recount
    /// could keep `stale * 2 > len` true forever when most retained
    /// keys are obsolete-but-live, defeating compaction amortization
    /// (every enqueue would rebuild the whole heap).
    fn compact_candidate_heap_if_needed(&mut self) {
        if self.stale_candidates == 0 || self.stale_candidates * 2 <= self.candidates.len() {
            return;
        }
        let mut live = BinaryHeap::new();
        for key in self.candidates.drain() {
            let alive = match key.reference {
                CandidateRef::Job(job_id) => self.jobs.contains_key(&job_id),
                CandidateRef::Lane(lane) => self.lanes.get(&lane).is_some_and(|state| {
                    state.pending.iter().any(|&(_, id)| self.jobs.contains_key(&id))
                }),
            };
            if alive {
                live.push(key);
            }
        }
        self.stale_candidates = 0;
        self.candidates = live;
    }

    /// Rebuilds the lane pending sets when stale entries dominate, so that
    /// churn behind a live lane head cannot grow them without bound.
    fn compact_lanes_if_needed(&mut self) {
        for lane_state in self.lanes.values_mut() {
            if lane_state.stale * 2 > lane_state.pending.len() {
                lane_state.pending.retain(|&(_, id)| self.jobs.contains_key(&id));
                lane_state.stale = 0;
            }
        }
    }

    /// Drops an owner reservation when the candidate is blocked by a
    /// different window (or forever). A job owns at most one reservation, so
    /// the old parked FIFO must be released before a new owner is assigned.
    fn release_previous_reservation_if_changed(
        &mut self,
        candidate: &Candidate,
        next_window: Option<&WindowRef>,
        now: Instant,
    ) {
        let reference = self.reference_of(candidate);
        let previous_window =
            self.jobs.get(&candidate.job).and_then(|job| job.reservation_owner.clone());
        if previous_window.as_ref() == next_window {
            return;
        }
        let Some(previous_window) = previous_window else { return };
        self.release_reservation(&previous_window, reference, now);
        if let Some(job) = self.jobs.get_mut(&candidate.job) {
            if job.reservation_owner.as_ref() == Some(&previous_window) {
                job.reservation_owner = None;
            }
        }
    }

    /// Adds the candidate to the blocked heap and marks its current job or
    /// lane node as live. `BLOCKED_FOREVER_DELAY` is used for zero-capacity
    /// windows and is ignored by `next_deadline`.
    fn block_candidate(&mut self, candidate: &Candidate, until: Instant, permanent: bool) {
        let generation = if let Some(job) = self.jobs.get(&candidate.job) {
            if let Some(lane) = job.meta.lane {
                let lane_state = self.lanes.get_mut(&lane).expect("lane exists");
                lane_state.in_blocked_heap = true;
                lane_state.blocked_generation = lane_state.blocked_generation.wrapping_add(1);
                lane_state.blocked_generation
            } else {
                self.jobs.get_mut(&candidate.job).expect("job exists").in_blocked_heap = true;
                0
            }
        } else {
            0
        };
        self.blocked.push(Reverse(BlockedJob {
            until,
            permanent,
            generation,
            reference: self.reference_of(candidate),
        }));
    }

    /// Grants every job that can be admitted at `now`.
    ///
    /// Arbitration is event-driven: candidates are popped from the
    /// persistent heap one at a time and either granted, parked in the
    /// blocked deadline heap (failed admission), or parked in a reserved
    /// window's queue (the window is held back for an older candidate).
    /// No full collect+sort pass happens per tick, so a rate-limited
    /// gradual drain stays near O(N log N) overall.
    pub(crate) fn grant_ready(&mut self, now: Instant) -> Vec<Grant> {
        self.promote_aging(now);
        self.promote_delayed(now);
        self.promote_blocked(now);
        let promoted = self.promote_reservations(now);
        self.compact_lanes_if_needed();

        let mut grants = Vec::new();
        while let Some(candidate) = self.pop_candidate(now) {
            match self.admission(&candidate, now) {
                Admission::Pass => {
                    // Rearm AFTER the grant consumed the window: the
                    // parked candidate's deadline must be computed against
                    // the fresh debit, otherwise the reservation hold
                    // expires early and lighter/newer traffic can overtake
                    // the blocked heavy candidate.
                    // Capture the applicable window identity BEFORE
                    // granting: `grant` removes the job, so a lookup
                    // afterwards can no longer tell which per-chat or
                    // class-specific windows applied (#343). The rearm
                    // deadlines themselves are computed after the debit.
                    let windows = self.applicable_windows(&candidate);
                    let job = candidate.job;
                    let correlation_id = self.jobs.get(&job).and_then(|job| job.correlation_id);
                    self.grant(candidate, now);
                    self.rearm_reservations(&windows, now);
                    grants.push(Grant { job, correlation_id });
                }
                Admission::Blocked { until, reserve } => {
                    self.release_previous_reservation_if_changed(&candidate, reserve.as_ref(), now);
                    let reference = self.reference_of(&candidate);
                    if let Some(window) = reserve {
                        let reservation =
                            self.reservations.entry(window.clone()).or_insert_with(|| {
                                Reservation { owner: None, until, queue: VecDeque::new(), stale: 0 }
                            });
                        if until > reservation.until || reservation.owner.is_none() {
                            let previous_owner = reservation.owner;
                            reservation.until = until;
                            reservation.owner = Some(reference);
                            if let Some(job) = self.jobs.get_mut(&candidate.job) {
                                job.reservation_owner = Some(window.clone());
                            }
                            // Hunt H7: a displaced previous owner's
                            // backlink must not keep pointing at this
                            // window (FWD/BACK divergence).
                            if let Some(previous) = previous_owner {
                                if previous != reference {
                                    let previous_job = match previous {
                                        CandidateRef::Job(id) => Some(id),
                                        CandidateRef::Lane(lane) => {
                                            self.lanes.get(&lane).and_then(|state| {
                                                state.pending.iter().find_map(|&(_, job)| {
                                                    self.jobs.contains_key(&job).then_some(job)
                                                })
                                            })
                                        }
                                    };
                                    if let Some(job_id) = previous_job {
                                        if job_id != candidate.job {
                                            if let Some(job) = self.jobs.get_mut(&job_id) {
                                                if job.reservation_owner.as_ref() == Some(&window) {
                                                    job.reservation_owner = None;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else if reservation.owner == Some(reference) {
                            // Already the owner (e.g. lane successor whose
                            // reservation kept an equal `until`): restore
                            // the back-pointer the grant path may not have
                            // transferred (hunt H1, belt-and-braces).
                            if let Some(job) = self.jobs.get_mut(&candidate.job) {
                                if job.reservation_owner.as_ref() != Some(&window) {
                                    job.reservation_owner = Some(window.clone());
                                }
                            }
                        }
                    }
                    self.block_candidate(&candidate, until, false);
                }
                Admission::BlockedForever => {
                    self.release_previous_reservation_if_changed(&candidate, None, now);
                    self.block_candidate(&candidate, now + BLOCKED_FOREVER_DELAY, true);
                }
                Admission::Reserved => {
                    let window = self.reservation_window(&candidate, now);
                    let reference = self.reference_of(&candidate);
                    let was_promoted = promoted.iter().any(|(w, r, job)| {
                        *w == window && *r == reference && *job == candidate.job
                    });
                    if let Some(reservation) = self.reservations.get_mut(&window) {
                        if was_promoted {
                            // Keep the promoted job's FIFO position among
                            // equals without jumping ahead of a strictly
                            // higher-priority parked head.
                            let priority =
                                effective_priority(&self.jobs[&candidate.job], &self.aging, now);
                            let index = reservation.queue.iter().position(|&queued| {
                                let job = match queued {
                                    CandidateRef::Job(id) => self.jobs.get(&id),
                                    CandidateRef::Lane(lane) => {
                                        self.lanes.get(&lane).and_then(|state| {
                                            state
                                                .pending
                                                .iter()
                                                .find_map(|&(_, id)| self.jobs.get(&id))
                                        })
                                    }
                                };
                                job.is_some_and(|job| {
                                    effective_priority(job, &self.aging, now) <= priority
                                })
                            });
                            reservation
                                .queue
                                .insert(index.unwrap_or(reservation.queue.len()), reference);
                        } else if !reservation.queue.contains(&reference) {
                            // Hunt H2: enqueueing to an already-parked lane
                            // re-pushes its candidate; never duplicate a
                            // reference in the queue (Lane refs have no
                            // parked_in backlink to dedup against).
                            reservation.queue.push_back(reference);
                        }
                        if let CandidateRef::Job(job_id) = reference {
                            if let Some(job) = self.jobs.get_mut(&job_id) {
                                job.parked_in = Some(window);
                            }
                        }
                    } else {
                        // Defensive: no reservation found, keep the
                        // candidate alive by re-inserting it.
                        self.push_candidate(candidate, now);
                    }
                }
            }
        }
        self.prune_expired_penalties(now);
        self.prune_idle_chat_windows(now);
        self.compact_reservations_if_needed();
        grants
    }

    /// Rebuilds parked queues whose dead entries dominate, so that a hot
    /// latest-wins slot cannot grow a reservation queue without bound
    /// while the hold stays active.
    fn compact_reservations_if_needed(&mut self) {
        for reservation in self.reservations.values_mut() {
            if reservation.stale == 0 || reservation.stale * 2 < reservation.queue.len() {
                continue;
            }
            reservation
                .queue
                .retain(|&reference| reference_alive(reference, &self.jobs, &self.lanes));
            reservation.stale = 0;
        }
    }

    /// Pops the best live candidate from the persistent heap, re-keying
    /// entries whose effective priority grew or whose lane head changed.
    fn pop_candidate(&mut self, now: Instant) -> Option<Candidate> {
        loop {
            let key = self.candidates.pop()?;
            match key.reference {
                CandidateRef::Job(job_id) => {
                    let (weight, scope) = {
                        let Some(job) = self.jobs.get(&job_id) else {
                            self.stale_candidates += 1;
                            continue;
                        };
                        if key.effective < job.candidate_effective {
                            // a fresher entry (re-keyed by an aging event)
                            // exists; this one is stale
                            self.stale_candidates += 1;
                            continue;
                        }
                        (job.meta.weight, job.meta.scope.clone())
                    };
                    self.jobs.get_mut(&job_id).expect("job exists").in_candidate_heap = false;
                    return Some(Candidate { job: job_id, weight, scope });
                }
                CandidateRef::Lane(lane) => {
                    let outcome = {
                        let Some(lane_state) = self.lanes.get_mut(&lane) else {
                            self.stale_candidates += 1;
                            continue;
                        };
                        if key.effective < lane_state.candidate_effective {
                            // a fresher lane entry exists
                            self.stale_candidates += 1;
                            continue;
                        }
                        lane_state.in_candidate_heap = false;
                        if !lane_state.has_capacity() {
                            continue;
                        }
                        while let Some(&(_, job_id)) = lane_state.pending.first() {
                            if self.jobs.contains_key(&job_id) {
                                break;
                            }
                            lane_state.pending.pop_first();
                            lane_state.stale -= 1;
                        }
                        match lane_state.pending.first() {
                            Some(&(_, job_id)) => match self.jobs.get(&job_id) {
                                Some(job) if job.not_before.is_none_or(|nb| nb <= now) => {
                                    let effective = effective_priority(job, &self.aging, now);
                                    // Re-key when the key does not match the
                                    // current head: the head may have been
                                    // replaced with a different priority
                                    // (effective) or a different sequence.
                                    let stale_key =
                                        effective != key.effective || job.sequence != key.sequence;
                                    (
                                        Some((job_id, job.meta.weight, job.meta.scope.clone())),
                                        stale_key,
                                    )
                                }
                                _ => (None, false), // dead or delayed head
                            },
                            None => (None, false), // empty lane: removed below
                        }
                    };
                    let Some((job_id, weight, scope)) = outcome.0 else {
                        // no grantable head: drop the lane if it is empty
                        // and free
                        if self.lanes.get(&lane).is_some_and(LaneState::is_idle) {
                            self.lanes.remove(&lane);
                        }
                        continue;
                    };
                    if outcome.1 {
                        // the head changed (replacement or cancellation):
                        // re-key with the fresh effective and sequence
                        self.push_lane_head_candidate(lane, now);
                        continue;
                    }
                    return Some(Candidate { job: job_id, weight, scope });
                }
            }
        }
    }

    /// Re-inserts a candidate into the persistent heap (used by the
    /// defensive reservation path).
    fn push_candidate(&mut self, candidate: Candidate, now: Instant) {
        let Some(job) = self.jobs.get(&candidate.job) else { return };
        match job.meta.lane {
            Some(lane) => self.push_lane_head_candidate(lane, now),
            None => self.push_job_candidate(candidate.job, now),
        }
    }

    /// The heap reference that represents this candidate.
    fn reference_of(&self, candidate: &Candidate) -> CandidateRef {
        self.jobs
            .get(&candidate.job)
            .and_then(|job| job.meta.lane)
            .map(CandidateRef::Lane)
            .unwrap_or(CandidateRef::Job(candidate.job))
    }

    /// The window whose *active* reservation parks this candidate. An
    /// expired-but-retained reservation (its queue is being drained) must
    /// not capture candidates: the `Reserved` verdict was produced by an
    /// active hold, and the candidate joins that hold.
    fn reservation_window(&self, candidate: &Candidate, now: Instant) -> WindowRef {
        // Mirror admission's verdict exactly (#343): the first active
        // reservation that is not this candidate's own. Selecting an
        // owned reservation here would park the owner in its own queue.
        self.applicable_windows(candidate)
            .into_iter()
            .find(|window| {
                self.reservation_active(window.clone(), now)
                    && !self.reservation_owner_is(candidate, window)
            })
            .expect("reserved candidate must have an active non-owned window")
    }

    /// Admission check: penalties, window capacity and reservations. A
    /// candidate that does not fit a window reserves that window so that
    /// lighter traffic cannot starve it; candidates of a reserved window
    /// are parked.
    fn reservation_active(&self, window: WindowRef, now: Instant) -> bool {
        self.reservations.get(&window).is_some_and(|reservation| reservation.until > now)
    }

    fn admission(&mut self, candidate: &Candidate, now: Instant) -> Admission {
        let weight = candidate.weight.get();
        for window in self.applicable_windows(candidate) {
            if self.reservation_active(window.clone(), now)
                && !self.reservation_owner_is(candidate, &window)
            {
                return Admission::Reserved;
            }
        }
        let class =
            self.jobs.get(&candidate.job).map(|job| job.meta.class).expect("candidate job exists");
        let mut until = now;
        let mut reserve = None;

        if self.penalty_active(PenaltyKey::Global, now) {
            until = until.max(self.penalties[&PenaltyKey::Global]);
        }
        if !self.global_windows.can_consume(now, weight) {
            let Some(window_until) = self.global_windows.earliest_for(now, weight) else {
                return Admission::BlockedForever;
            };
            until = until.max(window_until);
            reserve = Some(WindowRef::Global);
        }
        if let Some(windows) = self.class_global_windows.get_mut(&class) {
            if !windows.can_consume(now, weight) {
                let Some(window_until) = windows.earliest_for(now, weight) else {
                    return Admission::BlockedForever;
                };
                until = until.max(window_until);
                if reserve.is_none() {
                    reserve = Some(WindowRef::ClassGlobal(class));
                }
            }
        }
        if let OutboundScope::Resource(resource) | OutboundScope::ResourceInChat { resource, .. } =
            &candidate.scope
        {
            if let Some(&deadline) = self.penalties.get(&PenaltyKey::Resource(resource.clone())) {
                until = until.max(deadline);
            }
        }
        if let Some(chat) = candidate.scope.chat_key() {
            if self.penalty_active(PenaltyKey::Chat(chat.clone()), now) {
                until = until.max(self.penalties[&PenaltyKey::Chat(chat.clone())]);
            }
            let windows = self
                .chat_window_sets
                .entry(chat.clone())
                .or_insert_with(|| WindowSet::new(&self.chat_limits, chat.window_chat_kind()));
            if !windows.can_consume(now, weight) {
                let Some(window_until) = windows.earliest_for(now, weight) else {
                    return Admission::BlockedForever;
                };
                until = until.max(window_until);
                if reserve.is_none() {
                    reserve = Some(WindowRef::Chat(chat.clone()));
                }
            }
            if self.class_limits.chat.iter().any(|limit| limit.class == class) {
                let key = (chat.clone(), class);
                let windows = self
                    .class_chat_window_sets
                    .entry(key)
                    .or_insert_with(|| WindowSet::new_class(&self.class_limits.chat, class));
                if !windows.can_consume(now, weight) {
                    let Some(window_until) = windows.earliest_for(now, weight) else {
                        return Admission::BlockedForever;
                    };
                    until = until.max(window_until);
                    if reserve.is_none() {
                        reserve = Some(WindowRef::ClassChat(chat.clone(), class));
                    }
                }
            }
        }
        if until > now {
            Admission::Blocked { until, reserve }
        } else {
            Admission::Pass
        }
    }

    fn penalty_active(&self, key: PenaltyKey, now: Instant) -> bool {
        self.penalties.get(&key).is_some_and(|&until| now < until)
    }

    fn reservation_owner_is(&self, candidate: &Candidate, window: &WindowRef) -> bool {
        let reference = self.reference_of(candidate);
        self.reservations
            .get(window)
            .is_some_and(|reservation| reservation.owner == Some(reference))
    }

    fn grant(&mut self, candidate: Candidate, now: Instant) {
        let job = self.jobs.remove(&candidate.job).expect("candidate job exists");
        self.remove_coalesce_entry(candidate.job, job.coalesce_key);
        if let Some(lane) = job.meta.lane {
            let lane_state = self.lanes.get_mut(&lane).expect("lane exists");
            let head =
                lane_state.pending.pop_first().expect("the lane head is queued when granted");
            debug_assert_eq!(head.1, candidate.job, "only the lane head is granted");
            if matches!(lane_state.mode, OutboundLaneMode::BoundedOrderedStart(_)) {
                debug_assert!(lane_state.has_capacity(), "bounded lane is at capacity");
            } else {
                debug_assert!(lane_state.in_flight.is_none(), "a lane is admitted only when free");
                lane_state.in_flight = Some(candidate.job);
            }
            lane_state.in_flight_count += 1;
            // Hunt H1: the lane keeps its reservation ownership across
            // head grants (FWD owner stays Lane(lane)); transfer the
            // back-pointer to the successor head job so cancelling or
            // window-changing it releases the hold. Without this the
            // successor's reservation_owner is None and the hold
            // strands until expiry.
            if let Some(owned_window) = &job.reservation_owner {
                // Transfer only while the forward reservation still
                // exists and names this lane as owner. Promotion may
                // already have dropped an expired empty-queue entry
                // (clearing this job's backlink there); transferring a
                // dangling backlink to the successor would diverge
                // from the FWD owner once another candidate takes the
                // window (wide-alphabet invariant driver).
                let fwd_matches = self
                    .reservations
                    .get(owned_window)
                    .is_some_and(|reservation| reservation.owner == Some(CandidateRef::Lane(lane)));
                if fwd_matches {
                    // Resolve the first LIVE pending successor (cancelled
                    // entries drain lazily and must not absorb the transfer).
                    let successor = lane_state
                        .pending
                        .iter()
                        .find_map(|&(_, succ)| self.jobs.contains_key(&succ).then_some(succ));
                    if let Some(successor) = successor {
                        if successor != candidate.job {
                            if let Some(succ) = self.jobs.get_mut(&successor) {
                                succ.reservation_owner = Some(owned_window.clone());
                            }
                        }
                    }
                }
            }
        }
        self.global_windows.consume(now, job.meta.weight.get(), candidate.job);
        if let Some(windows) = self.class_global_windows.get_mut(&job.meta.class) {
            windows.consume(now, job.meta.weight.get(), candidate.job);
        }
        if let Some(chat) = job.meta.scope.chat_key() {
            self.chat_window_sets
                .entry(chat.clone())
                .or_insert_with(|| WindowSet::new(&self.chat_limits, chat.window_chat_kind()))
                .consume(now, job.meta.weight.get(), candidate.job);
            if self.class_limits.chat.iter().any(|limit| limit.class == job.meta.class) {
                self.class_chat_window_sets
                    .entry((chat.clone(), job.meta.class))
                    .or_insert_with(|| {
                        WindowSet::new_class(&self.class_limits.chat, job.meta.class)
                    })
                    .consume(now, job.meta.weight.get(), candidate.job);
            }
        }
        self.in_flight.insert(
            candidate.job,
            InFlight {
                lane: job.meta.lane,
                scope: job.meta.scope,
                class: job.meta.class,
                weight: job.meta.weight.get(),
            },
        );
        if let Some(lane) = job.meta.lane {
            let should_rearm = self.lanes.get(&lane).is_some_and(|state| {
                matches!(state.mode, OutboundLaneMode::BoundedOrderedStart(_))
                    && state.has_capacity()
                    && !state.pending.is_empty()
            });
            if should_rearm {
                self.push_lane_head_candidate(lane, now);
            }
        }
    }

    /// Confirms that an ordered-start job has begun executing. This releases
    /// its lane, but keeps the job in the global in-flight map until completion
    /// so rate accounting and the permit lifecycle remain per-request.
    pub(crate) fn start(&mut self, job: JobId, now: Instant) {
        let Some(lane) = self.in_flight.get(&job).and_then(|in_flight| in_flight.lane) else {
            return;
        };
        let release = self.lanes.get_mut(&lane).is_some_and(|state| {
            if state.mode != OutboundLaneMode::OrderedStart || state.in_flight != Some(job) {
                return false;
            }
            state.in_flight = None;
            state.in_flight_count = 0;
            true
        });
        if !release {
            return;
        }
        let has_pending = self.lanes.get(&lane).is_some_and(|state| !state.pending.is_empty());
        if has_pending {
            self.push_lane_head_candidate(lane, now);
        } else {
            self.lanes.remove(&lane);
        }
    }

    /// Finishes a granted job and releases its lane exactly once (a repeated
    /// completion is a no-op). A `RetryAfter` completion penalizes the
    /// reported scope until `penalty_observed_at + duration`: the deadline
    /// is anchored at the moment the CALLER observed the error (the legacy
    /// worker freezes until the absolute `until` computed at the error
    /// site), so a completion processed late by the actor cannot extend a
    /// freeze — a freeze whose deadline already passed is a no-op.
    pub(crate) fn complete(
        &mut self,
        job: JobId,
        completion: OutboundCompletion,
        now: Instant,
        penalty_observed_at: Instant,
    ) {
        let Some(in_flight) = self.in_flight.remove(&job) else { return };
        let refund = matches!(&completion, OutboundCompletion::NoRequest);
        if let Some(lane) = in_flight.lane {
            let released = self.lanes.get_mut(&lane).is_some_and(|state| {
                if matches!(state.mode, OutboundLaneMode::BoundedOrderedStart(_)) {
                    if state.in_flight_count == 0 {
                        return false;
                    }
                    state.in_flight_count -= 1;
                } else {
                    if state.in_flight != Some(job) {
                        return false;
                    }
                    state.in_flight = None;
                    state.in_flight_count = 0;
                }
                true
            });
            if released {
                let has_pending =
                    self.lanes.get(&lane).is_some_and(|state| !state.pending.is_empty());
                if has_pending {
                    self.push_lane_head_candidate(lane, now);
                } else if self.lanes.get(&lane).is_some_and(LaneState::is_idle) {
                    self.lanes.remove(&lane);
                }
            } else if self.lanes.get(&lane).is_some_and(LaneState::is_idle) {
                // OrderedStart may have released the lane before this
                // completion; no future enqueue needs this empty state.
                self.lanes.remove(&lane);
            }
        }
        if refund {
            let mut refunded_windows = Vec::new();
            if self.global_windows.refund(now, job, in_flight.weight) {
                refunded_windows.push(WindowRef::Global);
            }
            if self
                .class_global_windows
                .get_mut(&in_flight.class)
                .is_some_and(|windows| windows.refund(now, job, in_flight.weight))
            {
                refunded_windows.push(WindowRef::ClassGlobal(in_flight.class));
            }
            if let Some(chat) = in_flight.scope.chat_key() {
                let remove_chat_window =
                    self.chat_window_sets.get_mut(chat).is_some_and(|windows| {
                        let refunded = windows.refund(now, job, in_flight.weight);
                        if refunded {
                            refunded_windows.push(WindowRef::Chat(chat.clone()));
                        }
                        windows.is_idle(now)
                    });
                if remove_chat_window {
                    self.chat_window_sets.remove(chat);
                }
                let remove_class_chat_window = self
                    .class_chat_window_sets
                    .get_mut(&(chat.clone(), in_flight.class))
                    .is_some_and(|windows| {
                        let refunded = windows.refund(now, job, in_flight.weight);
                        if refunded {
                            refunded_windows
                                .push(WindowRef::ClassChat(chat.clone(), in_flight.class));
                        }
                        windows.is_idle(now)
                    });
                if remove_class_chat_window {
                    self.class_chat_window_sets.remove(&(chat.clone(), in_flight.class));
                }
            }
            for window in refunded_windows {
                // A refund invalidates only the deadline derived from this
                // window. Keep its reservation and parked FIFO intact, and
                // wake its owner ahead of newer consumers. When the owner
                // is gone, recompute the deadline from the live parked
                // head instead of stranding the queue (audit B3R-08).
                self.rearm_reservation_owner(&window, now);
                self.recompute_ownerless_reservation_after_refund(&window, now);
            }
        }
        if let OutboundCompletion::RetryAfter { scope, duration } = completion {
            if !duration.is_zero() {
                self.penalize(scope, saturating_add_instant(penalty_observed_at, duration));
            }
        }
    }

    /// Penalizes a scope until `until`, extending an existing penalty only
    /// when the new deadline is later (max(old, new)).
    pub(crate) fn global_limits(&self) -> &[WindowLimit] {
        &self.global_limits
    }

    pub(crate) fn chat_limits(&self) -> &[WindowLimit] {
        &self.chat_limits
    }

    pub(crate) fn class_limits(&self) -> &OutboundClassLimits {
        &self.class_limits
    }

    /// A point-in-time view of the queue state.
    pub(crate) fn snapshot(&self) -> OutboundSnapshot {
        OutboundSnapshot {
            pending: self.jobs.len(),
            in_flight: self.in_flight.len(),
            blocked: self.blocked.len(),
            delayed: self.delayed.len(),
            candidates: self.candidates.len(),
            reservations: self.reservations.len(),
        }
    }

    /// Replaces the rate windows, keeping the already debited grant
    /// history: `set_limits` changes the limits, it does not reset the
    /// rate budget (a grant is never refunded, so a same-value update must
    /// not enable a fresh burst). Every pending job must still fit the new
    /// windows, otherwise the update is rejected as a whole. Blocked and
    /// parked candidates are re-armed because their deadlines were derived
    /// from the old windows.
    pub(crate) fn set_limits(
        &mut self,
        limits: OutboundLimits,
        now: Instant,
    ) -> Result<(), SchedulerConfigError> {
        validate_window_durations(
            limits.global.iter().chain(limits.chat.iter()).map(|window| window.window),
            now,
        )?;
        // Global windows apply to every request regardless of its chat
        // kind (mirrors `SchedulerState::new`): a kind-specific global
        // window would be silently filtered out for one kind.
        if limits.global.iter().any(|window| window.kind != WindowChatKind::Any) {
            return Err(SchedulerConfigError::KindSpecificGlobalWindow);
        }
        // A pending job that does not fit any new window could never be
        // granted (weight > capacity): the admission pass would stall it
        // forever or trip the consume debug assertion. Reject the update
        // as a whole.
        for job in self.jobs.values() {
            if let Some(capacity) = first_unfittable_capacity(
                &limits.global,
                &[],
                &limits.chat,
                &[],
                &job.meta.scope,
                job.meta.class,
                job.meta.weight.get(),
            ) {
                return Err(SchedulerConfigError::PendingWeightExceedsWindow {
                    scope: job.meta.scope.clone(),
                    weight: job.meta.weight.get(),
                    capacity,
                });
            }
        }

        // Carry the debited history over to the new windows.
        let global_events = self.global_windows.collect_events(now);
        let chat_events: Vec<(OutboundChatKey, Vec<WindowEvent>)> = self
            .chat_window_sets
            .iter()
            .map(|(chat, set)| (chat.clone(), set.read_current_events(now)))
            .collect();
        self.global_limits = limits.global;
        self.global_windows = WindowSet::new(&self.global_limits, WindowChatKind::Any);
        for (at, weight, job) in global_events {
            self.global_windows.insert_at(now, at, weight, job);
        }
        self.chat_limits = limits.chat;
        self.chat_window_sets.clear();
        for (chat, events) in chat_events {
            if events.is_empty() {
                continue;
            }
            let mut set = WindowSet::new(&self.chat_limits, chat.window_chat_kind());
            for (at, weight, job) in events {
                set.insert_at(now, at, weight, job);
            }
            if set.has_events() {
                self.chat_window_sets.insert(chat, set);
            }
        }

        self.rearm_blocked_and_parked(now);
        Ok(())
    }

    /// Re-inserts every blocked and parked candidate into the candidate
    /// heap. Called when the limits change: the old `until` deadlines were
    /// computed from the previous windows and are meaningless now.
    fn rearm_blocked_and_parked(&mut self, now: Instant) {
        // Hunt H11: reservations are dropped wholesale below, so every
        // reservation_owner backlink dies with them — including the
        // refund-recompute successor-owner, which waits as a bare
        // candidate (no blocked/queued entry for the rearm loops to
        // visit) and would otherwise dangle without a FWD entry.
        for job in self.jobs.values_mut() {
            job.reservation_owner = None;
        }
        // Take reservations before rearming blocked references:
        // rearm pushes lane candidates, and the H12 carrier restore
        // in push_lane_head_candidate must not resurrect backlinks
        // from FWD entries that are about to be dropped wholesale.
        let reservations = std::mem::take(&mut self.reservations);
        let blocked = std::mem::take(&mut self.blocked);
        self.stale_blocked = 0;
        for entry in blocked {
            let BlockedJob { reference, .. } = entry.0;
            self.rearm_reference(reference, now);
        }
        for (_, reservation) in reservations {
            for reference in reservation.queue {
                self.rearm_reference(reference, now);
            }
        }
    }

    /// Re-inserts one candidate reference, dropping its location flags:
    /// the old blocked/parked entries are gone.
    fn rearm_reference(&mut self, reference: CandidateRef, now: Instant) {
        match reference {
            CandidateRef::Job(job_id) => {
                if let Some(job) = self.jobs.get_mut(&job_id) {
                    job.in_blocked_heap = false;
                    job.parked_in = None;
                    job.reservation_owner = None;
                    self.push_job_candidate(job_id, now);
                }
            }
            CandidateRef::Lane(lane) => {
                // Hunt H6: mirror the Job arm — clear the head job's
                // reservation_owner backlink (reservations were dropped
                // wholesale by the limits change).
                let head_job = self.lanes.get(&lane).and_then(|state| {
                    state
                        .pending
                        .iter()
                        .find_map(|&(_, id)| self.jobs.contains_key(&id).then_some(id))
                });
                if let Some(job_id) = head_job {
                    if let Some(job) = self.jobs.get_mut(&job_id) {
                        job.reservation_owner = None;
                    }
                }
                if let Some(lane_state) = self.lanes.get_mut(&lane) {
                    lane_state.in_blocked_heap = false;
                }
                self.push_lane_head_candidate(lane, now);
            }
        }
    }

    /// Replaces class-specific windows while carrying over their debited
    /// history and re-arming blocked candidates.
    pub(crate) fn set_class_limits(
        &mut self,
        limits: OutboundClassLimits,
        now: Instant,
    ) -> Result<(), SchedulerConfigError> {
        validate_window_durations(
            limits.global.iter().chain(limits.chat.iter()).map(|window| window.window),
            now,
        )?;
        for job in self.jobs.values() {
            if let Some(capacity) = first_unfittable_capacity(
                &[],
                &limits.global,
                &[],
                &limits.chat,
                &job.meta.scope,
                job.meta.class,
                job.meta.weight.get(),
            ) {
                return Err(SchedulerConfigError::PendingWeightExceedsWindow {
                    scope: job.meta.scope.clone(),
                    weight: job.meta.weight.get(),
                    capacity,
                });
            }
        }

        let global_events: Vec<(OutboundClass, Vec<WindowEvent>)> = self
            .class_global_windows
            .iter_mut()
            .map(|(class, set)| (*class, set.collect_events(now)))
            .collect();
        let chat_events: Vec<((OutboundChatKey, OutboundClass), Vec<WindowEvent>)> = self
            .class_chat_window_sets
            .iter_mut()
            .map(|(key, set)| (key.clone(), set.collect_events(now)))
            .collect();

        self.class_limits = limits.clone();
        self.class_global_windows = class_window_sets(&limits.global);
        for (class, events) in global_events {
            if let Some(set) = self.class_global_windows.get_mut(&class) {
                for (at, weight, job) in events {
                    set.insert_at(now, at, weight, job);
                }
            }
        }
        self.class_chat_window_sets.clear();
        for ((chat, class), events) in chat_events {
            if events.is_empty() {
                continue;
            }
            let mut set = WindowSet::new_class(&limits.chat, class);
            for (at, weight, job) in events {
                set.insert_at(now, at, weight, job);
            }
            if set.has_events() {
                self.class_chat_window_sets.insert((chat, class), set);
            }
        }
        self.rearm_blocked_and_parked(now);
        Ok(())
    }

    pub(crate) fn penalize(&mut self, scope: OutboundScope, until: Instant) {
        let key = match scope {
            OutboundScope::Global => PenaltyKey::Global,
            OutboundScope::Chat(chat) => PenaltyKey::Chat(chat),
            OutboundScope::Resource(resource) | OutboundScope::ResourceInChat { resource, .. } => {
                PenaltyKey::Resource(resource)
            }
        };
        let entry = self.penalties.entry(key).or_insert(until);
        if until > *entry {
            *entry = until;
        }
    }

    fn prune_expired_penalties(&mut self, now: Instant) {
        self.penalties.retain(|_, until| *until > now);
    }

    fn prune_idle_chat_windows(&mut self, now: Instant) {
        self.chat_window_sets.retain(|_, set| !set.is_idle(now));
        // Class-specific chat windows follow the same lifecycle (#350):
        // reclaim them once their debit history has expired, instead of
        // retaining per-(chat, class) state indefinitely. `is_idle`
        // prunes expired history first, so live budget is preserved.
        self.class_chat_window_sets.retain(|_, set| !set.is_idle(now));
    }

    /// The earliest moment at which something may become grantable: the
    /// next delayed promotion, the next blocked candidate wake-up, or the
    /// next reservation release. Stale heap heads are dropped before the
    /// deadlines are read.
    pub(crate) fn next_deadline(&mut self, now: Instant) -> SchedulerWakeup {
        while let Some(top) = self.delayed.peek() {
            if self.jobs.contains_key(&top.0.job) {
                break;
            }
            self.delayed.pop();
            self.stale_delayed -= 1;
        }
        while let Some(top) = self.blocked.peek() {
            if self.blocked_node_alive(top.0) {
                break;
            }
            self.blocked.pop();
            self.stale_blocked = self.stale_blocked.saturating_sub(1);
        }
        // drop aging events whose reference is no longer a candidate (it
        // was granted, blocked or parked; its wake-up is managed elsewhere)
        while let Some(top) = self.aging_events.peek() {
            let active = match top.0.reference {
                CandidateRef::Job(job_id) => {
                    self.jobs.get(&job_id).is_some_and(|job| job.in_candidate_heap)
                }
                CandidateRef::Lane(lane) => {
                    self.lanes.get(&lane).is_some_and(|lane| lane.in_candidate_heap)
                }
            };
            if active {
                break;
            }
            self.aging_events.pop();
        }

        let mut earliest: Option<Instant> = None;
        let mut consider = |candidate: Instant| {
            earliest = Some(match earliest {
                Some(current) => current.min(candidate),
                None => candidate,
            });
        };
        if let Some(top) = self.delayed.peek() {
            consider(top.0.not_before);
        }
        if let Some(top) = self.blocked.peek().filter(|top| !top.0.permanent) {
            consider(top.0.until);
        }
        if let Some(top) = self.aging_events.peek() {
            consider(top.0.at);
        }
        // Expired reservations with queued jobs are pending promotion
        // work right now (audit B3-D01): they must wake immediately so
        // the actor runs the next promote tick instead of sleeping
        // until an aging/delayed deadline or an external event.
        // Empty/stale reservations are cleaned by that tick's
        // `promote_reservations`, so this cannot spin.
        for reservation in self.reservations.values() {
            consider(reservation.until);
        }
        match earliest {
            Some(at) if at <= now => SchedulerWakeup::Immediate,
            Some(at) => SchedulerWakeup::At(at),
            None => SchedulerWakeup::ExternalEvent,
        }
    }
}

/// Free variant of [`SchedulerState::blocked_node_alive`] usable inside
/// closures that borrow disjoint scheduler fields.
fn blocked_node_alive(
    node: BlockedJob,
    jobs: &HashMap<JobId, Job>,
    lanes: &HashMap<OutboundLaneKey, LaneState>,
) -> bool {
    match node.reference {
        CandidateRef::Job(job_id) => jobs.get(&job_id).is_some_and(|job| job.in_blocked_heap),
        CandidateRef::Lane(lane) => lanes.get(&lane).is_some_and(|state| {
            state.in_blocked_heap
                && state.blocked_generation == node.generation
                && state.pending.iter().any(|&(_, id)| jobs.contains_key(&id))
        }),
    }
}

fn reference_alive(
    reference: CandidateRef,
    jobs: &HashMap<JobId, Job>,
    lanes: &HashMap<OutboundLaneKey, LaneState>,
) -> bool {
    match reference {
        CandidateRef::Job(job_id) => jobs.contains_key(&job_id),
        CandidateRef::Lane(lane) => lanes
            .get(&lane)
            .is_some_and(|state| state.pending.iter().any(|&(_, id)| jobs.contains_key(&id))),
    }
}

/// The accounting weight of the job a reference points at: for a lane, the
/// current head.
fn reference_weight(
    reference: CandidateRef,
    jobs: &HashMap<JobId, Job>,
    lanes: &HashMap<OutboundLaneKey, LaneState>,
) -> Option<u32> {
    match reference {
        CandidateRef::Job(job_id) => jobs.get(&job_id).map(|job| job.meta.weight.get()),
        // Hunt H3: resolve the first LIVE pending job (cancelled
        // heads drain lazily; pending.first() may be dead while a
        // successor lives — mirroring push_lane_head_candidate).
        CandidateRef::Lane(lane) => lanes
            .get(&lane)
            .and_then(|state| state.pending.iter().find_map(|&(_, job_id)| jobs.get(&job_id)))
            .map(|job| job.meta.weight.get()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use super::super::types::OutboundClass;

    fn base() -> Instant {
        Instant::now()
    }

    fn meta(
        scope: OutboundScope,
        lane: Option<OutboundLaneKey>,
        priority: OutboundPriority,
    ) -> OutboundMeta {
        OutboundMeta {
            scope,
            lane,
            class: OutboundClass::new(0),
            priority,
            weight: NonZeroU32::new(1).unwrap(),
        }
    }

    fn meta_with_class(
        scope: OutboundScope,
        lane: Option<OutboundLaneKey>,
        priority: OutboundPriority,
        class: u64,
    ) -> OutboundMeta {
        OutboundMeta {
            scope,
            lane,
            class: OutboundClass::new(class),
            priority,
            weight: NonZeroU32::new(1).unwrap(),
        }
    }

    fn global(priority: OutboundPriority) -> OutboundMeta {
        meta(OutboundScope::Global, None, priority)
    }

    fn limits(capacity: u32) -> OutboundLimits {
        OutboundLimits {
            global: vec![WindowLimit::new(capacity, Duration::from_secs(1))],
            chat: vec![WindowLimit::new(capacity, Duration::from_secs(1))],
        }
    }

    fn aging() -> AgingPolicy {
        AgingPolicy { quantum: Duration::from_secs(1), max_boost: u8::MAX }
    }

    fn scheduler(limits: OutboundLimits, aging: AgingPolicy) -> SchedulerState {
        SchedulerState::new(limits, aging).unwrap()
    }

    fn jobs(grants: &[Grant]) -> Vec<JobId> {
        grants.iter().map(|grant| grant.job).collect()
    }

    fn fifo(s: &mut SchedulerState, meta: OutboundMeta, now: Instant) -> JobId {
        s.enqueue(meta, OutboundEnqueueMode::Fifo, usize::MAX, None, now).unwrap().job
    }

    fn replace(
        s: &mut SchedulerState,
        meta: OutboundMeta,
        user_key: u64,
        now: Instant,
    ) -> EnqueueOutcome {
        s.enqueue(meta, OutboundEnqueueMode::ReplacePending { user_key }, usize::MAX, None, now)
            .unwrap()
    }

    fn ordered_fifo(s: &mut SchedulerState, meta: OutboundMeta, now: Instant) -> JobId {
        s.enqueue_with_lane_mode(
            meta,
            OutboundLaneMode::OrderedStart,
            OutboundEnqueueMode::Fifo,
            usize::MAX,
            None,
            now,
        )
        .unwrap()
        .job
    }

    #[test]
    fn class_limits_reject_pending_weight_that_would_never_fit() {
        let class = OutboundClass::new(11);
        let mut scheduler = scheduler(limits(100), aging());
        let now = base();
        fifo(
            &mut scheduler,
            OutboundMeta {
                scope: OutboundScope::Global,
                lane: None,
                class,
                priority: OutboundPriority::NORMAL,
                weight: NonZeroU32::new(2).unwrap(),
            },
            now,
        );
        let error = scheduler
            .set_class_limits(
                OutboundClassLimits {
                    global: vec![OutboundClassWindowLimit::new(class, 1, Duration::from_secs(60))],
                    chat: Vec::new(),
                },
                now,
            )
            .unwrap_err();
        assert_eq!(
            error,
            SchedulerConfigError::PendingWeightExceedsWindow {
                scope: OutboundScope::Global,
                weight: 2,
                capacity: 1,
            }
        );
        assert!(scheduler.class_limits().global.is_empty());
    }

    #[test]
    fn class_global_window_only_blocks_matching_class() {
        let message = OutboundClass::new(1);
        let other = OutboundClass::new(2);
        let class_limits = OutboundClassLimits {
            global: vec![OutboundClassWindowLimit::new(message, 1, Duration::from_secs(60))],
            chat: Vec::new(),
        };
        let mut s =
            SchedulerState::new_with_class_limits(limits(100), class_limits, aging()).unwrap();
        let t0 = base();
        let first = fifo(
            &mut s,
            meta_with_class(OutboundScope::Global, None, OutboundPriority::NORMAL, 1),
            t0,
        );
        let blocked = fifo(
            &mut s,
            meta_with_class(OutboundScope::Global, None, OutboundPriority::NORMAL, 1),
            t0,
        );
        let unrelated = fifo(
            &mut s,
            meta_with_class(OutboundScope::Global, None, OutboundPriority::NORMAL, 2),
            t0,
        );

        assert_eq!(jobs(&s.grant_ready(t0)), vec![first, unrelated]);
        s.complete(first, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), Vec::<JobId>::new());
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(61))), vec![blocked]);
        assert_eq!(message, OutboundClass::new(1));
        assert_ne!(message, other);
    }

    #[test]
    fn class_chat_window_is_scoped_by_chat_and_class() {
        let message = OutboundClass::new(1);
        let class_limits = OutboundClassLimits {
            global: Vec::new(),
            chat: vec![OutboundClassWindowLimit::new(message, 1, Duration::from_secs(60))],
        };
        let mut s = SchedulerState::new_with_class_limits(
            OutboundLimits { global: Vec::new(), chat: Vec::new() },
            class_limits,
            aging(),
        )
        .unwrap();
        let t0 = base();
        let chat_one = OutboundScope::Chat(OutboundChatKey::id(1));
        let first =
            fifo(&mut s, meta_with_class(chat_one.clone(), None, OutboundPriority::NORMAL, 1), t0);
        let blocked =
            fifo(&mut s, meta_with_class(chat_one, None, OutboundPriority::NORMAL, 1), t0);
        let other_chat = fifo(
            &mut s,
            meta_with_class(
                OutboundScope::Chat(OutboundChatKey::id(2)),
                None,
                OutboundPriority::NORMAL,
                1,
            ),
            t0,
        );
        let other_class = fifo(
            &mut s,
            meta_with_class(
                OutboundScope::Chat(OutboundChatKey::id(1)),
                None,
                OutboundPriority::NORMAL,
                2,
            ),
            t0,
        );

        assert_eq!(jobs(&s.grant_ready(t0)), vec![first, other_chat, other_class]);
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(61))), vec![blocked]);
    }

    #[test]
    fn fifo_within_priority_and_lane() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a, b, c]);
    }

    #[test]
    fn fifo_survives_sequence_wraparound() {
        let mut s = scheduler(limits(100), aging());
        s.next_sequence = u64::MAX - 1;
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a, b, c]);
    }

    #[test]
    fn different_chats_do_not_block_each_other() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = fifo(
            &mut s,
            meta(
                OutboundScope::Chat(OutboundChatKey::id(1)),
                Some(OutboundLaneKey(1)),
                OutboundPriority::NORMAL,
            ),
            t0,
        );
        let b = fifo(
            &mut s,
            meta(
                OutboundScope::Chat(OutboundChatKey::id(2)),
                Some(OutboundLaneKey(2)),
                OutboundPriority::NORMAL,
            ),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a, b]);
    }

    #[test]
    fn one_lane_gets_no_second_permit_until_completion() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        assert!(s.grant_ready(t0).is_empty());
        s.complete(a, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn global_and_chat_windows_apply_together() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_millis(500))],
                chat: vec![WindowLimit::new(1, Duration::from_secs(10))],
            },
            aging(),
        );
        let t0 = base();
        let a = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);

        // chat 2's window is free, but the global window is exhausted
        let b = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(2)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty());

        // the global window refilled, but chat 1's window is still exhausted
        let t1 = t0 + Duration::from_millis(501);
        let c = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t1,
        );
        assert_eq!(jobs(&s.grant_ready(t1)), vec![b]);
        assert!(s.grant_ready(t1).is_empty());

        // chat 1's window refills as well
        let t2 = t0 + Duration::from_secs(10) + Duration::from_millis(1);
        assert_eq!(jobs(&s.grant_ready(t2)), vec![c]);
    }

    #[test]
    fn delayed_job_becomes_ready_exactly_at_its_deadline() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let not_before = t0 + Duration::from_secs(5);
        let a = s
            .enqueue(
                global(OutboundPriority::NORMAL),
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                Some(not_before),
                t0,
            )
            .unwrap()
            .job;
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(s.next_deadline(t0), SchedulerWakeup::At(not_before));
        assert!(s.grant_ready(t0 + Duration::from_millis(4999)).is_empty());
        assert_eq!(jobs(&s.grant_ready(not_before)), vec![a]);
    }

    #[test]
    fn cancelling_the_head_job_unblocks_the_next_one() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        s.cancel(a, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn cancelling_a_waiting_job_does_not_consume_budget() {
        let mut s = scheduler(limits(2), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        s.cancel(b, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        // the cancelled job never consumed window budget
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![c]);
    }

    #[test]
    fn critical_bypasses_background() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let bg = fifo(&mut s, global(OutboundPriority::BACKGROUND), t0);
        let critical = fifo(&mut s, global(OutboundPriority::CRITICAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![critical, bg]);
    }

    #[test]
    fn priorities_are_strictly_ordered() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let background = fifo(&mut s, global(OutboundPriority::BACKGROUND), t0);
        let normal = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let interactive = fifo(&mut s, global(OutboundPriority::INTERACTIVE), t0);
        let critical = fifo(&mut s, global(OutboundPriority::CRITICAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![critical, interactive, normal, background]);
    }

    #[test]
    fn aging_prevents_background_starvation() {
        let mut s = scheduler(
            limits(100),
            AgingPolicy { quantum: Duration::from_millis(1), max_boost: u8::MAX },
        );
        let t0 = base();
        let bg = fifo(&mut s, global(OutboundPriority::LOWEST), t0);
        let mut criticals = Vec::new();
        for i in 1..=4u64 {
            criticals.push(fifo(
                &mut s,
                global(OutboundPriority::HIGHEST),
                t0 + Duration::from_micros(i * 100),
            ));
        }
        // after max_boost quanta the background job ties at the highest
        // level and outranks everything that arrived later (FIFO by age)
        let t1 = t0 + Duration::from_millis(255) + Duration::from_micros(1);
        let mut granted = jobs(&s.grant_ready(t1));
        assert_eq!(granted.first(), Some(&bg));
        granted.remove(0);
        assert_eq!(granted, criticals);
    }

    #[test]
    fn penalty_extension_keeps_the_later_deadline() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let scope = OutboundScope::Chat(OutboundChatKey::id(1));
        s.penalize(scope.clone(), t0 + Duration::from_secs(5));
        s.penalize(scope.clone(), t0 + Duration::from_secs(3)); // shorter: ignored
        let a = fifo(&mut s, meta(scope.clone(), None, OutboundPriority::CRITICAL), t0);
        assert!(s.grant_ready(t0 + Duration::from_secs(4)).is_empty());
        s.penalize(scope.clone(), t0 + Duration::from_secs(7)); // longer: replaces
        assert!(s.grant_ready(t0 + Duration::from_secs(6)).is_empty());
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(7))), vec![a]);
    }

    #[test]
    fn same_priority_scoped_penalty_does_not_block_other_scopes() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let _a = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        let b = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(2)), None, OutboundPriority::NORMAL),
            t0,
        );
        s.penalize(OutboundScope::Chat(OutboundChatKey::id(1)), t0 + Duration::from_secs(60));
        // the penalized chat 1 job must not block the same-priority chat 2 job
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn same_priority_chat_window_block_does_not_block_other_scopes() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(1))],
                chat: vec![WindowLimit::new(1, Duration::from_secs(60))],
            },
            aging(),
        );
        let t0 = base();
        let a = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]); // chat 1 window exhausted
        let b = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(2)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]); // chat 2 unaffected
    }

    #[test]
    fn kind_specific_chat_windows_apply_only_to_matching_chats() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(1))],
                chat: vec![
                    WindowLimit::new(30, Duration::from_secs(1)),
                    WindowLimit::for_chat_kind(
                        20,
                        Duration::from_secs(60),
                        WindowChatKind::NonChannel,
                    ),
                    WindowLimit::for_chat_kind(
                        10,
                        Duration::from_secs(60),
                        WindowChatKind::ChannelOrSupergroup,
                    ),
                ],
            },
            aging(),
        );
        let t0 = base();
        let channel = OutboundScope::Chat(OutboundChatKey::id(-1001234567890));
        let regular = OutboundScope::Chat(OutboundChatKey::id(123));

        // 11 jobs to a channel: only 10 fit the 10/min window.
        let mut channel_jobs = Vec::new();
        for _ in 0..11 {
            channel_jobs.push(fifo(
                &mut s,
                meta(channel.clone(), None, OutboundPriority::NORMAL),
                t0,
            ));
        }
        assert_eq!(jobs(&s.grant_ready(t0)), channel_jobs[..10].to_vec());
        // The 11th is blocked until the first entry expires.
        assert!(matches!(
            s.next_deadline(t0),
            SchedulerWakeup::At(at) if at == t0 + Duration::from_secs(60)
        ));

        // The same 11 jobs to a regular chat all fit the 20/min window.
        let mut regular_jobs = Vec::new();
        for _ in 0..11 {
            regular_jobs.push(fifo(
                &mut s,
                meta(regular.clone(), None, OutboundPriority::NORMAL),
                t0,
            ));
        }
        assert_eq!(jobs(&s.grant_ready(t0)), regular_jobs);

        // The regular chat's window set must NOT contain the channel's
        // 10/min window: a 12th regular job (11 already granted) still
        // fits the 20/min window and is granted immediately.
        let extra = fifo(&mut s, meta(regular, None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![extra]);
    }

    #[test]
    fn retry_after_blocks_only_the_scoped_chat() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let _a = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::CRITICAL),
            t0,
        );
        let b = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(2)), None, OutboundPriority::BACKGROUND),
            t0,
        );
        s.penalize(OutboundScope::Chat(OutboundChatKey::id(1)), t0 + Duration::from_secs(60));
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
        assert!(s.grant_ready(t0).is_empty());
    }

    #[test]
    fn lane_order_is_strict_across_priorities() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::CRITICAL), t0);
        // the lane is strictly FIFO: the critical job cannot overtake
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        s.complete(a, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn delayed_lane_head_blocks_later_lane_jobs() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let not_before = t0 + Duration::from_secs(5);
        let a = s
            .enqueue(
                meta(chat.clone(), lane, OutboundPriority::NORMAL),
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                Some(not_before),
                t0,
            )
            .unwrap()
            .job;
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::CRITICAL), t0);
        // the delayed head blocks the lane regardless of the later priority
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(jobs(&s.grant_ready(not_before)), vec![a]);
        s.complete(a, OutboundCompletion::Success, not_before, not_before);
        assert_eq!(jobs(&s.grant_ready(not_before)), vec![b]);
    }

    #[test]
    fn completion_releases_the_lane_exactly_once() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        s.complete(a, OutboundCompletion::Success, t0, t0);
        s.complete(a, OutboundCompletion::Success, t0, t0); // no-op
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn failed_completion_does_not_refund_the_window_budget() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        s.complete(a, OutboundCompletion::Failed, t0, t0);
        let _b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
    }

    #[test]
    fn cancelled_after_grant_releases_the_lane_without_refunding() {
        let mut s = scheduler(limits(2), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let scope = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(scope.clone(), lane, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);

        // the permit was dropped without an explicit completion
        s.complete(a, OutboundCompletion::CancelledAfterGrant, t0, t0);

        // the lane is released, but the window budget is not refunded
        let b = fifo(&mut s, meta(scope.clone(), lane, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
        let _c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
    }

    #[test]
    fn explicit_no_request_refunds_the_window_budget() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);

        s.complete(a, OutboundCompletion::NoRequest, t0, t0);

        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn no_request_refund_rearms_existing_blocked_jobs() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        assert!(s.grant_ready(t0).is_empty());

        s.complete(a, OutboundCompletion::NoRequest, t0, t0);

        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn no_request_refund_preserves_weighted_reservation_owner() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(2, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);

        let heavy = s
            .enqueue(
                OutboundMeta {
                    weight: NonZeroU32::new(2).unwrap(),
                    ..global(OutboundPriority::NORMAL)
                },
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                None,
                t0,
            )
            .unwrap()
            .job;
        assert!(s.grant_ready(t0).is_empty());

        let light = fifo(&mut s, global(OutboundPriority::HIGHEST), t0);
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(
            s.reservations.get(&WindowRef::Global).and_then(|r| r.owner),
            Some(CandidateRef::Job(heavy))
        );

        s.complete(a, OutboundCompletion::NoRequest, t0, t0);

        assert_eq!(jobs(&s.grant_ready(t0)), vec![heavy]);
        assert!(
            !s.in_flight.contains_key(&light),
            "parked newer traffic must not overtake the refunded reservation owner"
        );
    }

    #[test]
    fn no_request_refund_releases_cross_window_reservation_on_reblock() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(2, Duration::from_secs(60))],
                chat: vec![WindowLimit::new(1, Duration::from_secs(120))],
            },
            aging(),
        );
        let t0 = base();
        let chat1 = OutboundScope::Chat(OutboundChatKey::id(1));
        let chat2 = OutboundScope::Chat(OutboundChatKey::id(2));
        let chat3 = OutboundScope::Chat(OutboundChatKey::id(3));
        let first = fifo(&mut s, meta(chat1.clone(), None, OutboundPriority::NORMAL), t0);
        let refund = fifo(&mut s, meta(chat2, None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![first, refund]);

        let blocked = fifo(&mut s, meta(chat1, None, OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(
            s.reservations.get(&WindowRef::Global).and_then(|r| r.owner),
            Some(CandidateRef::Job(blocked))
        );

        let parked = fifo(&mut s, meta(chat3, None, OutboundPriority::HIGHEST), t0);
        assert!(s.grant_ready(t0).is_empty());

        s.complete(refund, OutboundCompletion::NoRequest, t0, t0);

        // The owner is now blocked by chat1 instead of global. Releasing the
        // old global reservation wakes the parked chat3 request immediately.
        assert_eq!(jobs(&s.grant_ready(t0)), vec![parked]);
        assert!(!s.reservations.contains_key(&WindowRef::Global));

        s.cancel(blocked, t0);
        assert!(!s.reservations.contains_key(&WindowRef::Global));
        assert!(s.grant_ready(t0).is_empty());
    }

    #[test]
    fn no_request_refund_survives_limit_rebuild() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);

        s.set_limits(limits(1), t0).unwrap();
        s.complete(a, OutboundCompletion::NoRequest, t0, t0);

        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn retry_after_completion_penalizes_the_reported_scope() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let chat = OutboundChatKey::id(1);
        let a = fifo(
            &mut s,
            meta(OutboundScope::Chat(chat.clone()), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        s.complete(
            a,
            OutboundCompletion::RetryAfter {
                scope: OutboundScope::Chat(chat.clone()),
                duration: Duration::from_secs(5),
            },
            t0,
            t0,
        );
        let b = fifo(
            &mut s,
            meta(OutboundScope::Chat(chat.clone()), None, OutboundPriority::CRITICAL),
            t0,
        );
        assert!(s.grant_ready(t0 + Duration::from_secs(4)).is_empty());
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(5))), vec![b]);
    }

    #[test]
    fn global_retry_after_from_a_chat_request() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        // a chat request can report a *global* flood penalty
        s.complete(
            a,
            OutboundCompletion::RetryAfter {
                scope: OutboundScope::Global,
                duration: Duration::from_secs(5),
            },
            t0,
            t0,
        );
        // the global penalty blocks every scope
        let b = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(2)), None, OutboundPriority::CRITICAL),
            t0,
        );
        assert!(s.grant_ready(t0 + Duration::from_secs(4)).is_empty());
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(5))), vec![b]);
    }

    #[test]
    fn pending_job_is_replaced_and_the_old_one_is_superseded() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        let outcome = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        assert_eq!(outcome.superseded, Some(a.job));
        assert_eq!(jobs(&s.grant_ready(t0)), vec![outcome.job]);
    }

    #[test]
    fn replacement_inherits_the_queue_position() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let b = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // the replacement keeps b's position instead of joining the tail
        let outcome = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        assert_eq!(outcome.superseded, Some(b.job));
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a, outcome.job, c]);
    }

    #[test]
    fn cancelling_the_superseded_job_id_does_not_remove_the_replacement() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        let outcome = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        s.cancel(a.job, t0); // the old id is invalidated: must not remove the replacement
        assert_eq!(jobs(&s.grant_ready(t0)), vec![outcome.job]);
    }

    #[test]
    fn in_flight_jobs_are_not_replaced() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let scope = OutboundScope::Chat(OutboundChatKey::id(1));
        let old = replace(&mut s, meta(scope.clone(), lane, OutboundPriority::NORMAL), 1, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![old.job]);

        // the in-flight job is never replaced: the new job becomes pending
        let fresh = replace(&mut s, meta(scope.clone(), lane, OutboundPriority::NORMAL), 1, t0);
        assert_eq!(fresh.superseded, None);
        assert!(s.grant_ready(t0).is_empty()); // lane is locked

        // after the old completes, the latest pending runs
        s.complete(old.job, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![fresh.job]);
    }

    #[test]
    fn exactly_one_latest_pending_remains_behind_in_flight() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let scope = OutboundScope::Chat(OutboundChatKey::id(1));
        let old = replace(&mut s, meta(scope.clone(), lane, OutboundPriority::NORMAL), 1, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![old.job]);

        let a = replace(&mut s, meta(scope.clone(), lane, OutboundPriority::NORMAL), 1, t0);
        let b = replace(&mut s, meta(scope.clone(), lane, OutboundPriority::NORMAL), 1, t0);
        let c = replace(&mut s, meta(scope.clone(), lane, OutboundPriority::NORMAL), 1, t0);
        assert_eq!(a.superseded, None);
        assert_eq!(b.superseded, Some(a.job));
        assert_eq!(c.superseded, Some(b.job));

        s.complete(old.job, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![c.job]);
    }

    #[test]
    fn replacement_does_not_debit_rate_budget() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        let outcome = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        assert_eq!(outcome.superseded, Some(a.job));
        // the superseded job was never granted, so the window holds one unit
        assert_eq!(jobs(&s.grant_ready(t0)), vec![outcome.job]);
        let _x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
    }

    #[test]
    fn replacement_keeps_the_penalty_scope() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let scope = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = replace(&mut s, meta(scope.clone(), None, OutboundPriority::NORMAL), 1, t0);
        s.penalize(scope.clone(), t0 + Duration::from_secs(60));
        let outcome = replace(&mut s, meta(scope.clone(), None, OutboundPriority::NORMAL), 1, t0);
        assert_eq!(outcome.superseded, Some(a.job));
        assert!(s.grant_ready(t0).is_empty());
    }

    #[test]
    fn hot_latest_wins_slot_keeps_its_scheduling_age() {
        let mut s = scheduler(
            limits(100),
            AgingPolicy { quantum: Duration::from_millis(1), max_boost: u8::MAX },
        );
        let t0 = base();
        let _first = replace(&mut s, global(OutboundPriority::LOWEST), 7, t0);
        // the lowest-priority slot is replaced every half quantum while
        // highest-priority jobs keep arriving; the inherited age must keep
        // growing through the replacements
        let mut last = None;
        for i in 1..=10u64 {
            let t = t0 + Duration::from_micros(i * 500);
            last = Some(replace(&mut s, global(OutboundPriority::LOWEST), 7, t).job);
            let _critical = fifo(&mut s, global(OutboundPriority::HIGHEST), t);
        }
        // after max_boost quanta the slot reaches the highest level and,
        // being the oldest at that level, is granted before the flood
        let t1 = t0 + Duration::from_millis(255) + Duration::from_micros(1);
        let granted = jobs(&s.grant_ready(t1));
        assert_eq!(granted.first(), Some(&last.unwrap()));
    }

    #[test]
    fn hot_latest_wins_key_does_not_bloat_the_queue() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let mut superseded = 0;
        let mut last = None;
        for _ in 0..10 {
            let outcome = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
            superseded += usize::from(outcome.superseded.is_some());
            last = Some(outcome.job);
        }
        assert_eq!(superseded, 9);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![last.unwrap()]);
    }

    #[test]
    fn replacement_does_not_break_fifo_of_other_lanes() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let scope_a = OutboundScope::Chat(OutboundChatKey::id(1));
        let scope_b = OutboundScope::Chat(OutboundChatKey::id(2));
        let a1 = replace(
            &mut s,
            meta(scope_a.clone(), Some(OutboundLaneKey(1)), OutboundPriority::NORMAL),
            1,
            t0,
        );
        let b1 = replace(
            &mut s,
            meta(scope_b.clone(), Some(OutboundLaneKey(2)), OutboundPriority::NORMAL),
            1,
            t0,
        );
        // replacing the head of lane A must not push it behind lane B
        let a2 = replace(
            &mut s,
            meta(scope_a.clone(), Some(OutboundLaneKey(1)), OutboundPriority::NORMAL),
            1,
            t0,
        );
        let b2 = replace(
            &mut s,
            meta(scope_b.clone(), Some(OutboundLaneKey(2)), OutboundPriority::NORMAL),
            1,
            t0,
        );
        assert_eq!(a2.superseded, Some(a1.job));
        assert_eq!(b2.superseded, Some(b1.job));
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a2.job, b2.job]);
    }

    #[test]
    fn coalesce_slot_is_bound_to_the_request_metadata() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = replace(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            7,
            t0,
        );
        // the same user key with a different scope is a different slot
        let b = replace(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(2)), None, OutboundPriority::NORMAL),
            7,
            t0,
        );
        assert_eq!(b.superseded, None);

        // a different class is a different slot as well
        let c = replace(
            &mut s,
            meta_with_class(
                OutboundScope::Chat(OutboundChatKey::id(1)),
                None,
                OutboundPriority::NORMAL,
                9,
            ),
            7,
            t0,
        );
        assert_eq!(c.superseded, None);

        // none of the replacements collided: all three jobs are still pending
        // and are granted in FIFO order
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a.job, b.job, c.job]);
    }

    #[test]
    fn incompatible_weight_is_an_explicit_error() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(10).unwrap(),
            ..global(OutboundPriority::NORMAL)
        };
        assert_eq!(
            s.enqueue(
                heavy,
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                None,
                t0
            ),
            Err(EnqueueError::IncompatibleCoalesceMetadata)
        );
        // the old job is untouched and still grants
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a.job]);
    }

    #[test]
    fn alternating_weights_do_not_bloat_the_queue() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let mut last = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0).job;
        for i in 0..10u32 {
            let weight = if i % 2 == 0 { 10 } else { 1 };
            let meta = OutboundMeta {
                weight: NonZeroU32::new(weight).unwrap(),
                ..global(OutboundPriority::NORMAL)
            };
            match s.enqueue(
                meta,
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                None,
                t0,
            ) {
                Ok(outcome) => {
                    assert_eq!(outcome.superseded, Some(last));
                    last = outcome.job;
                }
                Err(EnqueueError::IncompatibleCoalesceMetadata)
                | Err(EnqueueError::WeightExceedsWindow { .. })
                | Err(EnqueueError::QueueFull) => {}
            }
        }
        // exactly one pending job remains despite the weight alternation
        assert_eq!(jobs(&s.grant_ready(t0)), vec![last]);
    }

    #[test]
    fn stale_coalesce_entries_are_removed_on_grant_and_cancel() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let meta = global(OutboundPriority::NORMAL);
        let key = InternalCoalesceKey {
            scope: meta.scope.clone(),
            lane: meta.lane,
            class: meta.class,
            user_key: 7,
        };
        let a = replace(&mut s, meta, 7, t0);
        assert_eq!(s.coalesce.get(&key), Some(&a.job));
        // after the grant the slot is cleaned up
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a.job]);
        assert!(s.coalesce.is_empty());
        // and after a cancel too
        let b = replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        s.cancel(b.job, t0);
        assert!(s.coalesce.is_empty());
    }

    #[test]
    fn delayed_latest_wins_does_not_bloat_the_delayed_heap() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let not_before = t0 + Duration::from_secs(60);
        let mut first = true;
        for _ in 0..100 {
            let outcome = s
                .enqueue(
                    global(OutboundPriority::NORMAL),
                    OutboundEnqueueMode::ReplacePending { user_key: 7 },
                    usize::MAX,
                    Some(not_before),
                    t0,
                )
                .unwrap();
            if first {
                assert_eq!(outcome.superseded, None);
                first = false;
            } else {
                assert!(outcome.superseded.is_some());
            }
        }
        // stale heap entries are compacted: only one live delayed job remains
        assert!(s.delayed.len() <= 8, "heap grew to {} entries", s.delayed.len());
    }

    #[test]
    fn expired_penalties_are_pruned() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        s.penalize(OutboundScope::Global, t0 + Duration::from_secs(5));
        assert!(s.penalties.contains_key(&PenaltyKey::Global));
        s.grant_ready(t0 + Duration::from_secs(6)); // triggers the prune
        assert!(s.penalties.is_empty());
    }

    #[test]
    fn idle_chat_windows_are_pruned() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        assert!(s.chat_window_sets.contains_key(&OutboundChatKey::id(1)));
        // after the window expires, the idle set is pruned
        s.grant_ready(t0 + Duration::from_secs(2));
        assert!(s.chat_window_sets.is_empty());
    }

    #[test]
    fn next_deadline_does_not_return_now_for_a_blocked_candidate() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(1))],
                chat: vec![WindowLimit::new(1, Duration::from_secs(10))],
            },
            aging(),
        );
        let t0 = base();
        let a = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]); // chat 1 window exhausted
        let _b = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty());
        // the global window is free, but the chat window is not: the
        // candidate's constraints are AND-ed, so the wake-up is the max
        match s.next_deadline(t0) {
            SchedulerWakeup::At(at) => assert_eq!(at, t0 + Duration::from_secs(10)),
            other => panic!("expected a future wake-up, got {other:?}"),
        }
    }

    #[test]
    fn next_deadline_wakes_immediately_for_expired_reservation_with_parked_jobs() {
        // Audit B3-D01 contract test: at the expiry instant, before any
        // grant pass, a reservation with a queued parked job has
        // `until <= now`. `next_deadline` must report Immediate so the
        // actor runs the promotion tick now instead of sleeping until
        // the next aging quantum (or, without aging events, an
        // external event). The surgical state below isolates the
        // reservation as the only wakeup source; the natural-rearm
        // regression next to it covers the production transition.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(1))],
                chat: vec![WindowLimit::new(2, Duration::from_secs(10))],
            },
            aging(),
        );
        let t0 = base();
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a, b]); // chat window (2) exhausted
        let c = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        let d = fifo(&mut s, meta(chat, None, OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty()); // c blocks+reserves, d parks behind it

        // Isolate the reservation as the ONLY pending wakeup source:
        // drop c's blocked node and all aging events, and expire the
        // reservation. d remains queued behind it. (This is the state
        // the actor can face after the owner drained through other
        // paths; next_deadline's contract is to report the earliest
        // moment anything may become grantable.)
        s.blocked.retain(|n| n.0.reference != CandidateRef::Job(c));
        s.aging_events = Default::default();
        for reservation in s.reservations.values_mut() {
            reservation.until = t0;
        }
        assert!(s.reservations.values().any(|r| !r.queue.is_empty()));

        let t1 = t0 + Duration::from_secs(10);
        match s.next_deadline(t1) {
            SchedulerWakeup::Immediate => {}
            other => panic!(
                "expected Immediate for expired reservation with parked job at {t1:?}, got \
                 {other:?}; reservations={:?}",
                s.reservations.values().map(|r| (r.until, r.queue.len())).collect::<Vec<_>>()
            ),
        }
        // The promotion tick this wakeup triggers grants the queued
        // job d (c's candidate entry was surgically removed above to
        // isolate the reservation wakeup source).
        assert_eq!(jobs(&s.grant_ready(t1)), vec![d]);
    }

    #[test]
    fn expired_reservation_rearm_wakes_immediately_for_fitting_queued_job() {
        // Natural-transition companion to the surgical contract test
        // above (audit B3-D01, independent review): a heavy head is
        // granted at reservation expiry and the reservation rearms for
        // the next queued job with `until == now` while capacity is
        // free — the actor must wake immediately, not sleep.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(10, Duration::from_secs(10))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let weighted = |weight: u32| OutboundMeta {
            weight: NonZeroU32::new(weight).unwrap(),
            ..meta(OutboundScope::Global, None, OutboundPriority::NORMAL)
        };
        let filler = fifo(&mut s, weighted(10), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![filler]);
        let heavy = fifo(&mut s, weighted(6), t0);
        let p1 = fifo(&mut s, weighted(2), t0);
        let p2 = fifo(&mut s, weighted(2), t0);
        assert!(s.grant_ready(t0).is_empty()); // heavy reserves, p1/p2 park behind it

        let t1 = t0 + Duration::from_secs(10);
        let grants = jobs(&s.grant_ready(t1));
        assert!(grants.contains(&heavy), "heavy head must grant at expiry, got {grants:?}");
        match s.next_deadline(t1) {
            SchedulerWakeup::Immediate => {}
            other => panic!(
                "expected Immediate after rearm with fitting queued jobs, got {other:?} \
                 (grants={grants:?}, reservations={:?})",
                s.reservations.values().map(|r| (r.until, r.queue.len())).collect::<Vec<_>>()
            ),
        }
        let rest = jobs(&s.grant_ready(t1));
        assert!(
            rest.contains(&p1) || rest.contains(&p2),
            "queued jobs must grant on the immediate tick, got {rest:?}"
        );
    }

    #[test]
    fn set_limits_rejects_kind_specific_global_windows() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let bad = OutboundLimits {
            global: vec![WindowLimit::for_chat_kind(
                10,
                Duration::from_secs(1),
                WindowChatKind::ChannelOrSupergroup,
            )],
            chat: Vec::new(),
        };
        assert_eq!(s.set_limits(bad, t0), Err(SchedulerConfigError::KindSpecificGlobalWindow));
        // The previous limits stay in effect.
        assert_eq!(s.global_limits(), &[WindowLimit::new(100, Duration::from_secs(1))]);
    }

    #[test]
    fn set_limits_pending_weight_validation_ignores_irrelevant_chat_kinds() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(1))],
                chat: vec![
                    WindowLimit::new(30, Duration::from_secs(1)),
                    WindowLimit::for_chat_kind(
                        20,
                        Duration::from_secs(60),
                        WindowChatKind::NonChannel,
                    ),
                    WindowLimit::for_chat_kind(
                        10,
                        Duration::from_secs(60),
                        WindowChatKind::ChannelOrSupergroup,
                    ),
                ],
            },
            aging(),
        );
        let t0 = base();
        // A pending weight-12 job in a REGULAR chat: the new limits keep
        // the NonChannel window at 20, so the update must be accepted even
        // though the ChannelOrSupergroup window drops to 8 (it does not
        // apply to this chat).
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(12).unwrap(),
            scope: OutboundScope::Chat(OutboundChatKey::id(123)),
            ..global(OutboundPriority::NORMAL)
        };
        assert!(s.enqueue(heavy, OutboundEnqueueMode::Fifo, usize::MAX, None, t0).is_ok());
        let ok = OutboundLimits {
            global: vec![WindowLimit::new(100, Duration::from_secs(1))],
            chat: vec![
                WindowLimit::new(30, Duration::from_secs(1)),
                WindowLimit::for_chat_kind(20, Duration::from_secs(60), WindowChatKind::NonChannel),
                WindowLimit::for_chat_kind(
                    8,
                    Duration::from_secs(60),
                    WindowChatKind::ChannelOrSupergroup,
                ),
            ],
        };
        assert!(s.set_limits(ok, t0).is_ok(), "irrelevant kind must not block the update");
    }

    #[test]
    fn set_limits_pending_weight_validation_applies_to_the_matching_kind() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(1))],
                chat: vec![
                    WindowLimit::new(30, Duration::from_secs(1)),
                    WindowLimit::for_chat_kind(
                        20,
                        Duration::from_secs(60),
                        WindowChatKind::NonChannel,
                    ),
                    WindowLimit::for_chat_kind(
                        10,
                        Duration::from_secs(60),
                        WindowChatKind::ChannelOrSupergroup,
                    ),
                ],
            },
            aging(),
        );
        let t0 = base();
        // A pending weight-9 job in a CHANNEL chat fits the current 10/min
        // window but not a new ChannelOrSupergroup window of 8.
        let heavy_channel = OutboundMeta {
            weight: NonZeroU32::new(9).unwrap(),
            scope: OutboundScope::Chat(OutboundChatKey::id(-1001234567890)),
            ..global(OutboundPriority::NORMAL)
        };
        assert!(s.enqueue(heavy_channel, OutboundEnqueueMode::Fifo, usize::MAX, None, t0).is_ok());
        let bad = OutboundLimits {
            global: vec![WindowLimit::new(100, Duration::from_secs(1))],
            chat: vec![
                WindowLimit::new(30, Duration::from_secs(1)),
                WindowLimit::for_chat_kind(20, Duration::from_secs(60), WindowChatKind::NonChannel),
                WindowLimit::for_chat_kind(
                    8,
                    Duration::from_secs(60),
                    WindowChatKind::ChannelOrSupergroup,
                ),
            ],
        };
        assert!(matches!(
            s.set_limits(bad, t0),
            Err(SchedulerConfigError::PendingWeightExceedsWindow { .. })
        ));
    }

    #[test]
    fn oversized_weight_is_rejected_at_enqueue() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(2).unwrap(),
            ..global(OutboundPriority::NORMAL)
        };
        // the weight exceeds the window capacity: the job could never be
        // granted, so it is rejected instead of waiting forever
        assert_eq!(
            s.enqueue(heavy, OutboundEnqueueMode::Fifo, usize::MAX, None, t0),
            Err(EnqueueError::WeightExceedsWindow {
                scope: OutboundScope::Global,
                weight: NonZeroU32::new(2).unwrap(),
                capacity: 1,
            })
        );
        // the scheduler state is unchanged and nothing schedules a wake-up
        assert_eq!(s.grant_ready(t0), vec![]);
        assert_eq!(s.next_deadline(t0), SchedulerWakeup::ExternalEvent);
    }

    #[test]
    fn aging_policy_must_span_the_full_priority_range() {
        assert!(matches!(
            SchedulerState::new(
                limits(100),
                AgingPolicy { quantum: Duration::from_secs(1), max_boost: 3 },
            ),
            Err(SchedulerConfigError::AgingCannotReachHighest { max_boost: 3 })
        ));
        // a spanning policy is accepted
        let _ = SchedulerState::new(limits(100), aging()).unwrap();
    }

    #[test]
    fn huge_aging_quantum_is_not_truncated_to_a_premature_wakeup() {
        // 2^64 + 1s nanoseconds: narrowing to u64 (the previous code)
        // truncated this to exactly 1 second and scheduled a promotion
        // wake-up then, while the u128 effective-priority policy saw a
        // ~584-year quantum and granted no boost.
        let quantum = Duration::new(18_446_744_074, 709_551_616);
        assert_eq!(quantum.as_nanos(), (1_u128 << 64) + 1_000_000_000);
        let mut s = scheduler(limits(100), AgingPolicy { quantum, max_boost: u8::MAX });
        let t0 = base();
        let low = fifo(&mut s, global(OutboundPriority::LOWEST), t0);
        // No wake-up may be scheduled within any realistic horizon.
        let hundred_years = Duration::from_secs(100 * 365 * 24 * 60 * 60);
        assert!(
            s.aging_events.iter().all(|Reverse(event)| event.at > t0 + hundred_years),
            "aging wake-up was truncated to a premature deadline"
        );
        // And effective priority agrees: no boost after a few seconds.
        let job = &s.jobs[&low];
        assert_eq!(
            effective_priority(job, &s.aging, t0 + Duration::from_secs(2)),
            job.meta.priority.get()
        );
        // Ordinary progression through the shared policy still works.
        assert_eq!(boost_levels(Duration::from_millis(2500), Duration::from_secs(1), 255), 2);
        assert_eq!(aging_delay(3, Duration::from_secs(1)), Some(Duration::from_secs(3)));
        assert_eq!(aging_delay(1, quantum), Some(quantum));
    }

    #[test]
    fn aging_wakeup_multiplication_overflow_is_checked_not_panicking() {
        // Half of u64::MAX nanoseconds per step, four steps: the old u64
        // multiplication overflowed (panic in debug, wrap in release).
        let quantum = Duration::from_nanos(u64::MAX / 2);
        let mut s = scheduler(limits(100), AgingPolicy { quantum, max_boost: u8::MAX });
        let t0 = base();
        let low = fifo(&mut s, global(OutboundPriority::LOWEST), t0);
        let base_priority = OutboundPriority::LOWEST.get();
        // Fabricate the deep-step case schedule_aging may reach after
        // several promotions: keyed four levels above base.
        s.schedule_aging(CandidateRef::Job(low), base_priority + 3, base_priority, t0);
        let hundred_years = Duration::from_secs(100 * 365 * 24 * 60 * 60);
        assert!(s.aging_events.iter().all(|Reverse(event)| event.at > t0 + hundred_years));
        // The checked delay for four strides is exactly representable.
        assert_eq!(aging_delay(4, quantum), Some(Duration::from_nanos(u64::MAX / 2) * 4));
    }

    #[test]
    fn permanent_block_does_not_hide_later_finite_deadline() {
        let mut s = SchedulerState::new(
            OutboundLimits {
                global: Vec::new(),
                chat: vec![WindowLimit::new(0, Duration::from_secs(1))],
            },
            aging(),
        )
        .unwrap();
        let t0 = base();
        let permanent = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty());

        let seed = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![seed]);
        let finite_deadline = t0 + Duration::from_secs(400 * 24 * 60 * 60);
        s.complete(
            seed,
            OutboundCompletion::RetryAfter {
                scope: OutboundScope::Global,
                duration: finite_deadline - t0,
            },
            t0,
            t0,
        );

        let finite = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(s.next_deadline(t0), SchedulerWakeup::At(finite_deadline));
        assert_eq!(jobs(&s.grant_ready(finite_deadline)), vec![finite]);
        assert!(s.jobs.contains_key(&permanent));
    }

    #[test]
    fn zero_capacity_windows_are_valid_but_block_until_reconfigured() {
        let mut s = SchedulerState::new(
            OutboundLimits {
                global: vec![WindowLimit::new(0, Duration::from_secs(1))],
                chat: vec![],
            },
            aging(),
        )
        .unwrap();
        let t0 = base();
        let job = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(s.next_deadline(t0), SchedulerWakeup::ExternalEvent);

        s.set_limits(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(1))],
                chat: vec![],
            },
            t0,
        )
        .unwrap();
        assert_eq!(jobs(&s.grant_ready(t0)), vec![job]);
    }

    #[test]
    fn invalid_window_configs_are_rejected() {
        assert!(matches!(
            SchedulerState::new(
                OutboundLimits { global: vec![WindowLimit::new(1, Duration::ZERO)], chat: vec![] },
                aging(),
            ),
            Err(SchedulerConfigError::ZeroWindowDuration)
        ));
        assert!(matches!(
            SchedulerState::new(
                limits(100),
                AgingPolicy { quantum: Duration::ZERO, max_boost: u8::MAX },
            ),
            Err(SchedulerConfigError::ZeroAgingQuantum)
        ));
    }

    #[test]
    fn empty_chat_window_set_admits_everything() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(1))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let a = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(1)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        // the empty set admits everything and is pruned right away
        assert!(s.chat_window_sets.is_empty());
    }

    #[test]
    fn multiple_windows_in_one_set_all_must_pass() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![
                    WindowLimit::new(1, Duration::from_secs(1)),
                    WindowLimit::new(1, Duration::from_secs(5)),
                ],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]); // both windows consumed
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        // the candidate is ready when the *last* blocking window frees it
        match s.next_deadline(t0) {
            SchedulerWakeup::At(at) => assert_eq!(at, t0 + Duration::from_secs(5)),
            other => panic!("expected a future wake-up, got {other:?}"),
        }
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(5))), vec![b]);
    }

    #[test]
    fn delayed_replacement_waits_for_its_own_not_before() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a_outcome = s
            .enqueue(
                global(OutboundPriority::NORMAL),
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                Some(t0 + Duration::from_secs(10)),
                t0,
            )
            .unwrap();
        assert_eq!(a_outcome.superseded, None);
        let a = a_outcome.job;
        let b_outcome = s
            .enqueue(
                global(OutboundPriority::NORMAL),
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                Some(t0 + Duration::from_secs(20)),
                t0,
            )
            .unwrap();
        assert_eq!(b_outcome.superseded, Some(a));
        let b = b_outcome.job;
        // the old deadline does not leak into the replacement
        assert!(s.grant_ready(t0 + Duration::from_secs(10)).is_empty());
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(20))), vec![b]);
    }

    #[test]
    fn delayed_replacement_keeps_blocking_its_lane() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let scope = OutboundScope::Chat(OutboundChatKey::id(1));
        let old_outcome = s
            .enqueue(
                meta(scope.clone(), lane, OutboundPriority::NORMAL),
                OutboundEnqueueMode::ReplacePending { user_key: 1 },
                usize::MAX,
                Some(t0 + Duration::from_secs(10)),
                t0,
            )
            .unwrap();
        assert_eq!(old_outcome.superseded, None);
        let old = old_outcome.job;
        let fresh_outcome = s
            .enqueue(
                meta(scope.clone(), lane, OutboundPriority::NORMAL),
                OutboundEnqueueMode::ReplacePending { user_key: 1 },
                usize::MAX,
                Some(t0 + Duration::from_secs(20)),
                t0,
            )
            .unwrap();
        assert_eq!(fresh_outcome.superseded, Some(old));
        let fresh = fresh_outcome.job;
        let later = fifo(&mut s, meta(scope.clone(), lane, OutboundPriority::CRITICAL), t0);
        // the delayed lane head blocks the whole lane regardless of priority
        assert!(s.grant_ready(t0 + Duration::from_secs(10)).is_empty());
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(20))), vec![fresh]);
        s.complete(
            fresh,
            OutboundCompletion::Success,
            t0 + Duration::from_secs(20),
            t0 + Duration::from_secs(20),
        );
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(20))), vec![later]);
    }

    #[test]
    fn stale_delayed_counter_stays_consistent() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let not_before = t0 + Duration::from_secs(60);
        let mut ids = Vec::new();
        for i in 0..20u64 {
            ids.push(
                s.enqueue(
                    global(OutboundPriority::NORMAL),
                    OutboundEnqueueMode::ReplacePending { user_key: i },
                    usize::MAX,
                    Some(not_before),
                    t0,
                )
                .unwrap()
                .job,
            );
        }
        // a delayed job cancelled after the last compaction leaves a stale
        // heap entry that must be dropped exactly once at promotion time
        s.cancel(ids[19], t0);
        assert_eq!(jobs(&s.grant_ready(not_before)), ids[..19]);
    }

    #[test]
    fn ordered_start_waits_for_start_but_not_completion() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let first =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);
        let second =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);

        assert_eq!(jobs(&s.grant_ready(t0)), vec![first]);
        assert!(s.grant_ready(t0).is_empty(), "ordered lane must wait for start");

        s.start(first, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![second]);
    }

    #[test]
    fn serial_lane_still_waits_for_completion() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let first = fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);
        let second = fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);

        assert_eq!(jobs(&s.grant_ready(t0)), vec![first]);
        s.start(first, t0);
        assert!(s.grant_ready(t0).is_empty(), "serial lane must ignore start");

        s.complete(first, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![second]);
    }

    #[test]
    fn ordered_start_completion_does_not_release_a_newer_job() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let first =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);
        let second =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);
        let third =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);

        assert_eq!(jobs(&s.grant_ready(t0)), vec![first]);
        s.start(first, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![second]);

        s.complete(first, OutboundCompletion::Success, t0, t0);
        assert!(s.grant_ready(t0).is_empty(), "old completion released the newer job");

        s.complete(second, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![third]);
    }

    #[test]
    fn ordered_start_drop_before_start_releases_the_lane() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let first =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);
        let second =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);

        assert_eq!(jobs(&s.grant_ready(t0)), vec![first]);
        s.complete(first, OutboundCompletion::CancelledAfterGrant, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![second]);
    }

    #[test]
    fn ordered_start_duplicate_start_is_harmless() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let first =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);
        let second =
            ordered_fifo(&mut s, meta(OutboundScope::Global, lane, OutboundPriority::NORMAL), t0);

        assert_eq!(jobs(&s.grant_ready(t0)), vec![first]);
        s.start(first, t0);
        s.start(first, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![second]);
        s.start(first, t0);
        s.complete(first, OutboundCompletion::Success, t0, t0);
        assert!(s.grant_ready(t0).is_empty(), "late duplicate start changed the lane");
    }

    #[test]
    fn lane_fifo_survives_order_wraparound() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = OutboundLaneKey(1);
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        // make the lane's own order counter wrap around
        s.lanes.insert(
            lane,
            LaneState {
                pending: BTreeSet::new(),
                mode: OutboundLaneMode::Serial,
                in_flight: None,
                in_flight_count: 0,
                next_order: u64::MAX - 1,
                stale: 0,
                in_candidate_heap: false,
                candidate_effective: 0,
                in_blocked_heap: false,
                blocked_generation: 0,
            },
        );
        let a = fifo(&mut s, meta(chat.clone(), Some(lane), OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, meta(chat.clone(), Some(lane), OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, meta(chat.clone(), Some(lane), OutboundPriority::NORMAL), t0);
        // the lane is strictly FIFO across the counter wraparound
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        s.complete(a, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
        s.complete(b, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![c]);
    }

    #[test]
    fn lane_order_rebase_at_base_zero_keeps_fifo() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = OutboundLaneKey(1);
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let head = fifo(&mut s, meta(chat.clone(), Some(lane), OutboundPriority::NORMAL), t0);
        // churn behind the head: superseded records stay as stale entries
        let mut live = None;
        for _ in 0..5u64 {
            let outcome = s
                .enqueue(
                    meta(chat.clone(), Some(lane), OutboundPriority::NORMAL),
                    OutboundEnqueueMode::ReplacePending { user_key: 1 },
                    usize::MAX,
                    None,
                    t0,
                )
                .unwrap();
            live = Some(outcome.job);
        }
        // simulate the wrap: the counter is 0 while a live order-0 head is
        // still pending (a window shift by the head order would overflow)
        s.lanes.get_mut(&lane).unwrap().next_order = 0;
        let fresh = fifo(&mut s, meta(chat.clone(), Some(lane), OutboundPriority::NORMAL), t0);
        // the dense rebase keeps the FIFO order across the wrap
        assert_eq!(jobs(&s.grant_ready(t0)), vec![head]);
        s.complete(head, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![live.unwrap()]);
        s.complete(live.unwrap(), OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![fresh]);
    }

    #[test]
    fn cancelling_a_lanes_only_job_removes_the_lane() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = OutboundLaneKey(1);
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), Some(lane), OutboundPriority::NORMAL), t0);
        s.cancel(a, t0);
        assert!(s.lanes.contains_key(&lane));
        s.grant_ready(t0);
        assert!(!s.lanes.contains_key(&lane), "a lane with no jobs must be removed");
    }

    #[test]
    fn churn_behind_a_blocked_top_candidate_is_parked_and_bounded() {
        let mut s = scheduler(limits(10), aging());
        let t0 = base();
        // fill the global window so that a weight-10 job cannot fit now
        let lights: Vec<_> =
            (0..10).map(|_| fifo(&mut s, global(OutboundPriority::NORMAL), t0)).collect();
        assert_eq!(jobs(&s.grant_ready(t0)), lights);
        // a heavy job that cannot fit now
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(10).unwrap(),
            ..global(OutboundPriority::NORMAL)
        };
        let heavy_job = fifo(&mut s, heavy, t0);
        // latest-wins churn behind it: every replacement supersedes the
        // previous pending job
        let mut live = None;
        for _ in 0..100u64 {
            let outcome = s
                .enqueue(
                    global(OutboundPriority::NORMAL),
                    OutboundEnqueueMode::ReplacePending { user_key: 7 },
                    usize::MAX,
                    None,
                    t0,
                )
                .unwrap();
            live = Some(outcome.job);
        }
        s.grant_ready(t0);
        // the heavy candidate is blocked (reserving the window) and the
        // churn tail is parked in the reservation queue; no candidates
        // remain in the heap
        assert_eq!(s.blocked.len(), 1, "the heavy job must be the blocked head");
        let parked = s
            .reservations
            .get(&WindowRef::Global)
            .map(|reservation| reservation.queue.len())
            .unwrap_or(0);
        assert_eq!(parked, 1, "the churn tail must be parked, got {parked}");
        assert!(s.candidates.is_empty(), "no candidates may remain after grant_ready");
        // once the window drains, the heavy job is granted first; the tail
        // waits for the window to free again
        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t1)), vec![heavy_job]);
        assert_eq!(jobs(&s.grant_ready(t1 + Duration::from_secs(1))), vec![live.unwrap()]);
    }

    #[test]
    fn churn_behind_a_live_lane_head_stays_bounded() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        // a live delayed lane head blocks the lane and the compaction
        let _head = s
            .enqueue(
                meta(chat.clone(), lane, OutboundPriority::NORMAL),
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                Some(t0 + Duration::from_secs(60)),
                t0,
            )
            .unwrap()
            .job;
        // latest-wins churn behind the head
        for _ in 0..100u64 {
            let _ = s
                .enqueue(
                    meta(chat.clone(), lane, OutboundPriority::NORMAL),
                    OutboundEnqueueMode::ReplacePending { user_key: 1 },
                    usize::MAX,
                    None,
                    t0,
                )
                .unwrap();
        }
        s.grant_ready(t0); // triggers the lane compaction
        let lane_state = s.lanes.get(&OutboundLaneKey(1)).unwrap();
        assert!(
            lane_state.pending.len() <= 3,
            "lane pending grew to {} entries",
            lane_state.pending.len()
        );
    }

    /// Stress test for the mass-grant path: two delayed groups whose
    /// sequence order diverges from their aging order, so every grant used
    /// to remove a job from the middle of the sequence-ordered queue. A
    /// quadratic removal loop takes minutes at this size; the lazy
    /// ready/lane structures keep it linear. Run manually.
    #[test]
    #[ignore = "stress: run manually to verify the grant path has no quadratic removal"]
    fn mass_grant_of_promoted_delayed_jobs_stays_linear() {
        let mut s = scheduler(limits(100_000), aging());
        let t0 = base();
        let job_count = 50_000u64;
        // group 1: early sequences, promoted only at t0 + 100s
        for _ in 0..job_count {
            let _ = s
                .enqueue(
                    global(OutboundPriority::NORMAL),
                    OutboundEnqueueMode::Fifo,
                    usize::MAX,
                    Some(t0 + Duration::from_secs(100)),
                    t0,
                )
                .unwrap();
        }
        // group 2: later sequences, promoted at t0 + 1s and aged longer
        for _ in 0..job_count {
            let _ = s
                .enqueue(
                    global(OutboundPriority::NORMAL),
                    OutboundEnqueueMode::Fifo,
                    usize::MAX,
                    Some(t0 + Duration::from_secs(1)),
                    t0,
                )
                .unwrap();
        }
        // the global penalty keeps the already-ready group 2 waiting
        s.penalize(OutboundScope::Global, t0 + Duration::from_secs(100));
        assert!(s.grant_ready(t0 + Duration::from_secs(1)).is_empty());

        let started = Instant::now();
        let granted = s.grant_ready(t0 + Duration::from_secs(100));
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_secs(10), "grant_ready took {elapsed:?}");
        assert_eq!(granted.len(), job_count as usize * 2);
    }

    #[test]
    fn delayed_to_ready_replacement_restarts_aging() {
        let mut s = scheduler(
            limits(100),
            AgingPolicy { quantum: Duration::from_millis(1), max_boost: u8::MAX },
        );
        let t0 = base();
        let _old = s
            .enqueue(
                global(OutboundPriority::LOWEST),
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                Some(t0 + Duration::from_millis(100)),
                t0,
            )
            .unwrap()
            .job;
        // the delayed job is replaced by an immediate one at t0 + 90
        let fresh = s
            .enqueue(
                global(OutboundPriority::LOWEST),
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                None,
                t0 + Duration::from_millis(90),
            )
            .unwrap()
            .job;
        // a mid-priority job enqueued at the same moment
        let mid = s
            .enqueue(
                global(OutboundPriority::new(50)),
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                None,
                t0 + Duration::from_millis(90),
            )
            .unwrap()
            .job;
        // at t0 + 91 the fresh job has waited 1ms (boost 1) while the mid
        // job sits at 50: with the old bug the fresh job inherited the
        // delayed job's ready_at (boost 91) and would overtake the mid job
        let granted = jobs(&s.grant_ready(t0 + Duration::from_millis(91)));
        assert_eq!(granted, vec![mid, fresh]);
    }

    #[test]
    fn cancelling_many_delayed_jobs_compacts_the_heap() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let not_before = t0 + Duration::from_secs(60);
        let mut ids = Vec::new();
        for _ in 0..10_000u64 {
            ids.push(
                s.enqueue(
                    global(OutboundPriority::NORMAL),
                    OutboundEnqueueMode::Fifo,
                    usize::MAX,
                    Some(not_before),
                    t0,
                )
                .unwrap()
                .job,
            );
        }
        // a cancel-only churn must not leave a bloated heap behind
        for id in &ids {
            s.cancel(*id, t0);
        }
        assert_eq!(jobs(&s.grant_ready(not_before + Duration::from_secs(1))), vec![]);
        assert!(s.delayed.is_empty(), "the delayed heap must be compacted");
    }

    #[test]
    fn parked_head_preserves_queue_order_across_window_refill() {
        // Pinned invariant: after the heavy reservation owner is granted
        // and refills the window, the parked head is not granted before
        // the window deadline and keeps its queue position against fresh
        // same-priority traffic. (`rearm_reservations` runs after the
        // grant consumed the window, per its contract; see the NOTE below
        // for why the exact ordering is not observable in this scenario.)
        let mut s = scheduler(limits(10), aging());
        let t0 = base();
        for _ in 0..9 {
            fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        }
        s.grant_ready(t0); // used = 9
        let heavy = s
            .enqueue(
                OutboundMeta {
                    weight: NonZeroU32::new(10).unwrap(),
                    ..global(OutboundPriority::NORMAL)
                },
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                None,
                t0,
            )
            .unwrap()
            .job;
        s.grant_ready(t0); // heavy -> Blocked (owner окна)
        let light = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        s.grant_ready(t0); // light -> Reserved (parked)

        // Окно истекает: heavy получает grant и заполняет его целиком.
        let t1 = t0 + Duration::from_secs(61);
        let grants = s.grant_ready(t1);
        assert_eq!(jobs(&grants), vec![heavy]);

        // Новый кандидат в промежутке до освобождения окна не должен
        // обойти parked light: reservation удерживается до earliest_for
        // против СВЕЖЕГО debit (used = 10), т.е. до конца окна, и fresh
        // паркуется в той же queue ПОСЛЕ light.
        //
        // NOTE: candidate priority intentionally matches light (NORMAL):
        // with a higher-priority fresh the arbitration after the window
        // frees is decided by effective priority regardless of the rearm
        // order (an expired reservation is drained by `promote_reservations`
        // before the grant, and a Pass inside a window with an active
        // reservation is impossible), so the CRITICAL variant does not
        // distinguish the orders. This test pins the observable invariant:
        // the parked head is never granted before the rearmed deadline and
        // keeps its queue position.
        let fresh = fifo(&mut s, global(OutboundPriority::NORMAL), t1);
        assert!(s.grant_ready(t1).is_empty());

        // Освобождение: light (первый в reservation queue) идёт раньше
        // fresh (по sequence).
        let t2 = t1 + Duration::from_secs(61);
        assert_eq!(jobs(&s.grant_ready(t2)), vec![light, fresh]);
    }

    #[test]
    fn heavy_aged_job_is_not_starved_by_light_traffic() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(10, Duration::from_secs(1))],
                chat: vec![],
            },
            AgingPolicy { quantum: Duration::from_millis(1), max_boost: u8::MAX },
        );
        let t0 = base();
        // five light jobs occupy half of the window
        let lights: Vec<_> =
            (0..5).map(|_| fifo(&mut s, global(OutboundPriority::NORMAL), t0)).collect();
        assert_eq!(jobs(&s.grant_ready(t0)), lights); // window 5/10
                                                      // a heavy job has been waiting long enough to age to the top
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(10).unwrap(),
            ..global(OutboundPriority::LOWEST)
        };
        let heavy_job = s
            .enqueue(
                heavy,
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                None,
                t0 - Duration::from_millis(256),
            )
            .unwrap()
            .job;
        // an endless stream of light jobs keeps arriving, one per tick
        let mut granted_heavy = false;
        for i in 1..=1200u64 {
            let t = t0 + Duration::from_millis(i);
            let _ = fifo(&mut s, global(OutboundPriority::NORMAL), t);
            if jobs(&s.grant_ready(t)).contains(&heavy_job) {
                granted_heavy = true;
                break;
            }
        }
        assert!(granted_heavy, "the heavy aged job must be granted within finite time");
    }

    /// Stress test for the rate-limited gradual drain: with capacity 1 and
    /// one grant per tick, a full collect+sort per call would be
    /// quadratic. Run manually.
    #[test]
    #[ignore = "stress: run manually to verify the gradual drain has no quadratic arbitration"]
    fn gradual_drain_of_many_jobs_stays_linear() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_millis(1))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let job_count = 50_000u64;
        for _ in 0..job_count {
            let _ = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        }
        let started = Instant::now();
        let mut granted = 0usize;
        for i in 1..=job_count {
            granted += jobs(&s.grant_ready(t0 + Duration::from_millis(i))).len();
        }
        let elapsed = started.elapsed();
        assert_eq!(granted, job_count as usize, "every job must be granted");
        assert!(elapsed < Duration::from_secs(10), "gradual drain took {elapsed:?}");
    }

    #[test]
    fn cancelling_a_parked_lane_head_wakes_the_next_lane_job() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat1 = OutboundScope::Chat(OutboundChatKey::id(1));
        let chat2 = OutboundScope::Chat(OutboundChatKey::id(2));
        // a chat-1 job fills both windows
        let a = fifo(&mut s, meta(chat1.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        // a second chat-1 job is blocked and reserves the global window
        let b = fifo(&mut s, meta(chat1.clone(), None, OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        // a lane head is parked by the reservation and then cancelled
        let head = fifo(&mut s, meta(chat2.clone(), lane, OutboundPriority::NORMAL), t0);
        let next = fifo(&mut s, meta(chat2.clone(), lane, OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        s.cancel(head, t0);
        // when the reservation expires the woken jobs drain in FIFO order:
        // b (older), then the lane's next head (the parked one was dead)
        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t1)), vec![b]);
        assert_eq!(jobs(&s.grant_ready(t1 + Duration::from_secs(1))), vec![next]);
    }

    #[test]
    fn replacing_a_queued_lane_head_rekeys_the_candidate() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        // a critical lane head is queued, then replaced by a low-priority
        // job while it is already in the candidate heap
        let old = s
            .enqueue(
                meta(chat.clone(), Some(OutboundLaneKey(1)), OutboundPriority::CRITICAL),
                OutboundEnqueueMode::ReplacePending { user_key: 1 },
                usize::MAX,
                None,
                t0,
            )
            .unwrap()
            .job;
        let fresh_outcome = s
            .enqueue(
                meta(chat.clone(), Some(OutboundLaneKey(1)), OutboundPriority::LOWEST),
                OutboundEnqueueMode::ReplacePending { user_key: 1 },
                usize::MAX,
                None,
                t0,
            )
            .unwrap();
        assert_eq!(fresh_outcome.superseded, Some(old));
        let fresh = fresh_outcome.job;
        // a normal job in another lane
        let other = fifo(
            &mut s,
            meta(chat.clone(), Some(OutboundLaneKey(2)), OutboundPriority::NORMAL),
            t0,
        );
        // the replacement must not overtake the other lane's normal job
        assert_eq!(jobs(&s.grant_ready(t0)), vec![other, fresh]);
    }

    #[test]
    fn repeatedly_replacing_a_queued_lane_head_rekeys_the_candidate() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        // CRITICAL -> LOWEST -> CRITICAL replacements of the queued head
        let a = s
            .enqueue(
                meta(chat.clone(), Some(OutboundLaneKey(1)), OutboundPriority::CRITICAL),
                OutboundEnqueueMode::ReplacePending { user_key: 1 },
                usize::MAX,
                None,
                t0,
            )
            .unwrap()
            .job;
        let b_outcome = s
            .enqueue(
                meta(chat.clone(), Some(OutboundLaneKey(1)), OutboundPriority::LOWEST),
                OutboundEnqueueMode::ReplacePending { user_key: 1 },
                usize::MAX,
                None,
                t0,
            )
            .unwrap();
        assert_eq!(b_outcome.superseded, Some(a));
        let c_outcome = s
            .enqueue(
                meta(chat.clone(), Some(OutboundLaneKey(1)), OutboundPriority::CRITICAL),
                OutboundEnqueueMode::ReplacePending { user_key: 1 },
                usize::MAX,
                None,
                t0,
            )
            .unwrap();
        assert_eq!(c_outcome.superseded, Some(b_outcome.job));
        // a normal job in another lane
        let other = fifo(
            &mut s,
            meta(chat.clone(), Some(OutboundLaneKey(2)), OutboundPriority::NORMAL),
            t0,
        );
        // the final replacement is CRITICAL: it must beat the other lane
        assert_eq!(jobs(&s.grant_ready(t0)), vec![c_outcome.job, other]);
    }

    #[test]
    fn sequence_rebase_at_zero_with_stale_candidates_does_not_panic() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        // a live job holds sequence 0
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(a, JobId(0));
        // a cancelled job leaves a stale candidate entry behind
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        s.cancel(b, t0);
        // the counter is about to wrap with a live sequence 0: the next
        // enqueue triggers the dense rebase, which must not panic on the
        // stale candidate entry
        s.next_sequence = u64::MAX;
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a, c]);
    }

    #[test]
    fn sequence_rebase_at_zero_keeps_a_lane_head_after_cancel() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        // a live unlaned job holds sequence 0
        let live = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // two lane jobs; the head is cancelled and stays as a stale entry
        let a = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        s.cancel(a, t0);
        // force the dense rebase while the stale head is still in pending
        s.next_sequence = u64::MAX;
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // the lane's next head must still be granted, in FIFO order
        assert_eq!(jobs(&s.grant_ready(t0)), vec![live, b, c]);
    }

    #[test]
    fn sequence_rebase_at_zero_keeps_a_delayed_replacement_live() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        // a live unlaned job holds sequence 0
        let live = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // a delayed latest-wins slot: the superseded job leaves a stale
        // heap entry that shares its sequence with the replacement
        let not_before = t0 + Duration::from_secs(60);
        let a = s
            .enqueue(
                global(OutboundPriority::CRITICAL),
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                Some(not_before),
                t0,
            )
            .unwrap()
            .job;
        let b_outcome = s
            .enqueue(
                global(OutboundPriority::CRITICAL),
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                Some(not_before),
                t0,
            )
            .unwrap();
        assert_eq!(b_outcome.superseded, Some(a));
        // force the dense rebase
        s.next_sequence = u64::MAX;
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // the delayed replacement must still be promoted at its deadline
        // (outranking the aged NORMAL jobs), and the stale entry must not
        // underflow the stale counter
        assert_eq!(
            jobs(&s.grant_ready(not_before + Duration::from_secs(1))),
            vec![b_outcome.job, live, c]
        );
    }

    #[test]
    fn sequence_rebase_nonzero_with_stale_candidate_below_min_does_not_panic() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        // a cancelled job leaves a stale candidate entry with sequence 0,
        // below the live minimum (1): subtracting the minimum from every
        // stored key would underflow this entry
        let stale = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        s.cancel(stale, t0);
        let live = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(s.jobs[&live].sequence, 1);
        s.next_sequence = u64::MAX;
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(s.stale_candidates, 0, "rebuild dropped the stale entry");
        assert!(s.candidates.iter().all(|key| match key.reference {
            CandidateRef::Job(job_id) => s.jobs[&job_id].sequence == key.sequence,
            CandidateRef::Lane(_) => true,
        }));
        assert_eq!(jobs(&s.grant_ready(t0)), vec![live, c]);
    }

    #[test]
    fn sequence_rebase_nonzero_keeps_a_lane_head_after_cancel() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        // shift the live minimum above zero with a cancelled sequence 0
        let stale = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        s.cancel(stale, t0);
        let live = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // two lane jobs; the head is cancelled and stays as a stale entry
        // whose candidate key carries the head's (below-minimum) sequence
        let a = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        s.cancel(a, t0);
        s.next_sequence = u64::MAX;
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // the lane's next head must still be granted, in FIFO order
        assert_eq!(jobs(&s.grant_ready(t0)), vec![live, b, c]);
    }

    #[test]
    fn sequence_rebase_nonzero_keeps_a_delayed_replacement_live() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        // shift the live minimum above zero with a cancelled sequence 0
        let stale = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        s.cancel(stale, t0);
        let live = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // a delayed latest-wins slot: the superseded job leaves a stale
        // heap entry that shares its sequence with the replacement
        let not_before = t0 + Duration::from_secs(60);
        let a = s
            .enqueue(
                global(OutboundPriority::CRITICAL),
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                Some(not_before),
                t0,
            )
            .unwrap()
            .job;
        let b_outcome = s
            .enqueue(
                global(OutboundPriority::CRITICAL),
                OutboundEnqueueMode::ReplacePending { user_key: 7 },
                usize::MAX,
                Some(not_before),
                t0,
            )
            .unwrap();
        assert_eq!(b_outcome.superseded, Some(a));
        // a cancelled delayed job leaves another stale delayed entry
        let cancelled_delayed = s
            .enqueue(
                global(OutboundPriority::CRITICAL),
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                Some(not_before),
                t0,
            )
            .unwrap()
            .job;
        s.cancel(cancelled_delayed, t0);
        s.next_sequence = u64::MAX;
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(s.stale_delayed, 0, "rebuild dropped the stale entries");
        assert!(s.delayed.iter().all(|Reverse(d)| {
            s.jobs.get(&d.job).is_some_and(|job| job.sequence == d.sequence)
        }));
        // the delayed replacement must still be promoted at its deadline
        // (outranking the aged NORMAL jobs), and neither stale entry may
        // surface or underflow the stale counter
        assert_eq!(
            jobs(&s.grant_ready(not_before + Duration::from_secs(1))),
            vec![b_outcome.job, live, c]
        );
    }

    #[test]
    fn parked_candidates_join_an_active_reservation_not_an_expired_one() {
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(1))],
                chat: vec![WindowLimit::new(1, Duration::from_secs(60))],
            },
            aging(),
        );
        let t0 = base();
        let chat1 = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat1.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        // a global job is blocked by the global window: the global hold
        // expires at t0 + 1s
        let g = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        // two chat-1 jobs park in the (active) global hold
        let c1 = fifo(&mut s, meta(chat1.clone(), None, OutboundPriority::CRITICAL), t0);
        let c2 = fifo(&mut s, meta(chat1.clone(), None, OutboundPriority::CRITICAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(s.reservations.get(&WindowRef::Global).map(|r| r.queue.len()), Some(2));
        // a third chat-1 job arrives at the expiry tick
        let c3 = fifo(
            &mut s,
            meta(chat1.clone(), None, OutboundPriority::CRITICAL),
            t0 + Duration::from_secs(1),
        );
        // during the pass the global hold is expired but retained (its head
        // is promoted): the promoted candidate is re-blocked by the chat-1
        // window, and the next chat-1 candidate must join the fresh active
        // chat hold, not the expired global one
        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t1)), vec![g]);
        assert_eq!(
            s.reservations.get(&WindowRef::Chat(OutboundChatKey::id(1))).map(|r| r.queue.len()),
            Some(1),
            "the candidate must join the active chat hold"
        );
        assert_eq!(
            s.reservations.get(&WindowRef::Global).map(|r| r.queue.len()),
            Some(1),
            "the expired global hold must keep only its own queue"
        );
        let _ = (c1, c2, c3);
    }

    #[test]
    fn cancelling_a_blocked_lane_head_keeps_stale_accounting_consistent() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        // Заполнить окно, чтобы голова lane была заблокирована.
        let a = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        s.grant_ready(t0); // b (голова lane) -> blocked (entry Lane(lane))
                           // Отмена головы при живом наследнике: свежая нода будит lane
                           // немедленно; устаревшая (generation mismatch) вычищается
                           // компакцией прямо в cancel.
        s.cancel(b, t0);
        assert_eq!(s.stale_blocked, 0);
        assert_eq!(s.blocked.len(), 1);
        s.next_deadline(t0); // без паники
                             // Отмена последнего живого job lane: entry умирает; компакция в
                             // cancel вычищает его и сбрасывает счётчик — underflow невозможен.
        s.cancel(c, t0);
        assert!(s.blocked.is_empty());
        s.next_deadline(t0); // без паники
    }

    #[test]
    fn cancelling_a_blocked_lane_head_re_admits_the_surviving_successor() {
        let mut s = scheduler(limits(10), aging());
        let t0 = base();
        for _ in 0..9 {
            fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        }
        s.grant_ready(t0); // used = 9
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(10).unwrap(),
            ..meta(chat.clone(), lane, OutboundPriority::NORMAL)
        };
        let heavy_job =
            s.enqueue(heavy, OutboundEnqueueMode::Fifo, usize::MAX, None, t0).unwrap().job;
        let light = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        s.grant_ready(t0); // heavy -> blocked (entry Lane(lane)); light ждёт за ним
                           // Отмена тяжелой головы: лёгкий наследник обязан пройти немедленно,
                           // а не ждать фантомный дедлайн старой головы.
        s.cancel(heavy_job, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![light]);
    }

    #[test]
    fn set_limits_rearm_resets_lane_blocked_flags() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        s.grant_ready(t0); // b -> blocked (entry Lane(lane))
                           // Снятие лимитов пере-армирует lane head и сбрасывает флаги.
        s.set_limits(OutboundLimits { global: Vec::new(), chat: Vec::new() }, t0).unwrap();
        // Отмена после rearm не должна учитывать фантомный blocked entry.
        s.cancel(b, t0);
        assert_eq!(s.stale_blocked, 0);
        s.next_deadline(t0); // без паники
    }

    #[test]
    fn stale_wake_node_does_not_disturb_a_successor_blocked_by_its_own_deadline() {
        let mut s = scheduler(limits(10), aging());
        let t0 = base();
        for _ in 0..9 {
            fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        }
        s.grant_ready(t0); // used = 9
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(10).unwrap(),
            ..meta(chat.clone(), lane, OutboundPriority::NORMAL)
        };
        let heavy_job =
            s.enqueue(heavy, OutboundEnqueueMode::Fifo, usize::MAX, None, t0).unwrap().job;
        let light = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        s.grant_ready(t0); // heavy -> blocked (T1); light ждёт за ним
        s.cancel(heavy_job, t0); // свежая нода until=now; старая (T1) устарела
                                 // До re-admit наследника навешиваем chat penalty: light снова
                                 // заблокируется своим собственным дедлайном T2 > T1.
        s.penalize(chat.clone(), t0 + Duration::from_secs(3));
        s.grant_ready(t0); // promote свежей ноды -> light кандидат -> Blocked(T2)
                           // В T1 старая нода surface-ится: она НЕ должна разбудить lane,
                           // чья актуальная нода живёт до T2.
        assert!(s.grant_ready(t0 + Duration::from_secs(1)).is_empty());
        // В T2 penalty истёк, light проходит.
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(3))), vec![light]);
    }

    #[test]
    fn cancelling_the_last_blocked_lane_job_keeps_the_lane_usable() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let lane = Some(OutboundLaneKey(1));
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]); // окно full
        let b = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        s.grant_ready(t0); // b -> blocked (entry Lane(lane))
        s.cancel(b, t0); // последний job lane: нода мертва, флаг должен сброситься
                         // Новый job на той же lane обязан снова стать кандидатом.
        let c = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty()); // окно ещё full
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(1))), vec![c]);
    }

    #[test]
    fn cancel_while_blocked_keeps_stale_accounting_consistent() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        // Заполнить окно, чтобы второй job был заблокирован.
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        s.grant_ready(t0); // b -> blocked heap
        s.cancel(b, t0);
        // stale blocked entry должен быть учтён, а не привести к underflow.
        let wakeup = s.next_deadline(t0);
        assert!(matches!(wakeup, SchedulerWakeup::At(_) | SchedulerWakeup::ExternalEvent));
        // Отмена единственного заблокированного job компактит heap до нуля.
        assert!(s.blocked.is_empty());
    }

    #[test]
    fn hot_latest_wins_during_penalty_keeps_blocked_heap_bounded() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        // Часовой глобальный penalty: каждый кандидат блокируется.
        s.penalize(OutboundScope::Global, t0 + Duration::from_secs(3600));
        replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        s.grant_ready(t0);
        for _ in 0..100_000 {
            replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
            s.grant_ready(t0);
        }
        // Один live job, а heap остаётся малым за счёт compaction.
        assert_eq!(s.jobs.len(), 1);
        assert!(s.blocked.len() <= 4, "blocked heap grew: {}", s.blocked.len());
    }

    #[test]
    fn hot_latest_wins_under_reservation_keeps_parked_queue_bounded() {
        let mut s = scheduler(limits(10), aging());
        let t0 = base();
        for _ in 0..9 {
            fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        }
        s.grant_ready(t0); // used = 9
                           // Heavy (weight 10) не влезает: резервирует окно.
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(10).unwrap(),
            ..global(OutboundPriority::NORMAL)
        };
        s.enqueue(heavy, OutboundEnqueueMode::Fifo, usize::MAX, None, t0).unwrap();
        s.grant_ready(t0);
        // Горячий latest-wins лёгких job-ов паркуется за reservation.
        replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
        s.grant_ready(t0);
        for _ in 0..100_000 {
            replace(&mut s, global(OutboundPriority::NORMAL), 7, t0);
            s.grant_ready(t0);
        }
        assert_eq!(s.jobs.len(), 2); // heavy + один live light
        let total_parked: usize =
            s.reservations.values().map(|reservation| reservation.queue.len()).sum();
        assert!(total_parked <= 4, "parked queue grew: {total_parked}");
    }

    #[test]
    fn cancelling_the_reservation_owner_wakes_a_parked_light_job() {
        let mut s = scheduler(limits(10), aging());
        let t0 = base();
        for _ in 0..9 {
            fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        }
        s.grant_ready(t0); // used = 9
        let heavy = OutboundMeta {
            weight: NonZeroU32::new(10).unwrap(),
            ..global(OutboundPriority::NORMAL)
        };
        let heavy_job =
            s.enqueue(heavy, OutboundEnqueueMode::Fifo, usize::MAX, None, t0).unwrap().job;
        s.grant_ready(t0); // heavy -> Blocked (owner окна)
        let light = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        s.grant_ready(t0); // light -> Reserved (parked)
        assert!(jobs(&s.grant_ready(t0)).is_empty());
        // Отмена владельца снимает hold и немедленно будит light.
        s.cancel(heavy_job, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![light]);
    }

    #[test]
    fn widget_resource_in_chat_observes_chat_penalty_but_not_other_chats() {
        let mut s = scheduler(
            OutboundLimits {
                global: Vec::new(),
                chat: vec![WindowLimit::new(10, Duration::from_secs(60))],
            },
            aging(),
        );
        let t0 = base();
        let chat = OutboundChatKey::id(7);
        s.penalize(OutboundScope::Chat(chat.clone()), t0 + Duration::from_secs(5));
        let blocked = fifo(
            &mut s,
            meta(
                OutboundScope::ResourceInChat {
                    resource: OutboundResourceKey::shared_widget("target"),
                    chat,
                },
                None,
                OutboundPriority::NORMAL,
            ),
            t0,
        );
        let other = fifo(
            &mut s,
            meta(
                OutboundScope::ResourceInChat {
                    resource: OutboundResourceKey::shared_widget("other"),
                    chat: OutboundChatKey::id(8),
                },
                None,
                OutboundPriority::NORMAL,
            ),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![other]);
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(5))), vec![blocked]);
    }

    #[test]
    fn widget_resource_in_chat_shares_chat_window_and_refunds_no_request() {
        let mut s = scheduler(
            OutboundLimits {
                global: Vec::new(),
                chat: vec![WindowLimit::new(1, Duration::from_secs(10))],
            },
            aging(),
        );
        let t0 = base();
        let chat = OutboundChatKey::id(7);
        let send = fifo(
            &mut s,
            meta(OutboundScope::Chat(chat.clone()), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![send]);
        s.complete(send, OutboundCompletion::Success, t0, t0);
        let edit = fifo(
            &mut s,
            meta(
                OutboundScope::ResourceInChat {
                    resource: OutboundResourceKey::shared_widget("target"),
                    chat: chat.clone(),
                },
                None,
                OutboundPriority::NORMAL,
            ),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty());
        let later = t0 + Duration::from_secs(10);
        assert_eq!(jobs(&s.grant_ready(later)), vec![edit]);
        s.complete(edit, OutboundCompletion::NoRequest, later, later);
        let next =
            fifo(&mut s, meta(OutboundScope::Chat(chat), None, OutboundPriority::NORMAL), later);
        assert_eq!(jobs(&s.grant_ready(later)), vec![next]);
    }

    // ------------------------------------------------------------------
    // Bounded reference model (#373 slice, queue item 7): two chats,
    // two priorities, one overlapping reservation. The oracle is a
    // deliberately simple Vec-based model of the documented rules
    // (priority then FIFO, rolling-window debit at grant, refund only
    // on NoRequest completion, first-blocked candidate reserves its
    // window). No lanes, classes, penalties, settings changes, or
    // aging accrue in this subspace (quantum >> trace horizon).
    // ------------------------------------------------------------------

    type ModelWindowCfg = Option<(u32, Duration)>;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum ModelWindow {
        Global,
        Chat(i64),
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum ModelJobState {
        Pending,
        InFlight,
        Done,
        Cancelled,
    }

    struct ModelJob {
        chat: Option<i64>,
        priority: OutboundPriority,
        weight: u32,
        state: ModelJobState,
    }

    struct ModelReservation {
        window: ModelWindow,
        owner: usize,
        queue: std::collections::VecDeque<usize>,
        until: Instant,
    }

    struct ModelScheduler {
        global: Option<(u32, Duration)>,
        chat: Option<(u32, Duration)>,
        jobs: Vec<ModelJob>,
        /// (window, granted_at, job seq, weight, refunded)
        debits: Vec<(ModelWindow, Instant, usize, u32, bool)>,
        reservations: Vec<ModelReservation>,
    }

    impl ModelScheduler {
        fn new(global: ModelWindowCfg, chat: ModelWindowCfg) -> Self {
            Self { global, chat, jobs: Vec::new(), debits: Vec::new(), reservations: Vec::new() }
        }

        fn enqueue(&mut self, chat: Option<i64>, priority: OutboundPriority, weight: u32) -> usize {
            self.jobs.push(ModelJob { chat, priority, weight, state: ModelJobState::Pending });
            self.jobs.len() - 1
        }

        fn windows_for(&self, job: &ModelJob) -> Vec<(ModelWindow, u32, Duration)> {
            let mut windows = Vec::new();
            if let Some((cap, win)) = self.global {
                windows.push((ModelWindow::Global, cap, win));
            }
            if let (Some(chat), Some((cap, win))) = (job.chat, self.chat) {
                windows.push((ModelWindow::Chat(chat), cap, win));
            }
            windows
        }

        fn usage(&self, window: ModelWindow, win: Duration, now: Instant) -> u32 {
            self.debits
                .iter()
                .filter(|(w, ts, _, _, refunded)| *w == window && !refunded && *ts + win > now)
                .map(|(_, _, _, weight, _)| *weight)
                .sum()
        }

        /// Earliest instant at which `weight` fits this window again.
        fn expiry(
            &self,
            window: ModelWindow,
            cap: u32,
            win: Duration,
            weight: u32,
            now: Instant,
        ) -> Instant {
            let mut times: Vec<Instant> = self
                .debits
                .iter()
                .filter(|(w, ts, _, _, refunded)| *w == window && !refunded && *ts + win > now)
                .map(|(_, ts, _, _, _)| *ts + win)
                .collect();
            times.sort();
            times.dedup();
            for t in times {
                if self.usage(window, win, t) + weight <= cap {
                    return t;
                }
            }
            now + win
        }

        fn grant_ready(&mut self, now: Instant) -> Vec<usize> {
            // Promotion at expiry: the head of each expired
            // reservation queue competes in this tick (clean FIFO
            // semantics: an ungranted head stays at the front).
            let mut promoted: Vec<(ModelWindow, usize)> = Vec::new();
            for res in &mut self.reservations {
                while matches!(res.queue.front(), Some(&head) if self.jobs[head].state != ModelJobState::Pending)
                {
                    res.queue.pop_front();
                }
                if res.until <= now {
                    if let Some(&head) = res.queue.front() {
                        promoted.push((res.window, head));
                    }
                }
            }
            self.reservations.retain(|res| {
                self.jobs[res.owner].state == ModelJobState::Pending || !res.queue.is_empty()
            });

            let mut grants = Vec::new();
            loop {
                let mut candidates: Vec<usize> = self
                    .jobs
                    .iter()
                    .enumerate()
                    .filter(|(_, job)| job.state == ModelJobState::Pending)
                    .map(|(seq, _)| seq)
                    .collect();
                candidates.sort_by(|&a, &b| {
                    self.jobs[b]
                        .priority
                        .get()
                        .cmp(&self.jobs[a].priority.get())
                        .then_with(|| a.cmp(&b))
                });
                let mut granted = false;
                for seq in candidates {
                    let windows = self.windows_for(&self.jobs[seq]);
                    // Parked behind a reservation on any consumed window
                    // (unless owner, or the promoted head this tick).
                    let mut parked_windows: Vec<ModelWindow> = Vec::new();
                    for (w, _, _) in &windows {
                        if let Some(res) = self.reservations.iter().find(|r| r.window == *w) {
                            if res.owner != seq && !promoted.contains(&(*w, seq)) {
                                parked_windows.push(*w);
                            }
                        }
                    }
                    if !parked_windows.is_empty() {
                        for w in parked_windows {
                            if let Some(res) = self.reservations.iter_mut().find(|r| r.window == w)
                            {
                                if !res.queue.contains(&seq) {
                                    res.queue.push_back(seq);
                                }
                            }
                        }
                        continue;
                    }
                    let weight = self.jobs[seq].weight;
                    let blocked = windows
                        .iter()
                        .find(|(w, cap, win)| self.usage(*w, *win, now) + weight > *cap);
                    if let Some(&(window, cap, win)) = blocked {
                        let until = self.expiry(window, cap, win, weight, now);
                        match self.reservations.iter_mut().find(|r| r.window == window) {
                            None => {
                                self.reservations.push(ModelReservation {
                                    window,
                                    owner: seq,
                                    queue: std::collections::VecDeque::new(),
                                    until,
                                });
                            }
                            Some(res) if res.owner == seq => {
                                res.until = until;
                            }
                            Some(_) => {
                                // Promoted head blocked by capacity
                                // after losing the tick: stays at the
                                // front of the queue (clean FIFO).
                            }
                        }
                        continue;
                    }
                    for (window, _, _) in &windows {
                        self.debits.push((*window, now, seq, weight, false));
                    }
                    self.jobs[seq].state = ModelJobState::InFlight;
                    self.reservations.retain(|res| res.owner != seq);
                    for res in &mut self.reservations {
                        res.queue.retain(|queued| *queued != seq);
                    }
                    grants.push(seq);
                    granted = true;
                    break;
                }
                if !granted {
                    break;
                }
            }
            grants
        }

        fn cancel(&mut self, seq: usize) {
            if self.jobs[seq].state == ModelJobState::Pending {
                self.jobs[seq].state = ModelJobState::Cancelled;
                self.reservations.retain(|res| res.owner != seq);
                for res in &mut self.reservations {
                    res.queue.retain(|queued| *queued != seq);
                }
            }
        }

        fn complete(&mut self, seq: usize, refund: bool) {
            if self.jobs[seq].state == ModelJobState::InFlight {
                self.jobs[seq].state = ModelJobState::Done;
                if refund {
                    for debit in &mut self.debits {
                        if debit.2 == seq {
                            debit.4 = true;
                        }
                    }
                }
            }
        }

        fn oldest_pending(&self) -> Option<usize> {
            self.jobs.iter().position(|job| job.state == ModelJobState::Pending)
        }
    }

    struct ModelCompare {
        prod: SchedulerState,
        model: ModelScheduler,
        prod_ids: Vec<JobId>,
    }

    impl ModelCompare {
        fn new(global: ModelWindowCfg, chat: ModelWindowCfg) -> Self {
            let to_limits = |cfg: ModelWindowCfg| match cfg {
                Some((cap, win)) => vec![WindowLimit::new(cap, win)],
                None => Vec::new(),
            };
            let prod = SchedulerState::new(
                OutboundLimits { global: to_limits(global), chat: to_limits(chat) },
                AgingPolicy { quantum: Duration::from_secs(3600), max_boost: u8::MAX },
            )
            .unwrap();
            Self { prod, model: ModelScheduler::new(global, chat), prod_ids: Vec::new() }
        }

        fn enqueue(
            &mut self,
            chat: Option<i64>,
            priority: OutboundPriority,
            weight: u32,
            now: Instant,
        ) -> usize {
            let scope = match chat {
                Some(id) => OutboundScope::Chat(OutboundChatKey::id(id)),
                None => OutboundScope::Global,
            };
            let seq = self.model.enqueue(chat, priority, weight);
            let job = fifo(
                &mut self.prod,
                OutboundMeta {
                    scope,
                    lane: None,
                    class: OutboundClass::new(0),
                    priority,
                    weight: NonZeroU32::new(weight).unwrap(),
                },
                now,
            );
            assert_eq!(self.prod_ids.len(), seq);
            self.prod_ids.push(job);
            seq
        }

        fn tick(&mut self, step: &str, now: Instant) {
            let prod_grants: Vec<usize> = self
                .prod
                .grant_ready(now)
                .iter()
                .map(|g| self.prod_ids.iter().position(|id| *id == g.job).unwrap())
                .collect();
            let model_grants = self.model.grant_ready(now);
            assert_eq!(prod_grants, model_grants, "{step}: grant order");
        }

        fn cancel(&mut self, seq: usize, now: Instant) {
            self.prod.cancel(self.prod_ids[seq], now);
            self.model.cancel(seq);
        }

        fn complete(&mut self, seq: usize, refund: bool, now: Instant) {
            let completion =
                if refund { OutboundCompletion::NoRequest } else { OutboundCompletion::Success };
            self.prod.complete(self.prod_ids[seq], completion, now, now);
            self.model.complete(seq, refund);
        }
    }

    fn model_limits(
        global_cap: u32,
        chat_cap: Option<u32>,
        win: Duration,
    ) -> (ModelWindowCfg, ModelWindowCfg) {
        (Some((global_cap, win)), chat_cap.map(|cap| (cap, win)))
    }

    #[test]
    fn bounded_model_priority_fifo_cancel_and_refund() {
        let win = Duration::from_secs(10);
        let (g, c) = model_limits(1, Some(1), win);
        let mut d = ModelCompare::new(g, c);
        let t0 = base();
        let a = d.enqueue(Some(1), OutboundPriority::NORMAL, 1, t0);
        let b = d.enqueue(Some(2), OutboundPriority::NORMAL, 1, t0);
        let cc = d.enqueue(Some(1), OutboundPriority::CRITICAL, 1, t0);
        let dd = d.enqueue(Some(2), OutboundPriority::CRITICAL, 1, t0);
        d.tick("t0: critical chat1 wins the single global slot", t0);
        assert_eq!(d.model.jobs[cc].state, ModelJobState::InFlight);
        assert_eq!(d.model.jobs[a].state, ModelJobState::Pending);

        d.cancel(b, t0);
        d.tick("t0 after cancel: budget still consumed by cc", t0);

        let t10 = t0 + win;
        d.tick("t10: debits expire, critical chat2 next", t10);
        assert_eq!(d.model.jobs[dd].state, ModelJobState::InFlight);

        // NoRequest completion refunds the debit: A fits immediately.
        d.complete(dd, true, t10);
        d.tick("t10 after refund: A grants", t10);
        assert_eq!(d.model.jobs[a].state, ModelJobState::InFlight);

        d.complete(a, false, t10);
        d.tick("t20: nothing pending", t10 + win);

        // Explicit debit/refund journal of the oracle.
        let journal: Vec<(ModelWindow, usize, bool)> =
            d.model.debits.iter().map(|(w, _, seq, _, r)| (*w, *seq, *r)).collect();
        assert_eq!(
            journal,
            vec![
                (ModelWindow::Global, cc, false),
                (ModelWindow::Chat(1), cc, false),
                (ModelWindow::Global, dd, true),
                (ModelWindow::Chat(2), dd, true),
                (ModelWindow::Global, a, false),
                (ModelWindow::Chat(1), a, false),
            ]
        );
    }

    #[test]
    fn bounded_model_reservation_owner_blocks_residual_capacity() {
        let win = Duration::from_secs(10);
        let (g, c) = model_limits(2, None, win);
        let mut d = ModelCompare::new(g, c);
        let t0 = base();
        let j1 = d.enqueue(Some(1), OutboundPriority::NORMAL, 1, t0);
        d.tick("j1 grants", t0);
        let j2 = d.enqueue(Some(1), OutboundPriority::NORMAL, 2, t0);
        // j2 needs 2 but only 1 is free: blocked and reserves the window.
        d.tick("heavy blocked reserves window", t0);
        let j3 = d.enqueue(Some(2), OutboundPriority::CRITICAL, 1, t0);
        // j3 (critical, would fit the residual slot) is held back by
        // the reservation: paced admission (tick between enqueues)
        // is what forms the reservation, as in the actor path.
        d.tick("critical held back by reservation", t0);
        assert_eq!(d.model.jobs[j1].state, ModelJobState::InFlight);
        assert_eq!(d.model.jobs[j2].state, ModelJobState::Pending);
        assert_eq!(d.model.jobs[j3].state, ModelJobState::Pending);

        // At expiry the promoted queue head (j3, CRITICAL) competes
        // with the reservation owner (j2, NORMAL) by priority and
        // wins the freed slot; the heavy job grants at the next
        // expiry. The reservation held j3 back only while the
        // window was full.
        let t10 = t0 + win;
        d.tick("t10: promoted critical head wins expiry", t10);
        assert_eq!(d.model.jobs[j3].state, ModelJobState::InFlight);
        assert_eq!(d.model.jobs[j2].state, ModelJobState::Pending);

        d.tick("t20: heavy reservation owner grants", t10 + win);
        assert_eq!(d.model.jobs[j2].state, ModelJobState::InFlight);

        let journal: Vec<(usize, u32)> =
            d.model.debits.iter().map(|(_, _, seq, weight, _)| (*seq, *weight)).collect();
        assert_eq!(journal, vec![(j1, 1), (j3, 1), (j2, 2)]);
    }

    #[test]
    fn bounded_model_boundary_expiry_is_exact() {
        let win = Duration::from_secs(10);
        let (g, c) = model_limits(2, Some(1), win);
        let mut d = ModelCompare::new(g, c);
        let t0 = base();
        let a = d.enqueue(Some(1), OutboundPriority::NORMAL, 1, t0);
        let b = d.enqueue(Some(1), OutboundPriority::NORMAL, 1, t0);
        let cc = d.enqueue(Some(2), OutboundPriority::NORMAL, 1, t0);
        d.tick("t0: A and C grant, B blocked by chat window", t0);
        assert_eq!(d.model.jobs[a].state, ModelJobState::InFlight);
        assert_eq!(d.model.jobs[cc].state, ModelJobState::InFlight);
        assert_eq!(d.model.jobs[b].state, ModelJobState::Pending);

        d.tick("t0+9s: not yet expired", t0 + Duration::from_secs(9));
        d.tick("t0+10s: exact expiry grants B", t0 + win);
        assert_eq!(d.model.jobs[b].state, ModelJobState::InFlight);
    }

    /// Reservation succession preserves FIFO among equal priorities
    /// (#373, fixed separately): four NORMAL chat-1 jobs on cap-1
    /// global+chat windows grant [0,1,2,3]. Before the fix the
    /// promoted head was re-parked behind job 3 by the re-armed
    /// reservation, yielding [0,1,3,2] in production vs [0,1,2,3]
    /// in the oracle.
    #[test]
    fn bounded_model_reservation_succession_preserves_fifo() {
        let win = Duration::from_secs(10);
        let (g, c) = model_limits(1, Some(1), win);
        let t0 = base();

        let mut prod = ModelCompare::new(g, c);
        let mut model_only = ModelScheduler::new(g, c);
        let mut prod_grants: Vec<(Instant, usize)> = Vec::new();
        let mut model_grants: Vec<usize> = Vec::new();
        for offset in [0u64, 10, 20, 30] {
            let now = t0 + Duration::from_secs(offset);
            if offset == 0 {
                for _ in 0..4 {
                    prod.enqueue(Some(1), OutboundPriority::NORMAL, 1, now);
                    model_only.enqueue(Some(1), OutboundPriority::NORMAL, 1);
                    let p: Vec<usize> = prod
                        .prod
                        .grant_ready(now)
                        .iter()
                        .map(|gr| prod.prod_ids.iter().position(|id| *id == gr.job).unwrap())
                        .collect();
                    prod_grants.extend(p.iter().map(|&seq| (now, seq)));
                    model_grants.extend(model_only.grant_ready(now));
                }
            } else {
                let p: Vec<usize> = prod
                    .prod
                    .grant_ready(now)
                    .iter()
                    .map(|gr| prod.prod_ids.iter().position(|id| *id == gr.job).unwrap())
                    .collect();
                prod_grants.extend(p.iter().map(|&seq| (now, seq)));
                model_grants.extend(model_only.grant_ready(now));
            }
        }
        let prod_seqs: Vec<usize> = prod_grants.iter().map(|(_, seq)| *seq).collect();
        assert_eq!(prod_seqs, vec![0, 1, 2, 3], "production reservation succession");
        assert_eq!(model_grants, vec![0, 1, 2, 3], "oracle FIFO within priority");
    }

    #[derive(Clone, Copy, Debug)]
    enum BoundedOp {
        EnqueueNormalChat1,
        EnqueueCriticalChat2,
        Tick10,
        CancelOldestPending,
        // Ported audit safety replay only: excluded from the depth-6
        // enumeration alphabet below (its replay returns early), driven
        // by bounded_safety_liveness_full_alphabet instead.
        CompleteOldestGrantedNoRequest,
    }

    #[test]
    fn bounded_model_enumerates_depth6_traces() {
        // Exhaustive replay of all op sequences up to depth 6 over a
        // 4-op alphabet in the cap-1 subspace (no lanes/classes/
        // penalties/weights>1), comparing grant order after each op.
        // Bounds: 2 chats, 2 priorities, global+chat rolling 1/10s.
        fn replay(ops: &[BoundedOp]) -> Result<(), String> {
            let win = Duration::from_secs(10);
            let (g, c) = model_limits(1, Some(1), win);
            let mut d = ModelCompare::new(g, c);
            let t0 = base();
            let mut now = t0;
            for (i, op) in ops.iter().enumerate() {
                let step = format!("op#{i} {op:?} in {ops:?}");
                // Subdomain bound: at most 2 pending jobs. Reservation
                // succession (owner plus two parked jobs = 3 pending)
                // is covered by the dedicated trace above instead.
                let pending =
                    d.model.jobs.iter().filter(|job| job.state == ModelJobState::Pending).count();
                match op {
                    BoundedOp::EnqueueNormalChat1 => {
                        if pending >= 2 {
                            return Ok(());
                        }
                        d.enqueue(Some(1), OutboundPriority::NORMAL, 1, now);
                    }
                    BoundedOp::EnqueueCriticalChat2 => {
                        if pending >= 2 {
                            return Ok(());
                        }
                        d.enqueue(Some(2), OutboundPriority::CRITICAL, 1, now);
                    }
                    BoundedOp::Tick10 => {
                        now += win;
                    }
                    BoundedOp::CancelOldestPending => {
                        if let Some(seq) = d.model.oldest_pending() {
                            d.cancel(seq, now);
                        }
                    }
                    BoundedOp::CompleteOldestGrantedNoRequest => return Ok(()),
                }
                let prod_grants: Vec<usize> = d
                    .prod
                    .grant_ready(now)
                    .iter()
                    .map(|gr| d.prod_ids.iter().position(|id| *id == gr.job).unwrap())
                    .collect();
                let model_grants = d.model.grant_ready(now);
                if prod_grants != model_grants {
                    return Err(format!(
                        "{step}: prod grants {prod_grants:?} != model {model_grants:?}"
                    ));
                }
            }
            Ok(())
        }

        fn enumerate(prefix: &mut Vec<BoundedOp>, depth: usize, failures: &mut Vec<String>) {
            if !prefix.is_empty() {
                if let Err(trace) = replay(prefix) {
                    failures.push(trace);
                }
            }
            if depth == 0 {
                return;
            }
            for op in [
                BoundedOp::EnqueueNormalChat1,
                BoundedOp::EnqueueCriticalChat2,
                BoundedOp::Tick10,
                BoundedOp::CancelOldestPending,
            ] {
                prefix.push(op);
                enumerate(prefix, depth - 1, failures);
                prefix.pop();
            }
        }

        let mut failures = Vec::new();
        enumerate(&mut Vec::new(), 6, &mut failures);
        assert!(
            failures.is_empty(),
            "{} diverging traces; shortest: {:?}",
            failures.len(),
            failures.first()
        );
    }

    #[test]
    fn idle_class_chat_windows_are_reclaimed_like_ordinary_ones() {
        let class = OutboundClass::new(3);
        let mut s = SchedulerState::new_with_class_limits(
            limits(100),
            OutboundClassLimits {
                global: vec![],
                chat: vec![OutboundClassWindowLimit::new(class, 1, Duration::from_secs(60))],
            },
            aging(),
        )
        .unwrap();
        let t0 = base();
        let key = (OutboundChatKey::id(1), class);
        let scoped = |priority| {
            meta_with_class(OutboundScope::Chat(OutboundChatKey::id(1)), None, priority, 3)
        };
        let a = fifo(&mut s, scoped(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        assert!(s.class_chat_window_sets.contains_key(&key));

        // Live debit history is preserved: a second job in the same
        // chat/class stays blocked for the whole 60s window, across
        // ordinary polls that prune idle state.
        let b = fifo(&mut s, scoped(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0 + Duration::from_secs(59)).is_empty());
        assert!(s.class_chat_window_sets.contains_key(&key));

        // After expiry the set is reclaimed by the same prune path as
        // ordinary chat windows, and the queued job is admitted.
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(61))), vec![b]);
        // (B's own grant re-creates the set with fresh history; complete
        // it as a no-request refund-adjacent success and let the window
        // expire again.)
        assert!(s.class_chat_window_sets.contains_key(&key));
        assert!(s.grant_ready(t0 + Duration::from_secs(122)).is_empty());
        assert!(
            !s.class_chat_window_sets.contains_key(&key),
            "expired class chat window reclaimed"
        );
        assert!(!s.chat_window_sets.contains_key(&OutboundChatKey::id(1)));
    }

    #[test]
    fn class_chat_window_is_removed_on_idle_refund_completion() {
        let class = OutboundClass::new(3);
        let mut s = SchedulerState::new_with_class_limits(
            limits(100),
            OutboundClassLimits {
                global: vec![],
                chat: vec![OutboundClassWindowLimit::new(class, 1, Duration::from_secs(60))],
            },
            aging(),
        )
        .unwrap();
        let t0 = base();
        let key = (OutboundChatKey::id(1), class);
        let a = fifo(
            &mut s,
            meta_with_class(
                OutboundScope::Chat(OutboundChatKey::id(1)),
                None,
                OutboundPriority::NORMAL,
                3,
            ),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        assert!(s.class_chat_window_sets.contains_key(&key));
        // A NoRequest completion refunds the debit; with no history left
        // the class set is removed immediately, like the ordinary set.
        s.complete(a, OutboundCompletion::NoRequest, t0, t0);
        assert!(!s.class_chat_window_sets.contains_key(&key));
        assert!(!s.chat_window_sets.contains_key(&OutboundChatKey::id(1)));
    }

    #[test]
    fn class_chat_refund_preserves_another_live_debit() {
        let class = OutboundClass::new(3);
        let mut s = SchedulerState::new_with_class_limits(
            limits(100),
            OutboundClassLimits {
                global: vec![],
                chat: vec![OutboundClassWindowLimit::new(class, 2, Duration::from_secs(60))],
            },
            aging(),
        )
        .unwrap();
        let t0 = base();
        let chat = OutboundChatKey::id(1);
        let scoped = || {
            meta_with_class(OutboundScope::Chat(chat.clone()), None, OutboundPriority::NORMAL, 3)
        };
        let a = fifo(&mut s, scoped(), t0);
        let b = fifo(&mut s, scoped(), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a, b]);
        // Refund A, but B still consumes one of the two class/chat slots.
        s.complete(a, OutboundCompletion::NoRequest, t0, t0);
        assert!(s.class_chat_window_sets.contains_key(&(chat.clone(), class)));
        let c = fifo(&mut s, scoped(), t0);
        let d = fifo(&mut s, scoped(), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![c]);
        assert!(s.grant_ready(t0 + Duration::from_secs(59)).is_empty());
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(60))), vec![d]);
    }

    #[test]
    fn bounded_lane_state_survives_cancelling_last_pending_while_permits_active() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let lane = Some(lane_key);
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let mode = OutboundLaneMode::BoundedOrderedStart(std::num::NonZeroUsize::new(2).unwrap());
        let enqueue = |s: &mut SchedulerState| {
            s.enqueue_with_lane_mode(
                meta(chat.clone(), lane, OutboundPriority::NORMAL),
                mode,
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                None,
                t0,
            )
            .unwrap()
            .job
        };
        let a = enqueue(&mut s);
        let b = enqueue(&mut s);
        let c = enqueue(&mut s);
        let d = enqueue(&mut s);
        // Two bounded permits granted; C and D remain pending.
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a, b]);
        assert_eq!(s.lanes[&lane_key].in_flight_count, 2);

        // Cancel the last pending entries while both permits are active.
        // Their stale pending entries are drained lazily by the next
        // lane-head push.
        s.cancel(c, t0);
        s.cancel(d, t0);

        // Completing A triggers the drain: pending becomes empty, but B
        // is still in flight, so the lane state (and its active count)
        // must be retained.
        s.complete(a, OutboundCompletion::Success, t0, t0);
        let state = s.lanes.get(&lane_key).expect("bounded lane retained while a permit is active");
        assert_eq!(state.in_flight_count, 1);
        assert!(state.pending.is_empty());

        // The bound is still enforced against the forgotten-permit bug:
        // only one of E/F may be granted while B occupies a permit.
        let e = enqueue(&mut s);
        let f = enqueue(&mut s);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![e]);
        assert_eq!(s.lanes[&lane_key].in_flight_count, 2);

        // Out-of-order completions: E first, then the long-lived B. Each
        // completion frees exactly one slot, in FIFO order.
        s.complete(e, OutboundCompletion::Success, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![f]);
        s.complete(b, OutboundCompletion::Success, t0, t0);
        s.complete(f, OutboundCompletion::Success, t0, t0);
        assert!(!s.lanes.contains_key(&lane_key), "idle lane reclaimed after last permit");

        // Lane reuse after full drain starts cleanly.
        let g = enqueue(&mut s);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![g]);
    }

    fn exact_stale_count(s: &SchedulerState) -> usize {
        s.candidates.iter().filter(|key| !s.candidate_key_is_current(key)).count()
    }

    #[test]
    fn cancelling_a_blocked_job_without_candidate_entry_does_not_inflate_stale_counter() {
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        // B cannot be admitted (window full): it sleeps in the blocked
        // heap with no candidate entry outstanding.
        assert!(s.grant_ready(t0).is_empty());
        assert!(s.jobs[&b].in_blocked_heap);
        assert!(!s.jobs[&b].in_candidate_heap);
        let before = s.stale_candidates;
        s.cancel(b, t0);
        assert_eq!(s.stale_candidates, before, "no candidate entry, no stale candidate");
    }

    #[test]
    fn compaction_resets_stale_counter_without_retriggering() {
        let mut s = scheduler(
            limits(1),
            AgingPolicy { quantum: Duration::from_millis(1), max_boost: u8::MAX },
        );
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let j = fifo(&mut s, global(OutboundPriority::LOWEST), t0);
        // Aging promotion pushes a fresh entry for J alongside the
        // original one; the original is now an obsolete key for a
        // still-live job. (Driving promotion directly freezes that
        // moment: a full grant_ready would pop and discard the old
        // entry in the same pass.)
        s.promote_aging(t0 + Duration::from_millis(5));
        assert!(s.jobs.contains_key(&j));
        assert_eq!(s.candidates.len(), 2);
        assert_eq!(exact_stale_count(&s), 1);
        // Pile up cancelled entries so compaction triggers.
        for _ in 0..3 {
            let d = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
            s.cancel(d, t0);
        }
        assert!(s.stale_candidates * 2 > s.candidates.len());
        s.compact_candidate_heap_if_needed();
        // Retention is liveness-based: both of J's entries stay (job is
        // live), cancelled entries are gone. The trigger counter resets
        // to zero (retained obsolete keys are not recounted), so an
        // immediate second compaction is a no-op instead of a rebuild
        // loop on every enqueue.
        assert_eq!(s.candidates.len(), 2);
        assert_eq!(s.stale_candidates, 0);
        let heap_len = s.candidates.len();
        s.compact_candidate_heap_if_needed();
        assert_eq!(s.candidates.len(), heap_len);
        // And J is still grantable once the window frees: no valid
        // candidate was discarded by compaction.
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(2))), vec![j]);
    }

    #[test]
    fn stale_counter_resets_after_compaction_across_churn() {
        let mut s = scheduler(
            limits(100),
            AgingPolicy { quantum: Duration::from_millis(1), max_boost: u8::MAX },
        );
        let t0 = base();
        let mut pending = Vec::new();
        for _ in 0..6 {
            pending.push(fifo(&mut s, global(OutboundPriority::LOWEST), t0));
        }
        s.cancel(pending.remove(0), t0);
        s.cancel(pending.remove(2), t0);
        // Aging promotion supersedes entries; grant some, block none.
        let _ = s.grant_ready(t0 + Duration::from_millis(3));
        for job in pending.drain(..) {
            // Granted jobs are no longer in the waiting map; cancelling
            // their ids is a no-op in `remove_waiting`.
            s.cancel(job, t0);
        }
        // Compaction resets the trigger counter (retained obsolete
        // keys of live jobs are not recounted — see
        // `compact_candidate_heap_if_needed`).
        s.stale_candidates = s.candidates.len() + 1; // force the trigger
        s.compact_candidate_heap_if_needed();
        assert_eq!(s.stale_candidates, 0);
        assert!(s.candidates.iter().all(|key| reference_alive(key.reference, &s.jobs, &s.lanes)));
    }
    fn assert_rearm_extends<M>(mut s: SchedulerState, make: M, target: WindowRef)
    where
        M: Fn(u32, OutboundPriority) -> OutboundMeta,
    {
        let t0 = base();
        let enq = |s: &mut SchedulerState, weight: u32, prio: OutboundPriority| {
            s.enqueue(
                OutboundMeta { weight: NonZeroU32::new(weight).unwrap(), ..make(weight, prio) },
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                None,
                t0,
            )
            .unwrap()
            .job
        };
        let _ = enq;
        // A (weight 1) occupies one unit of the cap-3 window.
        let a = enq(&mut s, 1, OutboundPriority::NORMAL);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        // Heavy (weight 3) cannot fit alongside A: it reserves the
        // target window until A's debit expires at t0+60.
        let heavy = enq(&mut s, 3, OutboundPriority::NORMAL);
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(
            s.reservations.get(&target).and_then(|r| r.owner),
            Some(CandidateRef::Job(heavy))
        );
        assert_eq!(s.reservations[&target].until, t0 + Duration::from_secs(60));
        // Light parks behind the reservation.
        let light = enq(&mut s, 1, OutboundPriority::HIGHEST);
        assert!(s.grant_ready(t0).is_empty());
        assert!(s.reservations[&target].queue.contains(&CandidateRef::Job(light)));

        // Refund A just before the old deadline; Heavy is granted at
        // t0+59 and debits 3 units then. The post-grant rearm must
        // extend the reservation to the fresh debit's freeing instant
        // (t0+119), computed against post-debit state.
        s.complete(
            a,
            OutboundCompletion::NoRequest,
            t0 + Duration::from_secs(59),
            t0 + Duration::from_secs(59),
        );
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(59))), vec![heavy]);
        assert_eq!(
            s.reservations[&target].until,
            t0 + Duration::from_secs(119),
            "rearm must extend {target:?} against post-grant debit"
        );
        // Light stays held past the original deadline.
        assert!(s.grant_ready(t0 + Duration::from_secs(61)).is_empty());
    }

    #[test]
    fn rearm_after_grant_extends_each_applicable_window_family() {
        let chat1 = OutboundScope::Chat(OutboundChatKey::id(1));
        // Global (control family; already worked before the fix).
        assert_rearm_extends(
            scheduler(
                OutboundLimits {
                    global: vec![WindowLimit::new(3, Duration::from_secs(60))],
                    chat: vec![],
                },
                aging(),
            ),
            |_, prio| global(prio),
            WindowRef::Global,
        );
        // Class-global.
        assert_rearm_extends(
            SchedulerState::new_with_class_limits(
                OutboundLimits {
                    global: vec![WindowLimit::new(100, Duration::from_secs(60))],
                    chat: vec![],
                },
                OutboundClassLimits {
                    global: vec![OutboundClassWindowLimit::new(
                        OutboundClass::new(7),
                        3,
                        Duration::from_secs(60),
                    )],
                    chat: vec![],
                },
                aging(),
            )
            .unwrap(),
            |_, prio| meta_with_class(OutboundScope::Global, None, prio, 7),
            WindowRef::ClassGlobal(OutboundClass::new(7)),
        );
        // Chat.
        assert_rearm_extends(
            scheduler(
                OutboundLimits {
                    global: vec![WindowLimit::new(100, Duration::from_secs(60))],
                    chat: vec![WindowLimit::new(3, Duration::from_secs(60))],
                },
                aging(),
            ),
            |_, prio| meta(chat1.clone(), None, prio),
            WindowRef::Chat(OutboundChatKey::id(1)),
        );
        // Class-chat.
        assert_rearm_extends(
            SchedulerState::new_with_class_limits(
                OutboundLimits {
                    global: vec![WindowLimit::new(100, Duration::from_secs(60))],
                    chat: vec![WindowLimit::new(100, Duration::from_secs(60))],
                },
                OutboundClassLimits {
                    global: vec![],
                    chat: vec![OutboundClassWindowLimit::new(
                        OutboundClass::new(7),
                        3,
                        Duration::from_secs(60),
                    )],
                },
                aging(),
            )
            .unwrap(),
            |_, prio| meta_with_class(chat1.clone(), None, prio, 7),
            WindowRef::ClassChat(OutboundChatKey::id(1), OutboundClass::new(7)),
        );
    }

    #[test]
    fn reserved_candidate_parks_in_blocking_window_not_its_own_reservation() {
        let class_a = OutboundClass::new(1);
        let mut s = SchedulerState::new_with_class_limits(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(60))],
                chat: vec![WindowLimit::new(2, Duration::from_secs(60))],
            },
            OutboundClassLimits {
                global: vec![OutboundClassWindowLimit::new(class_a, 2, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        )
        .unwrap();
        let t0 = base();
        let chat1 = OutboundScope::Chat(OutboundChatKey::id(1));
        // C0 fills the chat window; A0 takes one class-A global unit.
        let c0 =
            fifo(&mut s, meta_with_class(chat1.clone(), None, OutboundPriority::NORMAL, 2), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![c0]);
        let a0 = fifo(
            &mut s,
            meta_with_class(OutboundScope::Global, None, OutboundPriority::NORMAL, 1),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a0]);
        // H (chat, class A, weight 2) reserves the class-A global window.
        let h = s
            .enqueue(
                OutboundMeta {
                    weight: NonZeroU32::new(2).unwrap(),
                    ..meta_with_class(chat1.clone(), None, OutboundPriority::NORMAL, 1)
                },
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                None,
                t0,
            )
            .unwrap()
            .job;
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(
            s.reservations.get(&WindowRef::ClassGlobal(class_a)).and_then(|r| r.owner),
            Some(CandidateRef::Job(h))
        );
        // K (chat, class B, weight 2) reserves the chat window.
        let k = s
            .enqueue(
                OutboundMeta {
                    weight: NonZeroU32::new(2).unwrap(),
                    ..meta_with_class(chat1.clone(), None, OutboundPriority::NORMAL, 2)
                },
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                None,
                t0,
            )
            .unwrap()
            .job;
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(
            s.reservations.get(&WindowRef::Chat(OutboundChatKey::id(1))).and_then(|r| r.owner),
            Some(CandidateRef::Job(k))
        );
        // Refunding A0 re-arms H as a candidate while its own class-global
        // reservation is still active. Admission exempts H there but the
        // chat reservation (owned by K) produces Reserved: H must park in
        // the chat queue, not in its own class-global queue.
        s.complete(a0, OutboundCompletion::NoRequest, t0, t0);
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(s.jobs[&h].parked_in, Some(WindowRef::Chat(OutboundChatKey::id(1))));
        let chat_queue = &s.reservations[&WindowRef::Chat(OutboundChatKey::id(1))].queue;
        assert!(chat_queue.contains(&CandidateRef::Job(h)));
        let own_queue = &s.reservations[&WindowRef::ClassGlobal(class_a)].queue;
        assert!(!own_queue.contains(&CandidateRef::Job(h)));
    }

    #[test]
    fn reservation_succession_preserves_fifo_for_equal_priority() {
        // #373 minimal trace: paced admission (tick after each
        // enqueue, as the actor does) of four NORMAL chat-1 jobs on
        // cap-1 global+chat windows. Job 0 grants, job 1 blocks and
        // reserves, jobs 2/3 park. FIFO within equal priority must
        // hold across reservation successions: [0, 1, 2, 3]. Before
        // the promoted-head re-park fix, the promoted head
        // was re-parked behind job 3 and grants were [0, 1, 3, 2].
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let mut expected: Vec<Vec<JobId>> = Vec::new();
        let mut ids = Vec::new();
        for _ in 0..4 {
            let job = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
            ids.push(job);
            expected.push(jobs(&s.grant_ready(t0)));
        }
        assert_eq!(expected, vec![vec![ids[0]], vec![], vec![], vec![]]);

        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t1)), vec![ids[1]]);
        let t2 = t1 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t2)), vec![ids[2]]);
        let t3 = t2 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t3)), vec![ids[3]]);
    }

    #[test]
    fn reservation_promoted_head_competes_by_priority_at_expiry() {
        // Heavy reservation owner keeps the window while full; at
        // expiry the promoted queue head (CRITICAL) competes by
        // priority and wins the freed slot, the heavy job grants at
        // the next expiry. Ownership transfer at promotion must not
        // change this ordering.
        let limits = OutboundLimits {
            global: vec![WindowLimit::new(2, Duration::from_secs(1))],
            chat: Vec::new(),
        };
        let mut s = scheduler(limits, aging());
        let t0 = base();
        let weighted =
            |scope: OutboundScope, priority: OutboundPriority, weight: u32| OutboundMeta {
                scope,
                lane: None,
                class: OutboundClass::new(0),
                priority,
                weight: NonZeroU32::new(weight).unwrap(),
            };
        let j1 = fifo(
            &mut s,
            weighted(OutboundScope::Chat(OutboundChatKey::id(1)), OutboundPriority::NORMAL, 1),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![j1]);
        let j2 = fifo(
            &mut s,
            weighted(OutboundScope::Chat(OutboundChatKey::id(1)), OutboundPriority::NORMAL, 2),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), Vec::<JobId>::new());
        let j3 = fifo(
            &mut s,
            weighted(OutboundScope::Chat(OutboundChatKey::id(2)), OutboundPriority::CRITICAL, 1),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), Vec::<JobId>::new());

        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t1)), vec![j3]);
        let t2 = t1 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t2)), vec![j2]);
    }

    #[test]
    fn reservation_succession_with_lane_head_preserves_fifo() {
        // Lane variant of the succession trace (#373 review): a lane
        // owner blocks, a lane-less job parks, the lane's next head
        // arrives after the owner grants. FIFO across the succession
        // must hold ([a1, a2, b1, b2]); the promoted set is pass-local,
        // so no stale lane reference can re-park a later lane job
        // ahead of the parked queue.
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let lane = Some(OutboundLaneKey(7));
        let a1 = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a1]);
        // Serial lanes hold their lock until completion.
        s.complete(a1, OutboundCompletion::Success, t0, t0);
        let a2 = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), Vec::<JobId>::new());
        let b1 = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), Vec::<JobId>::new());

        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t1)), vec![a2]);
        s.complete(a2, OutboundCompletion::Success, t1, t1);
        let b2 = fifo(&mut s, meta(chat.clone(), lane, OutboundPriority::NORMAL), t1);
        assert_eq!(jobs(&s.grant_ready(t1)), Vec::<JobId>::new());

        let t2 = t1 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t2)), vec![b1]);
        s.complete(b1, OutboundCompletion::Success, t2, t2);
        let t3 = t2 + Duration::from_secs(1);
        assert_eq!(jobs(&s.grant_ready(t3)), vec![b2]);
    }

    #[test]
    fn enqueue_weight_fit_matrix_matches_canonical_policy() {
        let w = |capacity: u32| WindowLimit::new(capacity, Duration::from_secs(60));
        let wk = |capacity: u32, kind: WindowChatKind| {
            WindowLimit::for_chat_kind(capacity, Duration::from_secs(60), kind)
        };
        let cw = |class: u64, capacity: u32| {
            OutboundClassWindowLimit::new(
                OutboundClass::new(class),
                capacity,
                Duration::from_secs(60),
            )
        };
        let regular = OutboundScope::Chat(OutboundChatKey::id(5));
        let channel = OutboundScope::Chat(OutboundChatKey::id(-1001234567890));

        // (name, global, class-global, chat, class-chat, scope, class, weight, expected
        // capacity)
        type FitCase = (
            &'static str,
            Vec<WindowLimit>,
            Vec<OutboundClassWindowLimit>,
            Vec<WindowLimit>,
            Vec<OutboundClassWindowLimit>,
            OutboundScope,
            u64,
            u32,
            Option<u32>,
        );
        let cases: Vec<FitCase> = vec![
            (
                "zero capacity is a pause, not a failure",
                vec![w(0)],
                vec![],
                vec![],
                vec![],
                OutboundScope::Global,
                0,
                3,
                None,
            ),
            (
                "equality fits",
                vec![w(2)],
                vec![],
                vec![],
                vec![],
                OutboundScope::Global,
                0,
                2,
                None,
            ),
            (
                "global too small",
                vec![w(1)],
                vec![],
                vec![],
                vec![],
                OutboundScope::Global,
                0,
                2,
                Some(1),
            ),
            (
                "global reported before class-global",
                vec![w(2)],
                vec![cw(7, 1)],
                vec![],
                vec![],
                OutboundScope::Global,
                7,
                3,
                Some(2),
            ),
            (
                "class-global too small",
                vec![w(100)],
                vec![cw(7, 1)],
                vec![],
                vec![],
                OutboundScope::Global,
                7,
                2,
                Some(1),
            ),
            (
                "class-global mismatch ignored",
                vec![w(100)],
                vec![cw(8, 1), cw(7, 100)],
                vec![],
                vec![],
                OutboundScope::Global,
                7,
                2,
                None,
            ),
            (
                "chat kind mismatch ignored",
                vec![w(100)],
                vec![],
                vec![wk(1, WindowChatKind::NonChannel)],
                vec![],
                channel.clone(),
                0,
                2,
                None,
            ),
            (
                "chat kind match applies",
                vec![w(100)],
                vec![],
                vec![wk(1, WindowChatKind::NonChannel)],
                vec![],
                regular.clone(),
                0,
                2,
                Some(1),
            ),
            (
                "chat reported before class-chat",
                vec![w(100)],
                vec![],
                vec![w(2)],
                vec![cw(7, 1)],
                regular.clone(),
                7,
                3,
                Some(2),
            ),
            (
                "class-chat too small",
                vec![w(100)],
                vec![],
                vec![w(100)],
                vec![cw(7, 1)],
                regular.clone(),
                7,
                2,
                Some(1),
            ),
            (
                "class-chat mismatch ignored",
                vec![w(100)],
                vec![],
                vec![w(100)],
                vec![cw(8, 1)],
                regular.clone(),
                7,
                2,
                None,
            ),
            (
                "global scope ignores chat windows",
                vec![w(100)],
                vec![],
                vec![w(1)],
                vec![],
                OutboundScope::Global,
                0,
                2,
                None,
            ),
        ];

        for (name, global, class_global, chat, class_chat, scope, class, weight, expected) in cases
        {
            let mut s = SchedulerState::new_with_class_limits(
                OutboundLimits { global, chat },
                OutboundClassLimits { global: class_global, chat: class_chat },
                aging(),
            )
            .unwrap();
            let t0 = base();
            let meta = OutboundMeta {
                weight: NonZeroU32::new(weight).unwrap(),
                ..meta_with_class(scope.clone(), None, OutboundPriority::NORMAL, class)
            };
            let outcome = s.enqueue(meta, OutboundEnqueueMode::Fifo, usize::MAX, None, t0);
            match (expected, outcome) {
                (None, Ok(_)) => {}
                (
                    Some(capacity),
                    Err(EnqueueError::WeightExceedsWindow {
                        scope: err_scope,
                        weight: err_weight,
                        capacity: err_capacity,
                    }),
                ) => {
                    assert_eq!(err_scope, scope, "{name}");
                    assert_eq!(err_weight.get(), weight, "{name}");
                    assert_eq!(err_capacity, capacity, "{name}");
                }
                (expected, outcome) => {
                    panic!("{name}: expected capacity {expected:?}, got {outcome:?}")
                }
            }
        }
    }

    #[test]
    fn settings_update_weight_fit_agrees_with_enqueue_policy() {
        let t0 = base();
        let regular = OutboundScope::Chat(OutboundChatKey::id(5));
        let channel = OutboundScope::Chat(OutboundChatKey::id(-1001234567890));
        let build = |scope: OutboundScope, class: u64, weight: u32| {
            let mut s = scheduler(limits(100), aging());
            let meta = OutboundMeta {
                weight: NonZeroU32::new(weight).unwrap(),
                ..meta_with_class(scope, None, OutboundPriority::NORMAL, class)
            };
            let job = s.enqueue(meta, OutboundEnqueueMode::Fifo, usize::MAX, None, t0).unwrap().job;
            (s, job)
        };

        // Ordinary update: global too small rejects atomically.
        let (mut s, job) = build(regular.clone(), 7, 2);
        let before = s.global_limits().to_vec();
        assert!(matches!(
            s.set_limits(
                OutboundLimits {
                    global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                    chat: vec![],
                },
                t0,
            ),
            Err(SchedulerConfigError::PendingWeightExceedsWindow { weight: 2, capacity: 1, .. })
        ));
        assert_eq!(s.global_limits(), before.as_slice());
        assert_eq!(jobs(&s.grant_ready(t0)), vec![job], "old limits still admit after rejection");

        // Ordinary update: kind-mismatched chat window does not apply.
        let (mut s, job) = build(channel.clone(), 0, 2);
        assert!(s
            .set_limits(
                OutboundLimits {
                    global: vec![WindowLimit::new(100, Duration::from_secs(60))],
                    chat: vec![WindowLimit::for_chat_kind(
                        1,
                        Duration::from_secs(60),
                        WindowChatKind::NonChannel,
                    )],
                },
                t0,
            )
            .is_ok());
        assert_eq!(jobs(&s.grant_ready(t0)), vec![job]);

        // Ordinary update: equality fits; zero capacity pauses (update ok).
        let (mut s, _job) = build(regular.clone(), 0, 2);
        assert!(s
            .set_limits(
                OutboundLimits {
                    global: vec![WindowLimit::new(2, Duration::from_secs(60))],
                    chat: vec![],
                },
                t0,
            )
            .is_ok());
        let (mut s2, _job2) = build(regular.clone(), 0, 2);
        assert!(s2
            .set_limits(
                OutboundLimits {
                    global: vec![WindowLimit::new(0, Duration::from_secs(60))],
                    chat: vec![],
                },
                t0,
            )
            .is_ok());
        assert!(s2.grant_ready(t0).is_empty(), "zero-capacity update pauses like enqueue");

        // Class update: class-global too small rejects atomically.
        let (mut s, job) = build(regular.clone(), 7, 2);
        assert!(matches!(
            s.set_class_limits(
                OutboundClassLimits {
                    global: vec![OutboundClassWindowLimit::new(
                        OutboundClass::new(7),
                        1,
                        Duration::from_secs(60),
                    )],
                    chat: vec![],
                },
                t0,
            ),
            Err(SchedulerConfigError::PendingWeightExceedsWindow { weight: 2, capacity: 1, .. })
        ));
        assert!(s.class_limits().global.is_empty());
        assert_eq!(jobs(&s.grant_ready(t0)), vec![job]);
    }

    // ---- Ported audit oracles from the pre-reconciliation branch ----
    // (safety/liveness replay + B3R-08 refund regressions; adapted to the
    // canonical next scheduler. See docs/audit/reconciliation-next-5b7553e2.md.)
    #[test]
    fn refund_releases_reservation_for_queued_head_immediately() {
        // Audit B3R-08 regression (minimal prod trace [E,E,E,C,C] from
        // the model alphabet expansion): each NoRequest refund frees
        // the window, so the reservation deadline derived from the
        // refunded debit must be invalidated — the owner (then the
        // queued head) proceeds on the same tick instead of waiting
        // for the original expiry. FIFO/priority policy unchanged.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(1))],
                chat: vec![WindowLimit::new(1, Duration::from_secs(10))],
            },
            aging(),
        );
        let t0 = base();
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let b = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, meta(chat, None, OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty()); // b reserves, c parks

        s.complete(a, OutboundCompletion::NoRequest, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]); // refunded slot goes to owner now

        s.complete(b, OutboundCompletion::NoRequest, t0, t0);
        // Completion of the reservation owner releases the hold and
        // wakes the queued head as a candidate: grantable immediately
        // on this same tick (no waiting for the original expiry).
        assert_eq!(jobs(&s.grant_ready(t0)), vec![c]);
    }

    #[test]
    fn refund_recomputes_ownerless_reservation_from_live_queue_head() {
        // Audit B3R-08 review residuals: `owner == None` reservations
        // and stale (cancelled) FIFO heads must still get their
        // deadline recomputed on refund, from the first LIVE queued ref.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(100, Duration::from_secs(1))],
                chat: vec![WindowLimit::new(1, Duration::from_secs(10))],
            },
            aging(),
        );
        let t0 = base();
        let chat = OutboundScope::Chat(OutboundChatKey::id(1));
        let a = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let b = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        let d = fifo(&mut s, meta(chat.clone(), None, OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty()); // b reserves, c+d park
        let window = WindowRef::Chat(OutboundChatKey::id(1));
        // Ownerless reservation with a stale (cancelled) queue front.
        s.cancel(c, t0);
        s.reservations.get_mut(&window).unwrap().owner = None;
        assert!(s.reservations[&window].until > t0);

        s.complete(a, OutboundCompletion::NoRequest, t0, t0);

        assert_eq!(
            s.reservations[&window].until, t0,
            "ownerless reservation must recompute from live head d after refund"
        );
        assert_eq!(s.next_deadline(t0), SchedulerWakeup::Immediate);
        let _ = (b, d);
    }

    #[test]
    fn refund_recomputes_ownerless_global_reservation_from_present_set() {
        // Present-set branch of the B3R-08 recompute (review coverage
        // note): global window set always exists; ownerless
        // reservation recomputes `until` via earliest_for after refund.
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let _b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty()); // b reserves global, c parks
        let window = WindowRef::Global;
        s.reservations.get_mut(&window).unwrap().owner = None;
        let until_before = s.reservations[&window].until;
        assert!(until_before > t0);

        s.complete(a, OutboundCompletion::NoRequest, t0, t0);

        assert_eq!(
            s.reservations[&window].until, t0,
            "present-set recompute must pull until to now after refund frees capacity"
        );
        assert_eq!(s.next_deadline(t0), SchedulerWakeup::Immediate);
        // Hunt H9: the successor becomes owner and leaves the queue
        // (owner and queued head are distinct, as in the grant pass).
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Job(c)));
        assert!(
            !s.reservations[&window].queue.contains(&CandidateRef::Job(c)),
            "recompute successor must not remain queued behind itself"
        );
    }

    #[test]
    fn refund_successor_owner_backlink_releases_on_cancel() {
        // Maintainer scenario: refund assigns the live queued head as
        // the new reservation owner; cancelling that successor before
        // the next grant pass must release the hold via its
        // reservation_owner back-pointer (remove_waiting), not strand
        // a phantom reservation with a dead owner.
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let _b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty()); // b reserves global, c parks
        let window = WindowRef::Global;
        s.reservations.get_mut(&window).unwrap().owner = None;

        s.complete(a, OutboundCompletion::NoRequest, t0, t0);
        // Recompute assigned c as owner with until pulled to now.
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Job(c)));
        assert_eq!(s.reservations[&window].until, t0);

        s.cancel(c, t0);
        assert!(
            !s.reservations.contains_key(&window),
            "cancelled successor must release the reservation via its back-pointer"
        );
        assert!(s.grant_ready(t0).is_empty());
    }

    #[test]
    fn set_limits_clears_recompute_candidate_owner_backlink() {
        // Hunt H11 (review residual of H10): a refund-recompute
        // successor-owner waits as a *candidate* (no blocked/queued
        // entry) carrying reservation_owner. A set_limits before the
        // next grant pass drops all reservations wholesale; the
        // rearm must clear that candidate's backlink too, or it
        // dangles with no FWD entry.
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let c = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty()); // b reserves global, c parks
        let window = WindowRef::Global;
        s.reservations.get_mut(&window).unwrap().owner = None;

        s.complete(a, OutboundCompletion::NoRequest, t0, t0);
        // Recompute made c the owner candidate before any grant pass.
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Job(c)));
        assert_eq!(s.jobs[&c].reservation_owner.as_ref(), Some(&window));

        s.set_limits(limits(1), t0).unwrap();
        assert!(!s.reservations.contains_key(&window));
        assert_eq!(
            s.jobs[&c].reservation_owner, None,
            "set_limits must clear the recompute candidate-owner backlink"
        );
        assert_eq!(s.jobs[&b].reservation_owner, None);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![b]);
    }

    #[test]
    fn blocked_arm_restores_owner_backlink_on_equal_until() {
        // Mutation-batch M5 survivor pin (white-box): the Blocked-arm
        // `else if owner == reference` restore is defense-in-depth —
        // every production assignment path currently sets the backlink
        // before re-blocking, so the seeded driver cannot reach it
        // with a missing backlink. Simulate the missing backlink
        // directly and pin the restore contract: re-blocking on the
        // owned window with an equal `until` must restore it (a
        // cancel could otherwise never release the hold).
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let lane_meta = || meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL);
        let window = WindowRef::Global;

        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let p = ordered_fifo(&mut s, lane_meta(), t0);
        let succ = ordered_fifo(&mut s, lane_meta(), t0);
        assert!(s.grant_ready(t0).is_empty()); // P(lane) reserves Global
        assert_eq!(s.jobs[&p].reservation_owner.as_ref(), Some(&window));

        // Refund grants P; grant-time transfer sets the successor's
        // backlink while the FWD reservation stays active.
        s.complete(x, OutboundCompletion::NoRequest, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![p]);
        assert_eq!(s.jobs[&succ].reservation_owner.as_ref(), Some(&window));

        // Completing P wakes the successor (its backlink is already
        // set by grant transfer, so carrier-restore at push is a
        // no-op in this trace); simulate the backlink being lost
        // after that push but before the Blocked evaluation.
        s.complete(p, OutboundCompletion::Success, t0, t0);
        s.jobs.get_mut(&succ).unwrap().reservation_owner = None;
        assert_eq!(s.jobs[&succ].reservation_owner, None);

        // The successor re-blocks on Global with until equal to the
        // existing reservation deadline: the assignment guard skips
        // (owner already this lane), so only the restore branch can
        // repair the backlink.
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(
            s.reservations[&window].owner,
            Some(CandidateRef::Lane(lane_key)),
            "FWD ownership must stay with the lane"
        );
        assert_eq!(
            s.jobs[&succ].reservation_owner.as_ref(),
            Some(&window),
            "Blocked-arm restore must repair the lane owner's backlink"
        );
    }

    #[test]
    fn lane_owner_backlink_survives_head_grant_and_reblock() {
        // Hunt H1 (natural grant path, no manual owner manipulation):
        // lane head A owns the Global reservation; A is granted and
        // completes, successor B re-blocks with equal until — B must
        // carry the reservation_owner backlink so cancelling B
        // releases the hold and wakes parked D (which re-owns it).
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let t1 = t0 + Duration::from_secs(61);
        let lane_key = OutboundLaneKey(7);
        let lane_meta = || meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL);

        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let a = ordered_fifo(&mut s, lane_meta(), t0);
        let b = ordered_fifo(&mut s, lane_meta(), t0);
        let d = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let e = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        let window = WindowRef::Global;
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Lane(lane_key)));
        assert_eq!(s.jobs[&a].reservation_owner.as_ref(), Some(&window));

        // Window expires: A (lane head) is granted; D is promoted and
        // re-parks behind A's fresh debit.
        assert_eq!(jobs(&s.grant_ready(t1)), vec![a]);
        s.complete(a, OutboundCompletion::Success, t1, t1);
        // B re-blocks on A's debit with the same until the reservation
        // already carries (rearm after A's grant).
        assert!(s.grant_ready(t1).is_empty());
        assert_eq!(
            s.jobs[&b].reservation_owner.as_ref(),
            Some(&window),
            "lane successor must carry the owner backlink after re-block"
        );

        s.cancel(b, t1);
        // D (parked) re-blocks as the new Job owner in the same tick.
        assert!(s.grant_ready(t1).is_empty());
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Job(d)));
        let _ = e;
    }

    #[test]
    fn lane_owner_backlink_skips_cancelled_successor() {
        // Re-review residual of the H1 fix: grant-time transfer must
        // resolve the first LIVE pending successor, not the raw
        // pending.first() entry (which may be a cancelled job whose
        // stale lane entry has not been drained yet). Cancelling the
        // live successor before re-block must still release the hold.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let lane_meta = || meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL);

        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let a = ordered_fifo(&mut s, lane_meta(), t0);
        let b = ordered_fifo(&mut s, lane_meta(), t0);
        let c = ordered_fifo(&mut s, lane_meta(), t0);
        assert!(s.grant_ready(t0).is_empty()); // A(lane) reserves Global
        let window = WindowRef::Global;
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Lane(lane_key)));

        // B (next in lane) is cancelled while A still owns the hold;
        // its pending entry is drained lazily.
        s.cancel(b, t0);

        // Grant A via a refund of X while the Global reservation is
        // still active (an expiry-time grant would first drop the
        // empty-queue FWD entry and correctly skip the transfer).
        s.complete(x, OutboundCompletion::NoRequest, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        assert_eq!(
            s.reservations[&window].owner,
            Some(CandidateRef::Lane(lane_key)),
            "reservation must still be live at transfer time"
        );

        // C is the live successor: grant-time transfer must have
        // skipped dead B and landed on C, so cancelling C before
        // re-block releases the reservation.
        assert_eq!(s.jobs[&c].reservation_owner.as_ref(), Some(&window));
        s.cancel(c, t0);
        assert!(
            !s.reservations.contains_key(&window),
            "cancelled live successor must release the reservation"
        );
    }

    #[test]
    fn expired_reservation_promotion_clears_lane_successor_backlink() {
        // Wide-alphabet hunt (seed 42 minimized): a lane successor
        // inherits the Global backlink at head-grant time while the
        // FWD reservation is active; when that reservation later
        // expires with an empty queue, promotion drops the FWD entry
        // and must clear the successor's backlink. Pre-fix it dangled
        // and diverged as soon as another candidate became owner.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(10))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let t1 = t0 + Duration::from_secs(11);
        let lane_key = OutboundLaneKey(7);
        let lane_meta = || meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL);
        let window = WindowRef::Global;

        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let p = ordered_fifo(&mut s, lane_meta(), t0);
        let succ = ordered_fifo(&mut s, lane_meta(), t0);
        assert!(s.grant_ready(t0).is_empty()); // P(lane) reserves Global
        assert_eq!(s.jobs[&p].reservation_owner.as_ref(), Some(&window));

        // Refund grants P while the reservation is active: the live
        // successor inherits the backlink (FWD owner stays Lane).
        s.complete(x, OutboundCompletion::NoRequest, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![p]);
        assert_eq!(s.jobs[&succ].reservation_owner.as_ref(), Some(&window));
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Lane(lane_key)));

        // Reservation expires with an empty queue and is dropped by
        // promotion; the successor's backlink must be cleared with it.
        assert!(s.grant_ready(t1).is_empty());
        assert!(!s.reservations.contains_key(&window));
        assert_eq!(
            s.jobs[&succ].reservation_owner, None,
            "expired FWD entry must not leave a dangling successor backlink"
        );

        // A later owner of the same window must not resurrect the
        // stale backlink: Y consumes the freed window, B reserves it.
        let y = fifo(&mut s, global(OutboundPriority::NORMAL), t1);
        assert_eq!(jobs(&s.grant_ready(t1)), vec![y]);
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t1);
        assert!(s.grant_ready(t1).is_empty());
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Job(b)));
        assert_eq!(s.jobs[&succ].reservation_owner, None);
    }

    #[test]
    fn grant_transfer_skips_successor_when_forward_reservation_gone() {
        // Guard pin: grant-time lane transfer must not resurrect a
        // backlink when the FWD reservation no longer exists/names
        // this lane (white-box removal simulates a promotion drop
        // that did not clear the granted head's backlink).
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let lane_meta = || meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL);
        let window = WindowRef::Global;

        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let p = ordered_fifo(&mut s, lane_meta(), t0);
        let succ = ordered_fifo(&mut s, lane_meta(), t0);
        assert!(s.grant_ready(t0).is_empty());
        assert_eq!(s.jobs[&p].reservation_owner.as_ref(), Some(&window));

        s.reservations.remove(&window);
        let _ = x;
        // At expiry P is promoted from the blocked heap and grants;
        // the missing FWD entry must suppress the transfer.
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(61))), vec![p]);
        assert_eq!(
            s.jobs[&succ].reservation_owner, None,
            "transfer must not resurrect a dangling backlink without a FWD entry"
        );
    }

    #[test]
    fn lane_key_reuse_restores_reservation_carrier_backlink() {
        // Hunt H12 (expanded driver seed 7 minimized): a lane-owned
        // reservation outlives its lane incarnation (owner head grants
        // via refund and completes with no successor; the FWD entry
        // stays active until expiry). Enqueueing a delayed job to the
        // same lane key makes that job the lane head — it must become
        // the reservation carrier via its backlink, or cancelling it
        // could never release the hold its lane still owns.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let lane_meta = || meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL);
        let window = WindowRef::Global;

        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let p = ordered_fifo(&mut s, lane_meta(), t0);
        assert!(s.grant_ready(t0).is_empty()); // P(lane) reserves Global
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Lane(lane_key)));

        // Refund grants P (no successor to transfer to); completing P
        // drains and removes the lane, but the active FWD reservation
        // remains owned by the lane key.
        s.complete(x, OutboundCompletion::NoRequest, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![p]);
        s.complete(p, OutboundCompletion::Success, t0, t0);
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Lane(lane_key)));

        // A delayed job reuses the lane key and becomes its head.
        let succ = s
            .enqueue_with_lane_mode(
                lane_meta(),
                OutboundLaneMode::OrderedStart,
                OutboundEnqueueMode::Fifo,
                usize::MAX,
                Some(t0 + Duration::from_secs(30)),
                t0,
            )
            .unwrap()
            .job;
        assert_eq!(
            s.jobs[&succ].reservation_owner.as_ref(),
            Some(&window),
            "new lane head must carry the FWD reservation backlink"
        );
    }

    #[test]
    fn enqueue_to_parked_lane_does_not_duplicate_queue_entry() {
        // Hunt H2: enqueueing to a lane whose head is already parked
        // re-pushes the lane candidate; the Reserved arm must not
        // duplicate the Lane ref in the reservation queue.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let o = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty()); // O owns the reservation
        let _a = ordered_fifo(
            &mut s,
            meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty()); // A parks behind O
        let _b = ordered_fifo(
            &mut s,
            meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty());
        let queue = &s.reservations[&WindowRef::Global].queue;
        assert_eq!(
            queue.iter().filter(|r| **r == CandidateRef::Lane(lane_key)).count(),
            1,
            "lane ref must appear at most once in the reservation queue: {queue:?}"
        );
        let _ = o;
    }

    #[test]
    fn refund_recompute_wakes_live_lane_successor_behind_dead_head() {
        // Hunt H3: reference_weight for a Lane ref must resolve the
        // first LIVE pending job, not pending.first() (dead Y here),
        // or the refund recompute/rearm skips the live successor Z
        // until stale expiry.
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(3, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let r = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let sj = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x, r, sj]);
        let mut ow = global(OutboundPriority::NORMAL);
        ow.weight = std::num::NonZeroU32::new(2).unwrap();
        let o = fifo(&mut s, ow, t0);
        assert!(s.grant_ready(t0).is_empty()); // O (w2) owns the reservation
        let y = ordered_fifo(
            &mut s,
            meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL),
            t0,
        );
        let z = ordered_fifo(
            &mut s,
            meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty()); // lane parks behind O
        s.cancel(y, t0);

        let t10 = t0 + Duration::from_secs(10);
        let t20 = t0 + Duration::from_secs(20);
        s.complete(r, OutboundCompletion::NoRequest, t10, t10);
        s.complete(x, OutboundCompletion::NoRequest, t20, t20);
        assert_eq!(jobs(&s.grant_ready(t20)), vec![o]);

        // O's refund must recompute from live Z (w1 fits beside S w1):
        // Z grants on this same tick instead of waiting for t0+60.
        s.complete(o, OutboundCompletion::NoRequest, t20, t20);
        assert_eq!(s.next_deadline(t20), SchedulerWakeup::Immediate);
        assert_eq!(jobs(&s.grant_ready(t20)), vec![z]);
    }

    #[test]
    fn cancelled_last_lane_job_counts_reservation_stale() {
        // Hunt H5: cancelling the last job of a parked lane must
        // increment the reservation's stale counter (lane refs have
        // no parked_in backlink to gate on).
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let o = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty());
        let a = ordered_fifo(
            &mut s,
            meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty()); // A parks behind O
        s.cancel(a, t0);
        assert!(
            s.reservations[&WindowRef::Global].stale >= 1,
            "dead lane entry must be counted stale for compaction"
        );
        let _ = o;
    }

    #[test]
    fn set_limits_rebuild_preserves_inflight_global_debit() {
        // Mutation batch 2 (C3 survivor): rebuilding windows via
        // set_limits must carry in-flight debits over — dropping the
        // carry-over silently over-admits against the new limits.
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);

        s.set_limits(limits(1), t0).unwrap();

        let y = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(
            s.grant_ready(t0).is_empty(),
            "carried-over in-flight debit must still block the window"
        );
        // Refund of the pre-rebuild grant still finds its debit after
        // the rebuild, freeing the slot for y.
        s.complete(x, OutboundCompletion::NoRequest, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![y]);
    }

    #[test]
    fn set_limits_clears_lane_head_reservation_owner_backlink() {
        // Hunt H6: rearm_reference for Lane refs must clear the head
        // job's reservation_owner like the Job arm does (the whole
        // reservations map is dropped by set_limits).
        let mut s = scheduler(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            aging(),
        );
        let t0 = base();
        let lane_key = OutboundLaneKey(7);
        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let a = ordered_fifo(
            &mut s,
            meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty()); // A(lane) owns Global reservation
        assert_eq!(s.jobs[&a].reservation_owner.as_ref(), Some(&WindowRef::Global));

        s.set_limits(
            OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(60))],
                chat: vec![],
            },
            t0,
        )
        .unwrap();
        assert_eq!(
            s.jobs[&a].reservation_owner, None,
            "lane head backlink must be cleared by limit rearm"
        );
    }

    #[test]
    fn refund_lane_successor_owner_backlink_releases_on_cancel() {
        // Natural-transition lane variant of the backlink regression
        // (no manual owner manipulation): a non-lane owner completes
        // with a refund, the recompute assigns the parked lane head as
        // successor owner (CandidateRef::Lane), and cancelling that
        // lane head before the grant pass must release the hold via
        // the lane head job's reservation_owner back-pointer.
        let mut s = scheduler(limits(1), aging());
        let t0 = base();
        let lane_key = OutboundLaneKey(7);

        let x = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![x]);
        let y = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        let z = ordered_fifo(
            &mut s,
            meta(OutboundScope::Global, Some(lane_key), OutboundPriority::NORMAL),
            t0,
        );
        assert!(s.grant_ready(t0).is_empty()); // y reserves global, lane head z parks
        let window = WindowRef::Global;
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Job(y)));

        s.complete(x, OutboundCompletion::NoRequest, t0, t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![y]);

        // Owner y completes with a refund: dead-owner recompute must
        // assign the lane head as successor owner.
        s.complete(y, OutboundCompletion::NoRequest, t0, t0);
        assert_eq!(s.reservations[&window].owner, Some(CandidateRef::Lane(lane_key)));
        assert_eq!(s.reservations[&window].until, t0);

        s.cancel(z, t0);
        assert!(
            !s.reservations.contains_key(&window),
            "cancelled lane successor must release the reservation via its back-pointer"
        );
        assert!(s.grant_ready(t0).is_empty());
    }

    #[test]
    fn retry_after_penalty_blocks_scope_until_expiry() {
        // Deterministic penalty guard (safety-replay rotation reaches
        // RetryAfter too rarely at depth 6 to pin this alone): a
        // RetryAfter completion blocks its scope until expiry even
        // though window capacity is free.
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let a = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        s.complete(
            a,
            OutboundCompletion::RetryAfter {
                scope: OutboundScope::Global,
                duration: Duration::from_secs(5),
            },
            t0,
            t0,
        );
        let b = fifo(&mut s, global(OutboundPriority::NORMAL), t0);
        assert!(s.grant_ready(t0).is_empty(), "penalized scope must not grant before expiry");
        assert!(s.grant_ready(t0 + Duration::from_secs(4)).is_empty());
        assert_eq!(jobs(&s.grant_ready(t0 + Duration::from_secs(5))), vec![b]);
    }
    #[test]
    fn unrepresentable_window_duration_is_rejected_at_construction_and_update() {
        let huge =
            OutboundLimits { global: vec![WindowLimit::new(1, Duration::MAX)], chat: vec![] };
        assert!(matches!(
            SchedulerState::new(huge.clone(), aging()),
            Err(SchedulerConfigError::UnrepresentableWindowDuration)
        ));
        let huge_class = OutboundClassLimits {
            global: vec![OutboundClassWindowLimit::new(OutboundClass::new(0), 1, Duration::MAX)],
            chat: vec![],
        };
        assert!(matches!(
            SchedulerState::new_with_class_limits(limits(100), huge_class.clone(), aging()),
            Err(SchedulerConfigError::UnrepresentableWindowDuration)
        ));

        let mut s = scheduler(limits(100), aging());
        let before = s.global_limits().to_vec();
        let t0 = base();
        assert!(matches!(
            s.set_limits(huge, t0),
            Err(SchedulerConfigError::UnrepresentableWindowDuration)
        ));
        assert_eq!(s.global_limits(), before.as_slice(), "rejected update keeps old limits");
        assert!(matches!(
            s.set_class_limits(huge_class, t0),
            Err(SchedulerConfigError::UnrepresentableWindowDuration)
        ));
        assert!(s.class_limits().global.is_empty(), "rejected update keeps old class limits");
    }

    #[test]
    fn saturating_add_matches_exhaustive_maximum_on_a_finite_timeline() {
        for cap in 0..=32_u64 {
            for at in 0..=cap {
                let mut previous = at;
                for ns in 0..=64 {
                    let actual = saturating_add(at, Duration::from_nanos(ns), |start, offset| {
                        let time = start + u64::try_from(offset.as_nanos()).unwrap();
                        (time <= cap).then_some(time)
                    });
                    let oracle = (0..=ns).rev().find(|&offset| at + offset <= cap).unwrap() + at;
                    assert_eq!(actual, oracle, "at={at} delay={ns} cap={cap}");
                    assert!(actual >= previous);
                    previous = actual;
                }
            }
        }
    }

    #[test]
    fn absurd_retry_after_penalizes_without_panic_or_early_admission() {
        let mut s = scheduler(limits(100), aging());
        let t0 = base();
        let chat = OutboundChatKey::id(1);
        let a = fifo(
            &mut s,
            meta(OutboundScope::Chat(chat.clone()), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![a]);
        // Previously: `penalty_observed_at + Duration::MAX` panicked,
        // after the lifecycle transition had already been committed.
        s.complete(
            a,
            OutboundCompletion::RetryAfter {
                scope: OutboundScope::Chat(chat.clone()),
                duration: Duration::MAX,
            },
            t0,
            t0,
        );
        let b = fifo(
            &mut s,
            meta(OutboundScope::Chat(chat.clone()), None, OutboundPriority::CRITICAL),
            t0,
        );
        // No early admission: still penalized a century later.
        let century = t0 + Duration::from_secs(100 * 365 * 24 * 60 * 60);
        assert!(s.grant_ready(t0 + Duration::from_secs(60)).is_empty());
        assert!(s.grant_ready(century).is_empty());
        // Other scopes are unaffected.
        let other = fifo(
            &mut s,
            meta(OutboundScope::Chat(OutboundChatKey::id(2)), None, OutboundPriority::NORMAL),
            t0,
        );
        assert_eq!(jobs(&s.grant_ready(t0)), vec![other]);
        let _ = b;
    }

    #[test]
    fn randomized_liveness_no_lost_wakeup_wide_subspace() {
        fn drive(seed: u64) {
            let mut s = scheduler(
                OutboundLimits {
                    global: vec![WindowLimit::new(2, Duration::from_secs(10))],
                    chat: vec![WindowLimit::new(2, Duration::from_secs(10))],
                },
                aging(),
            );
            let mut state = seed | 1;
            let mut rand = move || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let mut now = base();
            let mut pending_ids: Vec<JobId> = Vec::new();
            let chats = [1i64, 2];
            for _step in 0..400 {
                match rand() % 10 {
                    0..=4 if pending_ids.len() < 4 => {
                        let chat = chats[(rand() % 2) as usize];
                        let weight = 1 + (rand() % 2) as u32;
                        let meta = OutboundMeta {
                            weight: NonZeroU32::new(weight).unwrap(),
                            ..meta(
                                OutboundScope::Chat(OutboundChatKey::id(chat)),
                                None,
                                OutboundPriority::NORMAL,
                            )
                        };
                        pending_ids.push(fifo(&mut s, meta, now));
                    }
                    5 => {
                        now += Duration::from_secs(10);
                    }
                    6 if !pending_ids.is_empty() => {
                        let idx = (rand() as usize) % pending_ids.len();
                        let job = pending_ids.swap_remove(idx);
                        s.cancel(job, now);
                    }
                    _ => {}
                }
                // Actor-shaped loop: grant, then honor wakeup.
                let mut ticks = 0usize;
                loop {
                    let grants = s.grant_ready(now);
                    for g in &grants {
                        pending_ids.retain(|p| *p != g.job);
                    }
                    match s.next_deadline(now) {
                        SchedulerWakeup::Immediate => {
                            ticks += 1;
                            assert!(ticks < 32, "immediate_terminates violated (seed {seed})");
                        }
                        wakeup => {
                            // no_lost_wakeup: settled state grants nothing more now.
                            let extra = s.grant_ready(now);
                            assert!(
                                extra.is_empty(),
                                "lost wakeup: grants {:?} pending while wakeup={wakeup:?} (seed \
                                 {seed})",
                                extra.iter().map(|g| g.job).collect::<Vec<_>>()
                            );
                            break;
                        }
                    }
                }
            }
            // eventual_grant: draining time grants everything left.
            for _ in 0..12 {
                if pending_ids.is_empty() {
                    break;
                }
                now += Duration::from_secs(10);
                for g in s.grant_ready(now) {
                    pending_ids.retain(|p| *p != g.job);
                }
            }
            assert!(pending_ids.is_empty(), "eventual_grant violated (seed {seed})");
        }
        for seed in [1u64, 7, 42, 0x5eed, 0xdead_beef] {
            drive(seed);
        }
    }

    /// Randomized ownership-invariant driver (hunt expansion of the
    /// wide liveness driver): seeded alphabet including lane
    /// enqueues (Ordered/Bounded/Serial), class windows, delayed
    /// (`not_before`) jobs, Resource/ResourceInChat scopes, coalesce
    /// supersede (ReplacePending), all completion kinds (RetryAfter
    /// across Global/Chat/Resource penalty scopes), actor `start()`
    /// calls, cancels of random pending jobs, and
    /// set_limits/set_class_limits toggles. After every op the
    /// FWD/BACK reservation-owner pairing, parked_in membership,
    /// queue dedup, and dead-entry stale accounting invariants are
    /// asserted. Deterministic seeds; failures panic with the seed,
    /// step, and recent op history for minimization.
    #[test]
    fn randomized_ownership_invariants_wide_alphabet() {
        fn check(s: &SchedulerState, ctx: &str) {
            // I1 BACK->FWD: a job's reservation_owner backlink must
            // match the reservation's forward owner reference, and the
            // reservation must exist: promotion clears the backlink when
            // it drops an expired entry, and grant-time lane transfer
            // only lands while the FWD entry still names the lane.
            for (job_id, job) in &s.jobs {
                if let Some(window) = &job.reservation_owner {
                    let expected = match job.meta.lane {
                        Some(lane) => CandidateRef::Lane(lane),
                        None => CandidateRef::Job(*job_id),
                    };
                    assert_eq!(
                        s.reservations.get(window).and_then(|r| r.owner),
                        Some(expected),
                        "I1 BACK->FWD violated for {job_id:?} at {window:?}: {ctx}"
                    );
                }
                // I2 PARKED: parked_in implies queue membership.
                if let Some(window) = &job.parked_in {
                    assert!(
                        s.reservations
                            .get(window)
                            .is_some_and(|r| { r.queue.contains(&CandidateRef::Job(*job_id)) }),
                        "I2 PARKED violated for {job_id:?} at {window:?}: {ctx}"
                    );
                }
            }
            // I3 dedup + I4 dead Job entries accounted by stale.
            for (window, reservation) in &s.reservations {
                let mut seen: Vec<CandidateRef> = Vec::new();
                let mut dead = 0usize;
                for reference in &reservation.queue {
                    assert!(
                        !seen.contains(reference),
                        "I3 duplicate queue entry {reference:?} at {window:?}: {ctx}"
                    );
                    seen.push(*reference);
                    if let CandidateRef::Job(id) = reference {
                        if !s.jobs.contains_key(id) {
                            dead += 1;
                        }
                    }
                }
                assert!(
                    dead <= reservation.stale,
                    "I4 dead Job entries {dead} exceed stale {} at {window:?}: {ctx}",
                    reservation.stale
                );
                // I1 FWD->BACK: a live reservation owner must be
                // reachable via its head job's backlink, otherwise
                // cancelling that head cannot release the hold.
                // Dead/granted owners are exempt: their entries are
                // reclaimed lazily at promotion/rearm.
                match reservation.owner {
                    Some(CandidateRef::Job(id)) => {
                        if let Some(job) = s.jobs.get(&id) {
                            assert_eq!(
                                job.reservation_owner.as_ref(),
                                Some(window),
                                "I1 FWD->BACK violated for job owner {id:?} at {window:?}: {ctx}"
                            );
                        }
                    }
                    Some(CandidateRef::Lane(lane)) => {
                        let head = s.lanes.get(&lane).and_then(|state| {
                            state
                                .pending
                                .iter()
                                .find_map(|&(_, id)| s.jobs.get(&id).map(|job| (id, job)))
                        });
                        if let Some((id, job)) = head {
                            assert_eq!(
                                job.reservation_owner.as_ref(),
                                Some(window),
                                "I1 FWD->BACK violated for lane owner {lane:?} head {id:?} at \
                                 {window:?}: {ctx}"
                            );
                        }
                    }
                    None => {}
                }
            }
        }

        fn drive(seed: u64) {
            let limits_a = OutboundLimits {
                global: vec![WindowLimit::new(2, Duration::from_secs(10))],
                chat: vec![WindowLimit::new(2, Duration::from_secs(10))],
            };
            let limits_b = OutboundLimits {
                global: vec![WindowLimit::new(1, Duration::from_secs(10))],
                chat: vec![WindowLimit::new(1, Duration::from_secs(5))],
            };
            let class3 = OutboundClass::new(3);
            let class_limits_a = OutboundClassLimits {
                global: vec![OutboundClassWindowLimit::new(class3, 2, Duration::from_secs(10))],
                chat: vec![OutboundClassWindowLimit::new(class3, 2, Duration::from_secs(10))],
            };
            let class_limits_b = OutboundClassLimits {
                global: vec![OutboundClassWindowLimit::new(class3, 1, Duration::from_secs(10))],
                chat: vec![OutboundClassWindowLimit::new(class3, 1, Duration::from_secs(5))],
            };
            let mut s = SchedulerState::new_with_class_limits(
                limits_a.clone(),
                class_limits_a.clone(),
                aging(),
            )
            .unwrap();
            let mut state = seed | 1;
            let mut rand = move || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let mut now = base();
            let mut pending_ids: Vec<JobId> = Vec::new();
            let mut in_flight: Vec<JobId> = Vec::new();
            let mut history: Vec<String> = Vec::new();
            let mut limits_b_active = false;
            let mut class_b_active = false;

            for step in 0..300u64 {
                let op = rand() % 100;
                let desc = match op {
                    0..=39 if pending_ids.len() < 48 => {
                        let scope = match rand() % 5 {
                            0 => OutboundScope::Global,
                            1 => OutboundScope::Chat(OutboundChatKey::id(1)),
                            2 => OutboundScope::Chat(OutboundChatKey::id(2)),
                            3 => OutboundScope::Resource(OutboundResourceKey::shared_widget("w1")),
                            _ => OutboundScope::ResourceInChat {
                                resource: OutboundResourceKey::shared_widget("w2"),
                                chat: OutboundChatKey::id(1),
                            },
                        };
                        let lane = match rand() % 5 {
                            0 => None,
                            1 => Some(OutboundLaneKey(7)),
                            2 => Some(OutboundLaneKey(9)),
                            3 => Some(OutboundLaneKey(11)),
                            _ => None,
                        };
                        let priority = if rand() % 4 == 0 {
                            OutboundPriority::CRITICAL
                        } else {
                            OutboundPriority::NORMAL
                        };
                        let class = if rand() % 4 == 0 { 3 } else { 0 };
                        let mut m = meta_with_class(scope, lane, priority, class);
                        m.weight = NonZeroU32::new(1 + (rand() % 2) as u32).unwrap();
                        let is_replace = rand() % 5 == 0;
                        let not_before = if rand() % 5 == 0 {
                            Some(now + Duration::from_secs(1 + rand() % 10))
                        } else {
                            None
                        };
                        let result = if let Some(lane_key) = lane {
                            let mode = if lane_key == OutboundLaneKey(9) {
                                OutboundLaneMode::BoundedOrderedStart(
                                    std::num::NonZeroUsize::new(2).unwrap(),
                                )
                            } else if lane_key == OutboundLaneKey(11) {
                                OutboundLaneMode::Serial
                            } else {
                                OutboundLaneMode::OrderedStart
                            };
                            let emode = if is_replace {
                                OutboundEnqueueMode::ReplacePending { user_key: rand() % 3 }
                            } else {
                                OutboundEnqueueMode::Fifo
                            };
                            s.enqueue_with_lane_mode(m, mode, emode, usize::MAX, not_before, now)
                        } else if is_replace {
                            s.enqueue(
                                m,
                                OutboundEnqueueMode::ReplacePending { user_key: rand() % 3 },
                                usize::MAX,
                                not_before,
                                now,
                            )
                        } else {
                            s.enqueue(m, OutboundEnqueueMode::Fifo, usize::MAX, not_before, now)
                        };
                        match result {
                            Ok(outcome) => {
                                if let Some(old) = outcome.superseded {
                                    pending_ids.retain(|p| *p != old);
                                }
                                pending_ids.push(outcome.job);
                                format!(
                                    "enqueue job={:?} lane={lane:?} class={class} delayed={} \
                                     replace={is_replace}",
                                    outcome.job,
                                    not_before.is_some()
                                )
                            }
                            Err(e) => format!("enqueue rejected {e:?}"),
                        }
                    }
                    40..=54 if !in_flight.is_empty() => {
                        let idx = (rand() as usize) % in_flight.len();
                        let job = in_flight.swap_remove(idx);
                        let retry_scope = match rand() % 3 {
                            0 => OutboundScope::Global,
                            1 => OutboundScope::Chat(OutboundChatKey::id(1)),
                            _ => OutboundScope::Resource(OutboundResourceKey::shared_widget("w1")),
                        };
                        let (label, completion) = match rand() % 4 {
                            0 => ("Success", OutboundCompletion::Success),
                            1 => ("NoRequest", OutboundCompletion::NoRequest),
                            2 => ("Failed", OutboundCompletion::Failed),
                            _ => (
                                "RetryAfter",
                                OutboundCompletion::RetryAfter {
                                    scope: retry_scope,
                                    duration: Duration::from_secs(5),
                                },
                            ),
                        };
                        s.complete(job, completion, now, now);
                        format!("complete {label} job={job:?}")
                    }
                    55..=64 if !in_flight.is_empty() => {
                        // Actor calls start() after grant; for
                        // OrderedStart lanes it releases the lane lock
                        // while the predecessor stays in flight.
                        let idx = (rand() as usize) % in_flight.len();
                        let job = in_flight[idx];
                        s.start(job, now);
                        format!("start job={job:?}")
                    }
                    65..=79 if !pending_ids.is_empty() => {
                        let idx = (rand() as usize) % pending_ids.len();
                        let job = pending_ids.swap_remove(idx);
                        s.cancel(job, now);
                        format!("cancel job={job:?}")
                    }
                    80..=82 => {
                        let next = if limits_b_active { &limits_a } else { &limits_b };
                        match s.set_limits(next.clone(), now) {
                            Ok(()) => {
                                limits_b_active = !limits_b_active;
                                format!("set_limits b={limits_b_active}")
                            }
                            Err(e) => format!("set_limits rejected {e:?}"),
                        }
                    }
                    83..=84 => {
                        let next = if class_b_active { &class_limits_a } else { &class_limits_b };
                        match s.set_class_limits(next.clone(), now) {
                            Ok(()) => {
                                class_b_active = !class_b_active;
                                format!("set_class_limits b={class_b_active}")
                            }
                            Err(e) => format!("set_class_limits rejected {e:?}"),
                        }
                    }
                    _ => {
                        let secs = 1 + (rand() % 15);
                        now += Duration::from_secs(secs);
                        format!("advance +{secs}s")
                    }
                };
                history.push(format!("step{step}: {desc}"));
                // Actor-shaped grant loop.
                let mut ticks = 0usize;
                loop {
                    let grants = s.grant_ready(now);
                    for g in &grants {
                        pending_ids.retain(|p| *p != g.job);
                        in_flight.push(g.job);
                    }
                    // Per-tick check (H12 review caveat): invariants
                    // must also hold at every grant_ready pass boundary
                    // inside the loop, not only at loop settle — a
                    // transient violation repaired by the next tick is
                    // still a divergence observable between actor ops.
                    {
                        let from = history.len().saturating_sub(25);
                        let tick_ctx = format!(
                            "seed={seed} step={step} tick={ticks} recent={:?}",
                            &history[from.min(history.len())..]
                        );
                        check(&s, &tick_ctx);
                    }
                    if s.next_deadline(now) == SchedulerWakeup::Immediate {
                        ticks += 1;
                        assert!(ticks < 32, "immediate_terminates violated (seed {seed})");
                    } else {
                        break;
                    }
                }
                let from = history.len().saturating_sub(25);
                let ctx = format!(
                    "seed={seed} step={step} recent={:?}",
                    &history[from.min(history.len())..]
                );
                check(&s, &ctx);
            }
        }
        for seed in [1u64, 7, 42, 0x5eed, 0xdead_beef, 0xc0ffee] {
            drive(seed);
        }
    }

    /// Safety/liveness oracle (maintainer split-oracle requirement),
    /// fully independent of the scheduling-policy model: operation
    /// targets (cancel/complete) are selected from the OBSERVED
    /// production lifecycle journal (enqueued/granted JobIds), debit
    /// accounting is maintained by the test itself from observed
    /// grants and NoRequest refunds, and conservation is by job
    /// identity. The reference model is not consulted here at all;
    /// exact grant-order policy remains the policy oracle's job
    /// (`bounded_model_enumerates_depth6_traces`).
    #[test]
    fn bounded_safety_liveness_full_alphabet() {
        use std::collections::{HashMap, HashSet};

        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        enum ScopeKey {
            Global,
            Chat(i64),
        }

        fn replay(ops: &[BoundedOp]) -> Result<(), String> {
            let win = Duration::from_secs(10);
            let mut prod = SchedulerState::new(
                OutboundLimits {
                    global: vec![WindowLimit::new(1, win)],
                    chat: vec![WindowLimit::new(1, win)],
                },
                AgingPolicy { quantum: Duration::from_secs(3600), max_boost: u8::MAX },
            )
            .unwrap();
            let mut now = base();
            // Journal: seq -> (JobId, ScopeKey, weight)
            let mut journal: HashMap<usize, (JobId, ScopeKey)> = HashMap::new();
            let mut pending: HashSet<usize> = HashSet::new();
            let mut granted_uncompleted: Vec<usize> = Vec::new();
            // Independent debit ledger: (grant instant, ScopeKey, weight, seq)
            let mut debits: Vec<(Instant, ScopeKey, usize)> = Vec::new();
            let mut penalized_until: HashMap<ScopeKey, Instant> = HashMap::new();
            let mut complete_count = 0usize;
            let mut next_seq = 0usize;

            // All weights are 1 in this subspace, so a debit count per
            // window is the exact capacity accounting.
            let capacity_ok = |now: Instant, debits: &Vec<(Instant, ScopeKey, usize)>| -> bool {
                let count = |key: ScopeKey| -> usize {
                    debits.iter().filter(|(ts, k, _)| *k == key && *ts + win > now).count()
                };
                count(ScopeKey::Global) <= 1
                    && count(ScopeKey::Chat(1)) <= 1
                    && count(ScopeKey::Chat(2)) <= 1
            };

            for (i, op) in ops.iter().enumerate() {
                let step = format!("op#{i} {op:?} in {ops:?}");
                match op {
                    BoundedOp::EnqueueNormalChat1 => {
                        if pending.len() >= 3 {
                            return Ok(());
                        }
                        let job = fifo(
                            &mut prod,
                            meta(
                                OutboundScope::Chat(OutboundChatKey::id(1)),
                                None,
                                OutboundPriority::NORMAL,
                            ),
                            now,
                        );
                        journal.insert(next_seq, (job, ScopeKey::Chat(1)));
                        pending.insert(next_seq);
                        next_seq += 1;
                    }
                    BoundedOp::EnqueueCriticalChat2 => {
                        if pending.len() >= 3 {
                            return Ok(());
                        }
                        let job = fifo(
                            &mut prod,
                            meta(
                                OutboundScope::Chat(OutboundChatKey::id(2)),
                                None,
                                OutboundPriority::CRITICAL,
                            ),
                            now,
                        );
                        journal.insert(next_seq, (job, ScopeKey::Chat(2)));
                        pending.insert(next_seq);
                        next_seq += 1;
                    }
                    BoundedOp::Tick10 => {
                        now += win;
                    }
                    BoundedOp::CancelOldestPending => {
                        if let Some(&seq) = pending.iter().min() {
                            let (job, _) = journal[&seq];
                            prod.cancel(job, now);
                            pending.remove(&seq);
                        }
                    }
                    BoundedOp::CompleteOldestGrantedNoRequest => {
                        // Oldest OBSERVED production grant (journal FIFO).
                        if let Some(&seq) = granted_uncompleted.first() {
                            let (job, scope) = journal[&seq];
                            // Rotate completion variants deterministically.
                            match complete_count % 5 {
                                0 => {
                                    prod.complete(job, OutboundCompletion::NoRequest, now, now);
                                    debits.retain(|(_, _, s)| *s != seq);
                                }
                                1 => {
                                    prod.complete(job, OutboundCompletion::Success, now, now);
                                }
                                2 => {
                                    prod.complete(job, OutboundCompletion::Failed, now, now);
                                }
                                3 => {
                                    let until = now + Duration::from_secs(5);
                                    penalized_until.insert(ScopeKey::Global, until);
                                    prod.complete(
                                        job,
                                        OutboundCompletion::RetryAfter {
                                            scope: OutboundScope::Global,
                                            duration: Duration::from_secs(5),
                                        },
                                        now,
                                        now,
                                    );
                                }
                                _ => {
                                    let until = now + Duration::from_secs(5);
                                    penalized_until.insert(scope, until);
                                    prod.complete(
                                        job,
                                        OutboundCompletion::RetryAfter {
                                            scope: match scope {
                                                ScopeKey::Chat(id) => {
                                                    OutboundScope::Chat(OutboundChatKey::id(id))
                                                }
                                                ScopeKey::Global => OutboundScope::Global,
                                            },
                                            duration: Duration::from_secs(5),
                                        },
                                        now,
                                        now,
                                    );
                                }
                            }
                            complete_count += 1;
                            granted_uncompleted.remove(0);
                        }
                    }
                }
                // Observed grants this step (journal transition).
                let grants = prod.grant_ready(now);
                for g in &grants {
                    let seq = journal
                        .iter()
                        .find(|(_, (job, _))| *job == g.job)
                        .map(|(seq, _)| *seq)
                        .ok_or_else(|| format!("{step}: grant for unknown job {:?}", g.job))?;
                    let (_, scope) = journal[&seq];
                    // Penalty safety: no grants into a penalized scope.
                    for (pscope, until) in &penalized_until {
                        if now < *until && (*pscope == ScopeKey::Global || *pscope == scope) {
                            return Err(format!(
                                "{step}: grant to penalized scope {scope:?} at {now:?} before \
                                 {until:?}"
                            ));
                        }
                    }
                    pending.remove(&seq);
                    granted_uncompleted.push(seq);
                    debits.push((now, ScopeKey::Global, seq));
                    if let ScopeKey::Chat(id) = scope {
                        debits.push((now, ScopeKey::Chat(id), seq));
                    }
                }
                if !capacity_ok(now, &debits) {
                    return Err(format!("{step}: window capacity exceeded (independent ledger)"));
                }
                // Identity conservation: prod pending set == journal pending set.
                let prod_pending: HashSet<usize> = prod
                    .jobs
                    .keys()
                    .filter_map(|job| journal.iter().find(|(_, (j, _))| j == job).map(|(s, _)| *s))
                    .collect();
                if prod_pending != pending {
                    return Err(format!(
                        "{step}: pending identity diverged prod={prod_pending:?} \
                         journal={pending:?}"
                    ));
                }
                // Liveness loop (unchanged semantics, prod-only).
                let mut wakeup = prod.next_deadline(now);
                let mut ticks = 0usize;
                while wakeup == SchedulerWakeup::Immediate {
                    ticks += 1;
                    if ticks > 32 {
                        return Err(format!("{step}: Immediate does not terminate"));
                    }
                    let queued_before: usize =
                        prod.reservations.values().map(|r| r.queue.len()).sum();
                    let tick_grants = prod.grant_ready(now);
                    for g in &tick_grants {
                        let seq = journal
                            .iter()
                            .find(|(_, (job, _))| *job == g.job)
                            .map(|(s, _)| *s)
                            .unwrap();
                        let (_, scope) = journal[&seq];
                        for (pscope, until) in &penalized_until {
                            if now < *until && (*pscope == ScopeKey::Global || *pscope == scope) {
                                return Err(format!(
                                    "{step}: grant to penalized scope {scope:?} on Immediate tick \
                                     at {now:?} before {until:?}"
                                ));
                            }
                        }
                        pending.remove(&seq);
                        granted_uncompleted.push(seq);
                        debits.push((now, ScopeKey::Global, seq));
                        if let ScopeKey::Chat(id) = scope {
                            debits.push((now, ScopeKey::Chat(id), seq));
                        }
                    }
                    if !capacity_ok(now, &debits) {
                        return Err(format!("{step}: window capacity exceeded on Immediate tick"));
                    }
                    wakeup = prod.next_deadline(now);
                    let queued_after: usize =
                        prod.reservations.values().map(|r| r.queue.len()).sum();
                    if wakeup == SchedulerWakeup::Immediate
                        && tick_grants.is_empty()
                        && queued_after >= queued_before
                    {
                        return Err(format!(
                            "{step}: Immediate tick made no progress (queued {queued_before} -> \
                             {queued_after})"
                        ));
                    }
                }
                let extra = prod.grant_ready(now);
                if wakeup != SchedulerWakeup::Immediate && !extra.is_empty() {
                    // Register observed grants before reporting so the
                    // failure message shows what was actually grantable.
                    return Err(format!(
                        "{step}: lost wakeup — extra grants {:?} while wakeup={wakeup:?}",
                        extra.iter().map(|g| g.job).collect::<Vec<_>>()
                    ));
                }
            }
            // Eventual grant: continue the SAME simulated clock (never
            // reset to base() — rolling windows depend on it).
            for _ in 0..12 {
                if pending.is_empty() {
                    break;
                }
                now += win;
                for g in prod.grant_ready(now) {
                    if let Some(seq) =
                        journal.iter().find(|(_, (job, _))| *job == g.job).map(|(s, _)| *s)
                    {
                        pending.remove(&seq);
                    }
                }
            }
            if !pending.is_empty() {
                return Err(
                    "eventual_grant violated: journal pending remains after drain".to_string()
                );
            }
            if !prod.jobs.is_empty() {
                return Err("eventual_grant violated: prod pending remains after drain".to_string());
            }
            let stale_refs: usize = prod.reservations.values().map(|r| r.queue.len()).sum();
            if stale_refs != 0 {
                return Err(format!("stale reservation refs remain after drain: {stale_refs}"));
            }
            Ok(())
        }

        fn enumerate(prefix: &mut Vec<BoundedOp>, depth: usize, failures: &mut Vec<String>) {
            if !prefix.is_empty() {
                if let Err(trace) = replay(prefix) {
                    failures.push(trace);
                }
            }
            if depth == 0 {
                return;
            }
            for op in [
                BoundedOp::EnqueueNormalChat1,
                BoundedOp::EnqueueCriticalChat2,
                BoundedOp::Tick10,
                BoundedOp::CancelOldestPending,
                BoundedOp::CompleteOldestGrantedNoRequest,
            ] {
                prefix.push(op);
                enumerate(prefix, depth - 1, failures);
                prefix.pop();
            }
        }

        let mut failures = Vec::new();
        enumerate(&mut Vec::new(), 6, &mut failures);
        assert!(
            failures.is_empty(),
            "{} safety traces; shortest: {:?}",
            failures.len(),
            failures.first()
        );
    }

    /// Former B3-D02-class divergence trace (refund + priority vs
    /// FIFO): with the B3R-08 reservation-release recompute, prod now
    /// agrees with the model on this trace (both grant the queued
    /// chat-1 job). Pins the fixed behavior; remaining exact-order
    /// divergences under the full alphabet are counted by the safety
    /// replay's order-difference recording and tracked under B3-D02.
    #[test]
    fn refund_priority_trace_now_agrees_with_model() {
        let win = Duration::from_secs(10);
        let (g, c) = model_limits(1, Some(1), win);
        let mut d = ModelCompare::new(g, c);
        let t0 = base();
        let mut now = t0;
        let to_seq = |d: &ModelCompare, grants: Vec<Grant>| -> Vec<usize> {
            grants
                .iter()
                .map(|gr| d.prod_ids.iter().position(|id| *id == gr.job).unwrap())
                .collect()
        };
        d.enqueue(Some(1), OutboundPriority::NORMAL, 1, now);
        let first_grants = d.prod.grant_ready(now);
        assert_eq!(to_seq(&d, first_grants), vec![0]);
        let _ = d.model.grant_ready(now);
        d.enqueue(Some(1), OutboundPriority::NORMAL, 1, now);
        d.enqueue(Some(1), OutboundPriority::NORMAL, 1, now);
        let _ = d.prod.grant_ready(now);
        let _ = d.model.grant_ready(now);
        if let Some(seq) = d.model.oldest_pending() {
            d.cancel(seq, now);
        }
        let _ = d.prod.grant_ready(now);
        let _ = d.model.grant_ready(now);
        d.enqueue(Some(2), OutboundPriority::CRITICAL, 1, now);
        let _ = d.prod.grant_ready(now);
        let _ = d.model.grant_ready(now);
        if let Some(seq) = d.model.jobs.iter().position(|j| j.state == ModelJobState::InFlight) {
            d.complete(seq, true, now);
        }
        let prod_raw = d.prod.grant_ready(now);
        let prod_grants = to_seq(&d, prod_raw);
        let model_grants = d.model.grant_ready(now);
        // Post-B3R-08: prod and model agree on this trace (both grant
        // the queued chat-1 job after refund release).
        assert_eq!(prod_grants, vec![2], "prod refund-release outcome changed");
        assert_eq!(model_grants, vec![2], "model outcome changed");
        let _ = &mut now;
    }
}
