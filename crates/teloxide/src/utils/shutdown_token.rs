use std::{fmt, future::Future, sync::Arc};

#[cfg(not(all(test, teloxide_loom_pilot)))]
use std::sync::Mutex;

/// In the loom pilot build (custom cfg `teloxide_loom_pilot`, passed
/// only for the single filtered test invocation) the lifecycle lock
/// uses Loom's modeled mutex so the shutdown admission/completion
/// transitions can be exhaustively interleaved by the loom checker
/// (#379 pilot). The alias is test-only: production code always keeps
/// `std::sync::Mutex` and cannot panic outside a loom model. A
/// global loom cfg is deliberately not used: it breaks unrelated
/// dependencies that carry their own loom cfg paths, and a cargo
/// feature would taint every test in the binary. The tokio `watch`
/// mirror is not loom-modeled: it is a wakeup-only level-triggered
/// hint (observers re-read canonical state), an explicit assumption of
/// the pilot, not a proved property.
#[cfg(all(test, teloxide_loom_pilot))]
use loom::sync::Mutex;

use tokio::sync::watch;

/// A token which used to shutdown [`Dispatcher`].
///
/// [`Dispatcher`]: crate::dispatching::Dispatcher
#[derive(Clone)]
pub struct ShutdownToken {
    dispatcher_state: Arc<DispatcherState>,
}

/// This error is returned from [`ShutdownToken::shutdown`] when trying to
/// shutdown an idle [`Dispatcher`].
///
/// [`Dispatcher`]: crate::dispatching::Dispatcher
#[derive(Debug)]
pub struct IdleShutdownError;

impl ShutdownToken {
    /// Tries to shutdown dispatching.
    ///
    /// Returns an error if the dispatcher is idle at the moment.
    ///
    /// If you don't need to wait for shutdown, the returned future can be
    /// ignored.
    ///
    /// The returned future resolves when the dispatch cycle has ended.
    /// On graceful shutdown the listener stops and the workers drain.
    /// If the dispatch future is dropped, admitted waiters also resolve,
    /// but this does not guarantee that the workers drained. Drop the
    /// cancelled dispatcher to abort outstanding workers and create a new one.
    ///
    /// The future also resolves if it is first polled after the cycle ends.
    /// Several callers may wait on the same cycle concurrently. The future
    /// cannot outlive this token.
    pub fn shutdown(&self) -> Result<impl Future<Output = ()> + '_, IdleShutdownError> {
        let state: &Arc<DispatcherState> = &self.dispatcher_state;

        // Admission, the decision to join an in-flight shutdown and the
        // capture of the completion target are ONE transition under the
        // lifecycle lock: `done` cannot complete a shutdown in between, so
        // an accepted caller's target is always the very completion its
        // cycle will produce (or has just produced).
        let target = {
            let mut lifecycle = state.lifecycle.lock().expect("the lifecycle lock is not poisoned");
            match lifecycle.phase {
                Phase::Running => {
                    lifecycle.phase = Phase::ShuttingDown;
                    lifecycle.completions + 1
                }
                Phase::ShuttingDown => {
                    // Join the shutdown that is already in flight: it
                    // completes with exactly one more completion.
                    lifecycle.completions + 1
                }
                Phase::Idle | Phase::Cancelled => return Err(IdleShutdownError),
            }
        };
        state.bump_version();

        let mut version = state.state_version.subscribe();
        // Mark the version observed at creation time as seen, so the wait is
        // driven by the canonical state rather than by notification
        // registration order.
        let _ = version.borrow_and_update();

        Ok(async move {
            log::info!("Trying to shutdown the dispatcher...");
            loop {
                // The canonical completion count, read from the same
                // synchronized state the completion is recorded in.
                if state.completions() >= target {
                    return;
                }
                if version.changed().await.is_err() {
                    // The sender lives in the shared state that the borrowed
                    // token keeps alive: the channel cannot close while this
                    // future exists. Reached only if that invariant is broken;
                    // resolving keeps a broken waiter from hanging forever.
                    return;
                }
            }
        })
    }

    pub(crate) fn new() -> Self {
        let (state_version, _) = watch::channel(0_u64);
        Self {
            dispatcher_state: Arc::new(DispatcherState {
                lifecycle: Mutex::new(Lifecycle { phase: Phase::Idle, completions: 0 }),
                state_version,
            }),
        }
    }

    /// Waits until a shutdown has been requested.
    ///
    /// This observation is level-triggered: it resolves when the canonical
    /// state already holds a shutdown request, or when one is made after this
    /// call — regardless of whether an observer was registered, or even
    /// polled, while the request happened. A waiter that only registers after
    /// processing an update still observes a stop that was requested in
    /// between.
    pub(crate) async fn wait_for_changes(&self) {
        let state: &Arc<DispatcherState> = &self.dispatcher_state;
        let mut version = state.state_version.subscribe();
        let _ = version.borrow_and_update();

        loop {
            // Check the canonical state, not the notification: a stop
            // requested before (or between) polls must be observed here.
            if state.is_shutting_down() {
                return;
            }
            if version.changed().await.is_err() {
                // The sender lives in the shared state that the borrowed
                // token keeps alive; see `shutdown`.
                std::future::pending::<()>().await;
            }
        }
    }

    pub(crate) fn start_dispatching(&self) {
        let mut lifecycle =
            self.dispatcher_state.lifecycle.lock().expect("the lifecycle lock is not poisoned");
        if lifecycle.phase != Phase::Idle {
            let phase = lifecycle.phase;
            drop(lifecycle);
            panic!("Dispatching is already running: expected `Idle` state, found `{:?}`", phase);
        }
        lifecycle.phase = Phase::Running;
        drop(lifecycle);
        self.dispatcher_state.bump_version();
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        self.dispatcher_state.is_shutting_down()
    }

    pub(crate) fn cancelled(&self) {
        {
            let mut lifecycle =
                self.dispatcher_state.lifecycle.lock().expect("the lifecycle lock is not poisoned");
            match lifecycle.phase {
                Phase::Idle | Phase::Cancelled => return,
                Phase::Running => {}
                Phase::ShuttingDown => lifecycle.completions += 1,
            }
            lifecycle.phase = Phase::Cancelled;
        }
        self.dispatcher_state.bump_version();
        log::warn!("Dispatching was cancelled; the dispatcher cannot be restarted.");
    }

    pub(crate) fn done(&self) {
        // The phase transition and the completion record are one atomic
        // transition under the lifecycle lock: a shutdown request can be
        // admitted either entirely before (and is satisfied by the increment)
        // or entirely after this `done` (and is rejected as idle) — it can
        // never fall into a gap.
        let completed_a_shutdown = {
            let mut lifecycle =
                self.dispatcher_state.lifecycle.lock().expect("the lifecycle lock is not poisoned");
            let was_shutting_down = lifecycle.phase == Phase::ShuttingDown;
            lifecycle.phase = Phase::Idle;
            if was_shutting_down {
                lifecycle.completions += 1;
            }
            was_shutting_down
        };

        self.dispatcher_state.bump_version();

        if completed_a_shutdown {
            log::info!("Dispatching has been shut down.");
        } else {
            log::info!("Dispatching has been stopped (listener returned `None`).");
        }
    }
}

impl fmt::Display for IdleShutdownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Dispatcher was idle and as such couldn't be shut down")
    }
}

impl std::error::Error for IdleShutdownError {}

struct DispatcherState {
    /// The canonical lifecycle state: the dispatch phase and the number of
    /// dispatch cycles that have completed a requested shutdown. Every
    /// transition (admission, target capture, join decision, completion) is
    /// an atomic step under this lock; the `state_version` channel below is
    /// a derived mirror used only for waking observers, never a second
    /// source of truth.
    lifecycle: Mutex<Lifecycle>,
    /// Bumped on every lifecycle transition. Observers wait on it and
    /// re-read the canonical state, which makes observation
    /// level-triggered: coalesced or unobserved transitions are caught by
    /// the canonical re-check.
    state_version: watch::Sender<u64>,
}

impl DispatcherState {
    fn is_shutting_down(&self) -> bool {
        self.lifecycle.lock().expect("the lifecycle lock is not poisoned").phase
            == Phase::ShuttingDown
    }

    fn completions(&self) -> u64 {
        self.lifecycle.lock().expect("the lifecycle lock is not poisoned").completions
    }

    fn bump_version(&self) {
        self.state_version.send_modify(|version| {
            *version += 1;
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Running,
    ShuttingDown,
    Idle,
    Cancelled,
}

/// The canonical lifecycle state: the dispatch phase and the number of
/// completed shutdowns. Guarded by the `Mutex` in [`DispatcherState`].
struct Lifecycle {
    phase: Phase,
    completions: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A late waiter — a `shutdown` future that is first polled only after
    /// the shutdown has already completed — must resolve instead of waiting
    /// for a notification that has already fired.
    #[tokio::test]
    async fn late_waiter_resolves_after_completion() {
        let token = ShutdownToken::new();

        token.start_dispatching();
        let future = token.shutdown().expect("the dispatcher is running");

        // Complete the shutdown while the future has not been polled yet.
        token.done();

        future.await;
        assert_eq!(token.dispatcher_state.completions(), 1);
    }

    /// Boundary test: an admission interleaved between the start of a
    /// dispatch cycle and its `done` — whose target is captured after
    /// `done` finished — must still resolve. Admission and target capture
    /// are one atomic transition, so the captured target is the completion
    /// `done` has just recorded.
    #[tokio::test]
    async fn completion_between_admission_and_first_poll_resolves() {
        let token = ShutdownToken::new();

        token.start_dispatching();
        let future = token.shutdown().expect("the dispatcher is running");
        // The cycle ends (naturally or via shutdown) after the admission.
        token.done();

        tokio::pin!(future);
        assert!(matches!(futures::poll!(future.as_mut()), std::task::Poll::Ready(())));
        assert_eq!(token.dispatcher_state.completions(), 1);
    }

    /// A cycle that ends without a shutdown request does not record a
    /// completion, and a shutdown requested after it is rejected as idle.
    #[tokio::test]
    async fn completion_before_admission_is_rejected_as_idle() {
        let token = ShutdownToken::new();

        token.start_dispatching();
        // The cycle ends without a shutdown request.
        token.done();

        assert!(token.shutdown().is_err());
        assert_eq!(token.dispatcher_state.completions(), 0);
    }

    /// Several waiters created before and after the completion must all
    /// resolve.
    #[tokio::test]
    async fn multiple_concurrent_and_late_waiters_resolve() {
        use std::task::Poll;

        let token = ShutdownToken::new();

        token.start_dispatching();
        let early = token.shutdown().expect("the dispatcher is running");
        tokio::pin!(early);
        // Register the first waiter: while the shutdown is not complete, the
        // future is pending.
        assert!(matches!(futures::poll!(early.as_mut()), Poll::Pending));

        // A second caller joining the same shutdown, whose future has not
        // been polled at all yet.
        let second = token.shutdown().expect("the dispatcher is shutting down");

        token.done();

        // Both waiters resolve: the registered one and the never-polled one.
        assert!(matches!(futures::poll!(early.as_mut()), Poll::Ready(())));
        tokio::pin!(second);
        assert!(matches!(futures::poll!(second.as_mut()), Poll::Ready(())));

        // A waiter created after the completion is rejected: the dispatcher
        // is idle after shutdown.
        assert!(token.shutdown().is_err());
    }

    /// A completion from one dispatch cycle must not satisfy a waiter of a
    /// later cycle: after a restart, a new shutdown waits for the new
    /// completion.
    #[tokio::test]
    async fn restart_requires_a_new_completion() {
        use std::task::Poll;

        let token = ShutdownToken::new();

        // Cycle 1: a completed shutdown; the waiter is only awaited after the
        // completion, covering the late-poll path too.
        token.start_dispatching();
        let first = token.shutdown().expect("the dispatcher is running");
        token.done();
        first.await;
        assert_eq!(token.dispatcher_state.completions(), 1);

        // Cycle 2: a new shutdown must wait for a *new* completion.
        token.start_dispatching();
        let second = token.shutdown().expect("the dispatcher is running");
        tokio::pin!(second);

        // The waiter is not satisfied by the previous cycle's completion.
        assert!(matches!(futures::poll!(second.as_mut()), Poll::Pending));
        assert!(matches!(futures::poll!(second.as_mut()), Poll::Pending));

        token.done();
        assert!(matches!(futures::poll!(second.as_mut()), Poll::Ready(())));
        assert_eq!(token.dispatcher_state.completions(), 2);
    }

    /// Shutting down an idle dispatcher is rejected, both before any dispatch
    /// and after a cycle that ended without a shutdown request.
    #[tokio::test]
    async fn idle_shutdown_is_rejected() {
        let token = ShutdownToken::new();

        assert!(token.shutdown().is_err(), "an idle dispatcher cannot be shut down");

        // A cycle that ends without a shutdown request leaves the dispatcher
        // idle and must not increment the completion counter.
        token.start_dispatching();
        token.done();
        assert_eq!(token.dispatcher_state.completions(), 0);
        assert!(token.shutdown().is_err(), "an idle dispatcher cannot be shut down");
    }

    /// The stop observation is level-triggered: a waiter that was never
    /// polled while the stop was requested still observes it on its first
    /// poll. With a notify-based signal this waiter would be lost.
    #[tokio::test]
    async fn wait_for_changes_observes_a_stop_without_a_registered_waiter() {
        use std::task::Poll;

        let token = ShutdownToken::new();
        token.start_dispatching();

        // Created but never polled while the stop happens: no waiter is
        // registered at notification time.
        let wait = token.wait_for_changes();
        tokio::pin!(wait);

        drop(token.shutdown().expect("the dispatcher is running"));
        assert!(matches!(futures::poll!(wait.as_mut()), Poll::Ready(())));
    }

    /// Transitions that are not a shutdown must not resolve the observation,
    /// and a stop requested after them must still be observed.
    #[tokio::test]
    async fn wait_for_changes_resolves_only_on_a_stop() {
        use std::task::Poll;

        let token = ShutdownToken::new();

        let wait = token.wait_for_changes();
        tokio::pin!(wait);

        // A cycle starts (a transition) — not a stop.
        token.start_dispatching();
        assert!(matches!(futures::poll!(wait.as_mut()), Poll::Pending));

        // A cycle ends without a shutdown request — still not a stop.
        token.done();
        assert!(matches!(futures::poll!(wait.as_mut()), Poll::Pending));

        // A stop requested after those transitions is observed.
        token.start_dispatching();
        drop(token.shutdown().expect("the dispatcher is running"));
        assert!(matches!(futures::poll!(wait.as_mut()), Poll::Ready(())));
    }

    /// Boundary test: a stop requested while an observer is parked mid-wait
    /// resolves it, including when the request interleaves with the
    /// observer's registration.
    #[tokio::test]
    async fn wait_for_changes_observes_a_stop_requested_while_waiting() {
        use std::task::Poll;

        let token = ShutdownToken::new();
        token.start_dispatching();

        let wait = token.wait_for_changes();
        tokio::pin!(wait);
        // Register the observer.
        assert!(matches!(futures::poll!(wait.as_mut()), Poll::Pending));

        drop(token.shutdown().expect("the dispatcher is running"));
        assert!(matches!(futures::poll!(wait.as_mut()), Poll::Ready(())));
    }

    /// Concurrency evidence for the lifecycle lock invariants: admissions,
    /// joins and completions interleaved across threads must never lose a
    /// waiter. Every admitted future resolves, the completion count never
    /// exceeds the number of admissions, and the final phase is `Idle`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_admission_join_and_completion_never_lose_a_waiter() {
        use std::{
            sync::atomic::{AtomicU64, Ordering},
            time::Duration,
        };

        use tokio::sync::Barrier;

        const WAITERS: usize = 8;
        const CYCLES: usize = 200;

        let token = ShutdownToken::new();
        let admissions = Arc::new(AtomicU64::new(0));
        let phase = Arc::new(Barrier::new(WAITERS + 1));

        // Every other cycle guarantees one admission before completion.
        // On the other cycles all waiters race completion from Running;
        // the guaranteed cycles additionally race joins from ShuttingDown.
        // The last rendezvous prevents old attempts spilling into a new cycle.
        let dispatcher = tokio::spawn({
            let token = token.clone();
            let phase = Arc::clone(&phase);
            async move {
                for _ in 0..CYCLES {
                    token.start_dispatching();
                    phase.wait().await;
                    phase.wait().await;
                    token.done();
                    phase.wait().await;
                }
            }
        });

        let mut waiters = Vec::new();
        for index in 0..WAITERS {
            let token = token.clone();
            let admissions = Arc::clone(&admissions);
            let phase = Arc::clone(&phase);
            waiters.push(tokio::spawn(async move {
                for cycle in 0..CYCLES {
                    phase.wait().await;
                    let early = if index == 0 && cycle % 2 == 0 {
                        Some(token.shutdown().expect("completion is still gated"))
                    } else {
                        None
                    };
                    phase.wait().await;
                    if let Some(future) = early.or_else(|| token.shutdown().ok()) {
                        admissions.fetch_add(1, Ordering::Relaxed);
                        future.await;
                    }
                    phase.wait().await;
                }
            }));
        }

        tokio::time::timeout(Duration::from_secs(30), async move {
            dispatcher.await.expect("the dispatcher task must not panic");
            for waiter in waiters {
                waiter.await.expect("a waiter task must not panic");
            }
        })
        .await
        .expect("admitted shutdown futures must resolve without hanging");

        let completions = token.dispatcher_state.completions();
        assert!(
            completions >= (CYCLES / 2) as u64,
            "every deliberately admitted cycle must complete a shutdown"
        );
        assert!(
            completions <= admissions.load(Ordering::Relaxed),
            "completions must never exceed admissions"
        );
        assert!(!token.is_shutting_down(), "every cycle must have ended in `done`");
    }

    #[test]
    fn cancelled_cycle_cannot_restart_or_poison_the_token() {
        let token = ShutdownToken::new();
        token.start_dispatching();
        token.cancelled();
        token.cancelled();
        assert_eq!(token.dispatcher_state.completions(), 0);
        let restart = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            token.start_dispatching();
        }));
        assert!(restart.is_err());
        assert!(token.shutdown().is_err());
    }
}

/// #379 Loom pilot: exhaustively interleaves the synchronous lifecycle
/// transitions (admission in `shutdown()` before any await, joining an
/// in-flight shutdown, `done()`, restart via `start_dispatching()`,
/// and `cancelled()`) across loom threads.
///
/// Models proved within loom 0.7.3 defaults (max_threads=5 — these
/// models use at most 4 loom threads incl. main; max_branches=1000;
/// preemption bound unbounded by default):
/// - single cycle: completions never exceeds 1, and exactly one completion is
///   recorded iff at least one `shutdown()` admission succeeded — a `done()`
///   racing ahead of all admissions leaves completions at 0 and later
///   admissions are rejected as idle.
/// - restart: a guaranteed admission in each of two cycles (with a racing
///   join/`done()` in each) records exactly one completion per cycle, so
///   `completions == 2` at the end.
/// - cancelled: racing admission/`cancelled()` records a completion iff the
///   admission won, ends in `Phase::Cancelled`, rejects later shutdown
///   admissions, and a second `cancelled()` is a no-op.
///
/// Assumptions / unsupported: the tokio `watch` mirror is assumed to
/// be a level-triggered wakeup (observers re-read canonical state; see
/// `DispatcherState`), not loom-modeled, and the async waiter futures
/// are not polled here — only the synchronous transitions that must be
/// atomic are modeled. Tokio-level waiter behavior (late/never-polled
/// waiters, level-triggered observation) is covered, separately, by
/// the tokio tests in this module: `late_waiter_resolves_after_completion`,
/// `completion_between_admission_and_first_poll_resolves`,
/// `multiple_concurrent_and_late_waiters_resolve`,
/// `restart_requires_a_new_completion`,
/// `wait_for_changes_observes_a_stop_without_a_registered_waiter`,
/// `wait_for_changes_resolves_only_on_a_stop`, and
/// `wait_for_changes_observes_a_stop_requested_while_waiting`.
/// This pilot is an optional local check, not a CI gate. One-command
/// reproducible invocation (verified verbatim from a clean target
/// directory; the filter runs only the `loom_*` tests, other tests in
/// the binary are not run):
/// `RUSTFLAGS="--cfg teloxide_loom_pilot" cargo test -p teloxide --lib loom_`
#[cfg(all(test, teloxide_loom_pilot))]
mod loom_tests {
    use super::{Phase, ShutdownToken};

    #[test]
    fn loom_shutdown_admission_is_exactly_once() {
        loom::model(|| {
            let token = ShutdownToken::new();
            token.start_dispatching();

            let t1 = token.clone();
            let a = loom::thread::spawn(move || t1.shutdown().is_ok());
            let t2 = token.clone();
            let b = loom::thread::spawn(move || t2.shutdown().is_ok());
            let t3 = token.clone();
            let c = loom::thread::spawn(move || {
                t3.done();
            });

            let a_ok = a.join().unwrap();
            let b_ok = b.join().unwrap();
            c.join().unwrap();

            let completions = token.dispatcher_state.completions();
            assert!(completions <= 1, "completions must never exceed 1, got {completions}");
            assert_eq!(
                completions == 1,
                a_ok || b_ok,
                "a completion is recorded iff some shutdown admission succeeded (a_ok={a_ok}, \
                 b_ok={b_ok}, completions={completions})"
            );
        });
    }

    /// Two cycles back to back (`done` -> `start_dispatching` again ->
    /// second shutdown -> `done`). Loom's default `max_threads=5`
    /// counts every spawned thread in the model, so two fresh racing
    /// pairs (6 spawns + main) would exceed it; instead the same two
    /// threads (racing joiner, completer) serve both cycles, gated by
    /// loom mpsc channels, and main performs one guaranteed admission
    /// per cycle before releasing them. Each cycle must record
    /// exactly one completion: `completions == 2`.
    #[test]
    fn loom_restart_second_cycle_is_exactly_once() {
        loom::model(|| {
            let token = ShutdownToken::new();

            let (joiner_tx, joiner_rx) = loom::sync::mpsc::channel::<()>();
            let (completer_tx, completer_rx) = loom::sync::mpsc::channel::<()>();
            let (done_tx, done_rx) = loom::sync::mpsc::channel::<()>();

            // Racing joiner: one join attempt per cycle.
            let joiner = {
                let token = token.clone();
                loom::thread::spawn(move || {
                    for _ in 0..2 {
                        joiner_rx.recv().unwrap();
                        let _ = token.shutdown().is_ok();
                    }
                })
            };
            // Completer: one `done()` per cycle, then signals main.
            let completer = {
                let token = token.clone();
                loom::thread::spawn(move || {
                    for _ in 0..2 {
                        completer_rx.recv().unwrap();
                        token.done();
                        done_tx.send(()).unwrap();
                    }
                })
            };

            for cycle in 1..=2_u64 {
                token.start_dispatching();
                // Guaranteed admission for this cycle: the completer is
                // still gated, so this cannot lose the race.
                assert!(token.shutdown().is_ok(), "cycle {cycle}: first admission must succeed");
                joiner_tx.send(()).unwrap();
                completer_tx.send(()).unwrap();
                done_rx.recv().unwrap();

                assert_eq!(
                    token.dispatcher_state.completions(),
                    cycle,
                    "exactly one completion per cycle after cycle {cycle}"
                );
                assert_eq!(
                    token.dispatcher_state.lifecycle.lock().expect("not poisoned").phase,
                    Phase::Idle,
                    "cycle {cycle} must end idle"
                );
            }

            joiner.join().unwrap();
            completer.join().unwrap();
        });
    }

    /// `cancelled()` racing a shutdown admission: the completion is
    /// recorded iff the admission transitioned to `ShuttingDown`
    /// first; either way the token ends terminally `Cancelled`,
    /// rejects further shutdowns, and a second `cancelled()` is a
    /// no-op.
    #[test]
    fn loom_cancelled_race_is_exactly_once() {
        loom::model(|| {
            let token = ShutdownToken::new();
            token.start_dispatching();

            let t = token.clone();
            let admission = loom::thread::spawn(move || t.shutdown().is_ok());
            let t = token.clone();
            let canceller = loom::thread::spawn(move || t.cancelled());
            let a_ok = admission.join().unwrap();
            canceller.join().unwrap();

            let completions = token.dispatcher_state.completions();
            assert_eq!(
                completions == 1,
                a_ok,
                "cancelled() from ShuttingDown records the completion, from Running it does not \
                 (a_ok={a_ok}, completions={completions})"
            );
            assert_eq!(
                token.dispatcher_state.lifecycle.lock().expect("not poisoned").phase,
                Phase::Cancelled
            );
            assert!(token.shutdown().is_err(), "a cancelled token rejects shutdown");

            token.cancelled();
            assert_eq!(
                token.dispatcher_state.completions(),
                completions,
                "second cancelled() is a no-op"
            );
        });
    }
}
