use std::{
    fmt,
    future::Future,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
};

use tokio::sync::{watch, Notify};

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
    pub fn shutdown(&self) -> Result<impl Future<Output = ()> + '_, IdleShutdownError> {
        match shutdown_inner(&self.dispatcher_state) {
            Ok(()) | Err(Ok(AlreadyShuttingDown)) => {
                let mut completions = self.dispatcher_state.shutdown_completions.subscribe();
                // The dispatch cycle this call belongs to completes with
                // exactly one increment of the completion counter, performed
                // after all workers have finished. Waiting for the counter to
                // reach the target therefore works for any waiter, whenever
                // its future is first polled — including after the shutdown
                // has already completed, and across dispatcher restarts.
                let target = *completions.borrow_and_update() + 1;
                Ok(async move {
                    log::info!("Trying to shutdown the dispatcher...");
                    while *completions.borrow_and_update() < target {
                        if completions.changed().await.is_err() {
                            // The sender lives in the shared state, which this
                            // receiver also keeps alive; the channel cannot
                            // close while the future exists.
                            return;
                        }
                    }
                })
            }
            Err(Err(err)) => Err(err),
        }
    }

    pub(crate) fn new() -> Self {
        let (shutdown_completions, _) = watch::channel(0);
        Self {
            dispatcher_state: Arc::new(DispatcherState {
                inner: AtomicU8::new(ShutdownState::Idle as _),
                notify: <_>::default(),
                shutdown_completions,
            }),
        }
    }

    pub(crate) async fn wait_for_changes(&self) {
        self.dispatcher_state.notify.notified().await;
    }

    pub(crate) fn start_dispatching(&self) {
        if let Err(actual) =
            self.dispatcher_state.compare_exchange(ShutdownState::Idle, ShutdownState::Running)
        {
            panic!(
                "Dispatching is already running: expected `{:?}` state, found `{:?}`",
                ShutdownState::Idle,
                actual
            );
        }
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        matches!(self.dispatcher_state.load(), ShutdownState::ShuttingDown)
    }

    pub(crate) fn done(&self) {
        let was_shutting_down = self.is_shutting_down();

        // Mark the dispatcher idle before signalling completion, so that a
        // shutdown call racing with `done` either joins this cycle's waiters
        // (it observed `ShuttingDown`) or is rejected as idle — it can never
        // wait for a completion that has already been counted.
        self.dispatcher_state.store(ShutdownState::Idle);

        if was_shutting_down {
            // Notify `shutdown`s that we finished. The completion counter (in
            // contrast to a broadcast on a `Notify`) is observed by waiters
            // that register after this point as well.
            self.dispatcher_state.shutdown_completions.send_modify(|generation| {
                *generation += 1;
            });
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
    inner: AtomicU8,
    notify: Notify,
    /// The number of dispatch cycles that have completed a requested shutdown.
    /// Shared through `ShutdownToken` clones as a `watch` receiver, so every
    /// waiter — concurrent or late — can observe completions.
    shutdown_completions: watch::Sender<u64>,
}

impl DispatcherState {
    // Ordering::Relaxed: only one atomic variable, nothing to synchronize.
    fn load(&self) -> ShutdownState {
        ShutdownState::from_u8(self.inner.load(Ordering::Relaxed))
    }

    fn store(&self, new: ShutdownState) {
        self.inner.store(new as _, Ordering::Relaxed);
        self.notify.notify_waiters();
    }

    fn compare_exchange(
        &self,
        current: ShutdownState,
        new: ShutdownState,
    ) -> Result<ShutdownState, ShutdownState> {
        self.inner
            .compare_exchange(current as _, new as _, Ordering::Relaxed, Ordering::Relaxed)
            .map(ShutdownState::from_u8)
            .map_err(ShutdownState::from_u8)
            // FIXME: `Result::inspect` when :(
            .inspect(|_| self.notify.notify_waiters())
    }
}

#[repr(u8)]
#[derive(Debug)]
enum ShutdownState {
    Running,
    ShuttingDown,
    Idle,
}

impl ShutdownState {
    fn from_u8(n: u8) -> Self {
        const RUNNING: u8 = ShutdownState::Running as u8;
        const SHUTTING_DOWN: u8 = ShutdownState::ShuttingDown as u8;
        const IDLE: u8 = ShutdownState::Idle as u8;

        match n {
            RUNNING => ShutdownState::Running,
            SHUTTING_DOWN => ShutdownState::ShuttingDown,
            IDLE => ShutdownState::Idle,
            _ => unreachable!(),
        }
    }
}

struct AlreadyShuttingDown;

fn shutdown_inner(
    state: &DispatcherState,
) -> Result<(), Result<AlreadyShuttingDown, IdleShutdownError>> {
    use ShutdownState::*;

    let res = state.compare_exchange(Running, ShuttingDown);

    match res {
        Ok(_) => Ok(()),
        Err(ShuttingDown) => Err(Ok(AlreadyShuttingDown)),
        Err(Idle) => Err(Err(IdleShutdownError)),
        Err(Running) => unreachable!(),
    }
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
        // Sanity: the counter has been incremented.
        assert_eq!(*token.dispatcher_state.shutdown_completions.borrow(), 1);

        future.await;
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
        assert_eq!(*token.dispatcher_state.shutdown_completions.borrow(), 1);

        // Cycle 2: a new shutdown must wait for a *new* completion.
        token.start_dispatching();
        let second = token.shutdown().expect("the dispatcher is running");
        tokio::pin!(second);

        // The waiter is not satisfied by the previous cycle's completion.
        assert!(matches!(futures::poll!(second.as_mut()), Poll::Pending));
        assert!(matches!(futures::poll!(second.as_mut()), Poll::Pending));

        token.done();
        assert!(matches!(futures::poll!(second.as_mut()), Poll::Ready(())));
        assert_eq!(*token.dispatcher_state.shutdown_completions.borrow(), 2);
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
        assert_eq!(*token.dispatcher_state.shutdown_completions.borrow(), 0);
        assert!(token.shutdown().is_err(), "an idle dispatcher cannot be shut down");
    }
}
