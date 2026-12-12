use std::{
    fmt,
    future::Future,
    sync::{Arc, Mutex},
};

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
    /// The returned future resolves when the dispatch cycle this call belongs
    /// to has fully finished (the update listener is stopped and all workers
    /// have drained their queues). It resolves even if it is first polled
    /// only after the shutdown has already completed, and several callers may
    /// wait on the same shutdown concurrently.
    ///
    /// The returned future keeps the token's lifetime (it must not outlive
    /// the token it was created from). Its auto-trait bounds follow the
    /// concrete opaque type and are pinned by the dispatcher's own usage;
    /// no additional `Sync` guarantee is promised here.
    ///
    /// Completion is tied to the dispatcher returning from its dispatch
    /// cycle. If the dispatching task is cancelled before that, the cycle
    /// ends ungracefully: the token transitions to its terminal cancelled
    /// state and admitted waiters are released (the cycle is over; this
    /// does not claim graceful completion) instead of hanging forever.
    /// A cancelled dispatcher cannot be restarted — drop it (which aborts
    /// any remaining workers) and create a new one (#208).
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
                // Cancelled is terminal (#208): no new shutdown can be
                // admitted to a cycle that will never run again.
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
            panic!(
                "Dispatching is already running: expected `Idle` state, found `{:?}`",
                lifecycle.phase
            );
        }
        lifecycle.phase = Phase::Running;
        drop(lifecycle);
        self.dispatcher_state.bump_version();
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        self.dispatcher_state.is_shutting_down()
    }

    /// Ends the current cycle because its future was dropped (task
    /// cancellation) while running or shutting down (#208).
    ///
    /// Transitions to the terminal `Cancelled` phase — distinct from a
    /// graceful `done` — and, if a shutdown was in flight, records the
    /// completion so admitted waiters are released instead of hanging
    /// forever. From `Idle`/`Cancelled` this is a no-op (a normally
    /// finished cycle already transitioned in `done`).
    pub(crate) fn cancelled(&self) {
        let (transitioned, was_shutting_down) = {
            let mut lifecycle =
                self.dispatcher_state.lifecycle.lock().expect("the lifecycle lock is not poisoned");
            let was_shutting_down = lifecycle.phase == Phase::ShuttingDown;
            let transitioned = matches!(lifecycle.phase, Phase::Running | Phase::ShuttingDown);
            if transitioned {
                lifecycle.phase = Phase::Cancelled;
            }
            if was_shutting_down {
                lifecycle.completions += 1;
            }
            (transitioned, was_shutting_down)
        };
        self.dispatcher_state.bump_version();
        // Only an actual transition to Cancelled is a cancellation to
        // warn about: the guard also drops after a normal graceful
        // completion (phase already Idle), which must stay silent.
        if was_shutting_down {
            log::warn!(
                "Dispatching was cancelled while shutting down; waiters released, dispatcher is \
                 terminal."
            );
        } else if transitioned {
            log::warn!(
                "Dispatching was cancelled; the dispatcher instance is terminal and cannot be \
                 restarted."
            );
        }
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
    /// Terminal state entered when the dispatch future is dropped
    /// mid-cycle (#208). No restart from here: the same `Dispatcher`
    /// instance must be dropped (aborting any remaining workers) and a
    /// new one created.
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

        const WAITERS: usize = 8;
        const ADMISSIONS_PER_WAITER: usize = 200;

        let token = ShutdownToken::new();
        let admissions = Arc::new(AtomicU64::new(0));

        // Back-to-back dispatch cycles, each ending in `done`, while
        // waiters admit concurrently from other threads.
        let dispatcher = tokio::spawn({
            let token = token.clone();
            async move {
                for _ in 0..WAITERS * ADMISSIONS_PER_WAITER / 4 {
                    token.start_dispatching();
                    tokio::task::yield_now().await;
                    token.done();
                }
            }
        });

        let mut waiters = Vec::new();
        for _ in 0..WAITERS {
            let token = token.clone();
            let admissions = Arc::clone(&admissions);
            waiters.push(tokio::spawn(async move {
                for _ in 0..ADMISSIONS_PER_WAITER {
                    if let Ok(future) = token.shutdown() {
                        admissions.fetch_add(1, Ordering::Relaxed);
                        future.await;
                    }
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
        assert!(completions > 0, "at least one cycle must have completed a shutdown");
        assert!(
            completions <= admissions.load(Ordering::Relaxed),
            "completions must never exceed admissions"
        );
        assert!(!token.is_shutting_down(), "every cycle must have ended in `done`");
    }
    /// Cancellation from `Running` is terminal (#208): no restart on the
    /// same token, and no new shutdown admissions.
    #[tokio::test]
    async fn cancelled_from_running_is_terminal() {
        let token = ShutdownToken::new();
        token.start_dispatching();
        token.cancelled();
        assert!(token.shutdown().is_err(), "cancelled dispatcher admits no new shutdown");
        // Repeated cancellation stays terminal and records no completion.
        token.cancelled();
        assert_eq!(token.dispatcher_state.completions(), 0);
    }

    #[test]
    #[should_panic(expected = "Dispatching is already running")]
    fn restart_after_cancellation_panics() {
        let token = ShutdownToken::new();
        token.start_dispatching();
        token.cancelled();
        token.start_dispatching();
    }

    /// A waiter admitted before cancellation is released by it (the cycle
    /// ended, ungracefully) instead of hanging forever.
    #[tokio::test]
    async fn cancellation_releases_admitted_waiter() {
        let token = ShutdownToken::new();
        token.start_dispatching();
        let waiter = token.shutdown().expect("the dispatcher is running");
        tokio::pin!(waiter);
        assert!(matches!(futures::poll!(waiter.as_mut()), std::task::Poll::Pending));

        token.cancelled();

        assert!(matches!(futures::poll!(waiter.as_mut()), std::task::Poll::Ready(())));
        assert_eq!(token.dispatcher_state.completions(), 1);
        assert!(token.shutdown().is_err());
    }

    /// Cancelling an idle token is a no-op cycle-wise: it must not poison
    /// a later legitimate start (the guard also fires after normal done()).
    #[tokio::test]
    async fn cancellation_from_idle_is_noop() {
        let token = ShutdownToken::new();
        token.cancelled();
        token.start_dispatching();
        token.done();
        token.cancelled();
        assert_eq!(token.dispatcher_state.completions(), 0);
        // And a fresh cycle can still run afterwards.
        token.start_dispatching();
        token.done();
    }
}
