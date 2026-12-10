#![cfg(feature = "drafter")]

//! Executable parity harness for #262: the same scripted event traces
//! (request / grant / cancel / penalty) are driven through the legacy
//! [`InProcessRateLimiter`] and the core-scheduler-backed
//! [`DrafterOutboundLimiter`] under one paused virtual clock. The
//! journal records grant times and order; parity scenarios must agree
//! exactly, and known divergences are pinned with their minimal trace
//! and reason instead of being silently smoothed over.
//!
//! Interval semantics are mapped to the core scheduler as rolling
//! `WindowLimit::new(1, interval)` windows (global and per-chat), never
//! as fixed windows. The facade is not changed by this slice: scenarios
//! that diverge describe what a future facade migration must resolve
//! (separate follow-up, backpressure policy after 0.21).
//!
//! Determinism notes: a request task signals after its first poll
//! (registration/enqueue is synchronous up to the first pending
//! point), and the outbound actor is snapshot-synced after every step,
//! so step ordering never depends on worker scheduling. Virtual time
//! is advanced exactly to deadlines (1s ticks), never jumped over
//! them.

use std::{collections::HashMap, sync::Arc, time::Duration};

use teloxide::{
    drafter::{
        DrafterOutboundLimiter, DrafterPermitCompletion, DrafterPriority, DrafterRateLimitKey,
        DrafterRateLimitScope, DrafterRateLimiter, DrafterRequestClass, InProcessRateLimiter,
    },
    types::ChatId,
};
use teloxide_core::outbound::{
    AgingPolicy, OutboundLimits, OutboundQueue, OutboundSettings, WindowLimit,
};
use tokio::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Request {
        id: u64,
        chat: i64,
        priority: DrafterPriority,
        /// Complete the granted permit with `RetryAfter` global instead
        /// of `Success`.
        complete_retry_after: Option<Duration>,
    },
    Advance(Duration),
    Cancel(u64),
    Penalize {
        scope: DrafterRateLimitScope,
        duration: Duration,
    },
}

impl Step {
    fn req(id: u64, chat: i64, priority: DrafterPriority) -> Self {
        Step::Request { id, chat, priority, complete_retry_after: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Grant {
    id: u64,
    at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Denied {
    id: u64,
    at_ms: u64,
    error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Journal {
    grants: Vec<Grant>,
    denied: Vec<Denied>,
}

#[derive(Clone, Copy)]
struct Cfg {
    per_chat: Duration,
    global: Duration,
    aging_quantum: Duration,
    queue_capacity: usize,
}

impl Cfg {
    fn std() -> Self {
        Self {
            per_chat: Duration::from_secs(1),
            global: Duration::from_secs(1),
            aging_quantum: Duration::from_secs(3600),
            queue_capacity: 1024,
        }
    }
}

async fn settle() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

fn noop_sync() -> std::future::Ready<()> {
    std::future::ready(())
}

/// Drives `steps` through limiters produced by `make` (one fresh
/// requester per `Request` step) and returns the grant/denial journal.
/// `sync` runs after every step (outbound: snapshot query forcing the
/// actor to process queued messages before virtual time moves on).
async fn run<L, S, Fut>(make: impl Fn() -> L, steps: &[Step], sync: S) -> Journal
where
    L: DrafterRateLimiter + Clone + Send + Sync + 'static,
    S: Fn() -> Fut,
    Fut: std::future::Future<Output = ()> + Send,
{
    let start = tokio::time::Instant::now();
    let journal = Arc::new(Mutex::new(Journal::default()));
    let penalizer = make();
    let mut handles: HashMap<u64, tokio::task::JoinHandle<()>> = HashMap::new();

    for step in steps {
        match step {
            Step::Request { id, chat, priority, complete_retry_after } => {
                let limiter = make();
                let journal = Arc::clone(&journal);
                let id = *id;
                let chat_id = *chat;
                let priority = *priority;
                let complete_retry_after = *complete_retry_after;
                let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
                let handle = tokio::spawn(async move {
                    let key = DrafterRateLimitKey { chat_id: ChatId(chat_id) };
                    // First poll registers the waiter / enqueues the job
                    // synchronously; signal only after it, so ordering
                    // never depends on worker scheduling.
                    let mut fut =
                        Box::pin(limiter.acquire(key, priority, DrafterRequestClass::Send));
                    let first = futures::poll!(fut.as_mut());
                    let _ = started_tx.send(());
                    let result = match first {
                        std::task::Poll::Ready(result) => result,
                        std::task::Poll::Pending => fut.await,
                    };
                    match result {
                        Ok(permit) => {
                            let at_ms = start.elapsed().as_millis() as u64;
                            journal.lock().await.grants.push(Grant { id, at_ms });
                            let completion = match complete_retry_after {
                                Some(duration) => DrafterPermitCompletion::RetryAfter {
                                    scope: DrafterRateLimitScope::Global,
                                    duration,
                                },
                                None => DrafterPermitCompletion::Success,
                            };
                            permit.complete(completion).await;
                        }
                        Err(err) => {
                            let at_ms = start.elapsed().as_millis() as u64;
                            journal.lock().await.denied.push(Denied {
                                id,
                                at_ms,
                                error: format!("{err:?}"),
                            });
                        }
                    }
                });
                handles.insert(id, handle);
                let _ = started_rx.await;
                settle().await;
            }
            Step::Advance(duration) => {
                tokio::time::advance(*duration).await;
                settle().await;
            }
            Step::Cancel(id) => {
                if let Some(handle) = handles.remove(id) {
                    handle.abort();
                }
                settle().await;
            }
            Step::Penalize { scope, duration } => {
                penalizer.penalize(*scope, *duration);
                settle().await;
            }
        }
        sync().await;
        settle().await;
    }

    for (_, handle) in handles {
        handle.abort();
    }
    settle().await;
    Arc::try_unwrap(journal).expect("journal tasks finished").into_inner()
}

fn inprocess_factory(cfg: Cfg) -> impl Fn() -> InProcessRateLimiter {
    // One shared limiter: clones share the budget state.
    let shared = InProcessRateLimiter::new(cfg.per_chat, cfg.global);
    move || shared.clone()
}

fn outbound_queue(cfg: Cfg) -> OutboundQueue {
    let mut global = Vec::new();
    if cfg.global > Duration::ZERO {
        global.push(WindowLimit::new(1, cfg.global));
    }
    let mut chat = Vec::new();
    if cfg.per_chat > Duration::ZERO {
        chat.push(WindowLimit::new(1, cfg.per_chat));
    }
    OutboundQueue::new_spawn(OutboundSettings {
        limits: OutboundLimits { global, chat },
        queue_capacity: cfg.queue_capacity,
        aging: AgingPolicy { quantum: cfg.aging_quantum, max_boost: u8::MAX },
    })
    .unwrap()
}

fn snapshot_sync(
    queue: OutboundQueue,
) -> impl Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    move || {
        let queue = queue.clone();
        Box::pin(async move {
            let _ = queue.handle().snapshot().await;
        })
    }
}

async fn both(cfg: Cfg, steps: &[Step]) -> (Journal, Journal) {
    let legacy = run(inprocess_factory(cfg), steps, noop_sync).await;
    let queue = outbound_queue(cfg);
    let outbound = run(
        {
            let queue = queue.clone();
            move || DrafterOutboundLimiter::new(queue.clone())
        },
        steps,
        snapshot_sync(queue),
    )
    .await;
    (legacy, outbound)
}

fn grants(pairs: &[(u64, u64)]) -> Vec<Grant> {
    pairs.iter().map(|&(id, at_ms)| Grant { id, at_ms }).collect()
}

const S: Duration = Duration::from_secs(1);

#[tokio::test(start_paused = true)]
async fn boundary_tick_before_and_exactly_at_interval() {
    let cfg = Cfg::std();
    let steps = vec![
        Step::req(1, 1, DrafterPriority::ChangedPreview),
        Step::req(2, 1, DrafterPriority::ChangedPreview),
        Step::Advance(Duration::from_millis(999)),
        Step::Advance(Duration::from_millis(1)),
    ];
    let (legacy, outbound) = both(cfg, &steps).await;
    let expected = grants(&[(1, 0), (2, 1000)]);
    assert_eq!(legacy.grants, expected);
    assert_eq!(outbound.grants, expected);
    assert_eq!(legacy.denied, outbound.denied);
}

#[tokio::test(start_paused = true)]
async fn two_chats_share_global_budget_but_not_chat_budget() {
    let cfg = Cfg { per_chat: 10 * S, global: S, ..Cfg::std() };
    let steps = vec![
        Step::req(1, 1, DrafterPriority::ChangedPreview),
        Step::req(2, 2, DrafterPriority::ChangedPreview),
        Step::req(3, 1, DrafterPriority::ChangedPreview),
        // Advance exactly to each deadline: overshooting a deadline
        // would shift grant timestamps to the jump target.
        Step::Advance(S),
        Step::Advance(9 * S),
    ];
    let (legacy, outbound) = both(cfg, &steps).await;
    let expected = grants(&[(1, 0), (2, 1000), (3, 10_000)]);
    assert_eq!(legacy.grants, expected);
    assert_eq!(outbound.grants, expected);
}

/// Divergence (pinned): the first candidate blocked by a full window
/// reserves that window in the core scheduler and is granted first at
/// expiry, ahead of later higher-priority waiters (parked as
/// `Reserved`). The legacy limiter re-evaluates nominal priority among
/// all available waiters at the deadline, so the later `Final` wins.
/// After the reservation owner grants, parked candidates compete by
/// priority in both implementations (4 before 3). FIFO among equals
/// holds in both.
#[tokio::test(start_paused = true)]
async fn priority_arrival_diverges_due_to_reservation_owner() {
    let cfg = Cfg::std();
    let steps = vec![
        Step::req(1, 1, DrafterPriority::ChangedPreview),
        Step::req(2, 1, DrafterPriority::ChangedPreview),
        Step::req(3, 1, DrafterPriority::ChangedPreview),
        Step::req(4, 1, DrafterPriority::Final),
        Step::Advance(S),
        Step::Advance(S),
        Step::Advance(S),
    ];
    let (legacy, outbound) = both(cfg, &steps).await;
    assert_eq!(legacy.grants, grants(&[(1, 0), (4, 1000), (2, 2000), (3, 3000)]));
    assert_eq!(outbound.grants, grants(&[(1, 0), (2, 1000), (4, 2000), (3, 3000)]));
}

#[tokio::test(start_paused = true)]
async fn cancel_head_waiter_consumes_no_budget() {
    let cfg = Cfg::std();
    let steps = vec![
        Step::req(1, 1, DrafterPriority::ChangedPreview),
        Step::req(2, 1, DrafterPriority::ChangedPreview),
        Step::req(3, 1, DrafterPriority::ChangedPreview),
        Step::Cancel(2),
        Step::Advance(S),
    ];
    let (legacy, outbound) = both(cfg, &steps).await;
    let expected = grants(&[(1, 0), (3, 1000)]);
    assert_eq!(legacy.grants, expected);
    assert_eq!(outbound.grants, expected);
}

#[tokio::test(start_paused = true)]
async fn cancel_middle_waiter_consumes_no_budget() {
    let cfg = Cfg::std();
    let steps = vec![
        Step::req(1, 1, DrafterPriority::ChangedPreview),
        Step::req(2, 1, DrafterPriority::ChangedPreview),
        Step::req(3, 1, DrafterPriority::ChangedPreview),
        Step::req(4, 1, DrafterPriority::ChangedPreview),
        Step::Cancel(3),
        Step::Advance(S),
        Step::Advance(S),
    ];
    let (legacy, outbound) = both(cfg, &steps).await;
    let expected = grants(&[(1, 0), (2, 1000), (4, 2000)]);
    assert_eq!(legacy.grants, expected);
    assert_eq!(outbound.grants, expected);
}

#[tokio::test(start_paused = true)]
async fn penalty_while_waiting_extends_deadline_from_now() {
    let cfg = Cfg::std();
    let steps = vec![
        Step::req(1, 1, DrafterPriority::ChangedPreview),
        Step::req(2, 1, DrafterPriority::ChangedPreview),
        Step::Penalize { scope: DrafterRateLimitScope::Chat(ChatId(1)), duration: 5 * S },
        Step::Advance(3 * S),
        // Extension while request 2 is waiting: deadline moves from
        // t=5s to t=3s+5s=8s in both implementations.
        Step::Penalize { scope: DrafterRateLimitScope::Chat(ChatId(1)), duration: 5 * S },
        Step::Advance(2 * S),
        Step::Advance(3 * S),
    ];
    let (legacy, outbound) = both(cfg, &steps).await;
    let expected = grants(&[(1, 0), (2, 8000)]);
    assert_eq!(legacy.grants, expected);
    assert_eq!(outbound.grants, expected);
}

/// Divergence (pinned): a granted permit completed with `RetryAfter`
/// penalizes only the scheduler-backed limiter. The legacy permit is a
/// no-op lease (`completion_handles_retry_after() == false`); its
/// callers must route retry-after through `penalize`. A facade migration
/// must reconcile this completion channel explicitly.
#[tokio::test(start_paused = true)]
async fn permit_completion_retry_after_diverges() {
    let cfg = Cfg::std();
    let mut steps = vec![
        Step::Request {
            id: 1,
            chat: 1,
            priority: DrafterPriority::ChangedPreview,
            complete_retry_after: Some(5 * S),
        },
        Step::req(2, 1, DrafterPriority::ChangedPreview),
    ];
    for _ in 0..5 {
        steps.push(Step::Advance(S));
    }
    let (legacy, outbound) = both(cfg, &steps).await;
    assert_eq!(
        legacy.grants,
        grants(&[(1, 0), (2, 1000)]),
        "legacy NoopPermitLease ignores completion"
    );
    assert_eq!(outbound.grants, grants(&[(1, 0), (2, 5000)]), "core applies completion penalty");
}

/// Divergence (pinned): core priority aging (quantum 1s here) lifts a
/// long-waiting request above a later higher-nominal-priority one when
/// the penalty freezing both expires. The legacy limiter has no aging
/// and always prefers the higher nominal priority.
#[tokio::test(start_paused = true)]
async fn aging_diverges_for_long_waiting_low_priority() {
    // Both requests are frozen by a 100s chat penalty. Request 2
    // (ChangedPreview, NORMAL=128) waits the full 100 quanta;
    // request 3 (SegmentCommit, INTERACTIVE=192) arrives at t=90s.
    // At expiry, core aging lifts request 2 to 128+100=228 above
    // request 3's 192+10=202, so it grants first; the legacy limiter
    // has no aging and prefers the higher nominal priority.
    let cfg = Cfg { aging_quantum: S, ..Cfg::std() };
    let mut steps = vec![
        Step::Penalize { scope: DrafterRateLimitScope::Chat(ChatId(1)), duration: 100 * S },
        Step::req(2, 1, DrafterPriority::ChangedPreview),
    ];
    for _ in 0..90 {
        steps.push(Step::Advance(S));
    }
    steps.push(Step::req(3, 1, DrafterPriority::SegmentCommit));
    for _ in 0..11 {
        steps.push(Step::Advance(S));
    }
    let (legacy, outbound) = both(cfg, &steps).await;
    assert_eq!(legacy.grants, grants(&[(3, 100_000), (2, 101_000)]));
    assert_eq!(outbound.grants, grants(&[(2, 100_000), (3, 101_000)]));
}

/// Divergence (pinned): the core queue is bounded (`QueueFull` at
/// capacity) while the legacy limiter's waiter vec is unbounded. The
/// bound/backpressure policy for a facade is a separate post-0.21
/// decision (#262); this trace records the current mismatch.
#[tokio::test(start_paused = true)]
async fn queue_bound_diverges() {
    let cfg = Cfg { queue_capacity: 4, ..Cfg::std() };
    let steps = vec![
        Step::req(1, 1, DrafterPriority::ChangedPreview),
        Step::req(2, 1, DrafterPriority::ChangedPreview),
        Step::req(3, 1, DrafterPriority::ChangedPreview),
        Step::req(4, 1, DrafterPriority::ChangedPreview),
        Step::req(5, 1, DrafterPriority::ChangedPreview),
        Step::req(6, 1, DrafterPriority::ChangedPreview),
    ];
    let (legacy, outbound) = both(cfg, &steps).await;
    assert_eq!(legacy.grants, grants(&[(1, 0)]));
    assert!(legacy.denied.is_empty(), "legacy limiter never denies: {:?}", legacy.denied);
    assert_eq!(outbound.grants, grants(&[(1, 0)]));
    assert_eq!(outbound.denied.len(), 1, "exactly the over-capacity request is denied");
    assert_eq!(outbound.denied[0].id, 6);
    assert_eq!(outbound.denied[0].at_ms, 0);
    assert!(
        outbound.denied[0].error.contains("QueueFull"),
        "expected QueueFull denial, got {}",
        outbound.denied[0].error
    );
}

/// Divergence (pinned, by design): clones of one `DrafterOutboundLimiter`
/// share one serial lane, whose head is granted strictly FIFO regardless
/// of priority. The legacy shared limiter reorders by priority across
/// all concurrent acquirers. A facade must therefore map legacy callers
/// onto per-requester lanes (as `for_drafter` does) and cannot simply
/// clone one adapter.
#[tokio::test(start_paused = true)]
async fn same_lane_serial_fifo_diverges() {
    let cfg = Cfg::std();
    let steps = vec![
        Step::req(1, 1, DrafterPriority::ChangedPreview),
        Step::req(2, 1, DrafterPriority::RefreshPreview),
        Step::req(3, 1, DrafterPriority::Final),
        Step::Advance(S),
        Step::Advance(S),
    ];

    let legacy = run(inprocess_factory(cfg), &steps, noop_sync).await;
    assert_eq!(legacy.grants, grants(&[(1, 0), (3, 1000), (2, 2000)]));

    let queue = outbound_queue(cfg);
    let shared = DrafterOutboundLimiter::new(queue.clone());
    let same_lane = run(move || shared.clone(), &steps, snapshot_sync(queue)).await;
    assert_eq!(same_lane.grants, grants(&[(1, 0), (2, 1000), (3, 2000)]));
}
