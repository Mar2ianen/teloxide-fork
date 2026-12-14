//! Stopping asynchronous tasks, e.g., [listeners].
//!
//! [listeners]: crate::update_listeners

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard, Weak,
    },
    task::{Context, Poll},
};

use futures::task::AtomicWaker;

#[derive(Default)]
struct StopState {
    stopped: AtomicBool,
    waiters: Mutex<HashMap<usize, Weak<AtomicWaker>>>,
}

impl StopState {
    fn waiters(&self) -> MutexGuard<'_, HashMap<usize, Weak<AtomicWaker>>> {
        self.waiters.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

/// Create a new token/flag pair.
#[must_use]
pub fn mk_stop_token() -> (StopToken, StopFlag) {
    let state = Arc::new(StopState::default());
    (StopToken(Arc::clone(&state)), StopFlag::new(state))
}

/// A stop token which corresponds to a [`StopFlag`].
#[derive(Clone)]
pub struct StopToken(Arc<StopState>);

/// A flag which corresponds to [`StopToken`].
///
/// To know if the stop token was used you can either repeatedly call
/// [`is_stopped`] or use this type as a `Future`. Each clone can wait
/// independently.
///
/// [`is_stopped`]: StopFlag::is_stopped
pub struct StopFlag {
    state: Arc<StopState>,
    waiter: Arc<AtomicWaker>,
}

impl StopToken {
    /// "Stops" the flags associated with this token.
    ///
    /// Note that calling this function multiple times does nothing, only the
    /// first call changes the state.
    pub fn stop(&self) {
        if self.0.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        let waiters = std::mem::take(&mut *self.0.waiters());
        // A custom waker may run arbitrary code, including calling back here.
        for waiter in waiters.into_values().filter_map(|waiter| waiter.upgrade()) {
            waiter.wake();
        }
    }
}

impl StopFlag {
    fn new(state: Arc<StopState>) -> Self {
        let flag = Self { state, waiter: Arc::new(AtomicWaker::new()) };
        {
            let mut waiters = flag.state.waiters();
            // Pair the state check with the same lock used to take the registry.
            if !flag.is_stopped() {
                waiters.insert(flag.waiter_key(), Arc::downgrade(&flag.waiter));
            }
        }
        flag
    }

    fn waiter_key(&self) -> usize {
        // The Arc allocation has a stable, unique address while this flag lives.
        Arc::as_ptr(&self.waiter).addr()
    }

    /// Returns true if the stop token linked to `self` was used.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.state.is_stopped()
    }
}

impl Clone for StopFlag {
    fn clone(&self) -> Self {
        Self::new(Arc::clone(&self.state))
    }
}

impl Drop for StopFlag {
    fn drop(&mut self) {
        self.state.waiters().remove(&self.waiter_key());
    }
}

/// This future resolves when a stop token was used.
impl Future for StopFlag {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.is_stopped() {
            return Poll::Ready(());
        }
        self.waiter.register(cx.waker());
        // Stop may run between the first load and registration.
        if self.is_stopped() {
            // A stop that finished before registration may have had nothing to wake.
            drop(self.waiter.take());
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll};

    fn poll_flag(flag: &mut StopFlag) -> Poll<()> {
        let waker = std::task::Waker::noop();
        let mut cx = Context::from_waker(waker);
        Pin::new(flag).poll(&mut cx)
    }

    #[test]
    fn not_stopped_until_token_stops() {
        let (token, mut flag) = mk_stop_token();
        assert!(!flag.is_stopped());
        assert_eq!(poll_flag(&mut flag), Poll::Pending);

        token.stop();
        assert!(flag.is_stopped());
        assert_eq!(poll_flag(&mut flag), Poll::Ready(()));
    }

    #[test]
    fn stop_is_idempotent_and_visible_to_clones() {
        let (token, mut flag) = mk_stop_token();
        let clone = flag.clone();

        token.stop();
        token.stop();

        assert!(flag.is_stopped());
        assert!(clone.is_stopped());
        assert_eq!(poll_flag(&mut flag), Poll::Ready(()));
    }
}

#[cfg(test)]
mod cloned_waiter_regression {
    use super::*;
    use std::{
        pin::Pin,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        },
        task::{Wake, Waker},
    };

    struct CountingWaker(AtomicUsize);

    impl Wake for CountingWaker {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn counting_waker() -> (Arc<CountingWaker>, Waker) {
        let counter = Arc::new(CountingWaker(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&counter));
        (counter, waker)
    }

    fn poll_flag(flag: &mut StopFlag, waker: &Waker) -> std::task::Poll<()> {
        let mut cx = std::task::Context::from_waker(waker);
        Pin::new(flag).poll(&mut cx)
    }

    #[test]
    fn cloned_flags_with_distinct_wakers_all_wake_on_stop() {
        let (token, mut first) = mk_stop_token();
        let mut second = first.clone();

        let (wakes1, waker1) = counting_waker();
        let (wakes2, waker2) = counting_waker();

        assert!(poll_flag(&mut first, &waker1).is_pending());
        assert!(poll_flag(&mut second, &waker2).is_pending());

        token.stop();

        assert_eq!(wakes1.0.load(Ordering::SeqCst), 1, "first clone was not woken");
        assert_eq!(wakes2.0.load(Ordering::SeqCst), 1, "second clone was not woken");
        assert!(poll_flag(&mut first, &waker1).is_ready());
        assert!(poll_flag(&mut second, &waker2).is_ready());
    }

    #[test]
    fn already_stopped_clone_resolves_on_first_poll() {
        let (token, mut flag) = mk_stop_token();
        token.stop();
        token.stop();

        let (_wakes, waker) = counting_waker();
        assert!(poll_flag(&mut flag, &waker).is_ready());
        assert!(flag.is_stopped());
    }

    #[test]
    fn polling_on_new_task_replaces_the_waiter() {
        let (token, mut flag) = mk_stop_token();
        let (old, old_waker) = counting_waker();
        let (new, new_waker) = counting_waker();
        assert!(poll_flag(&mut flag, &old_waker).is_pending());
        assert!(poll_flag(&mut flag, &new_waker).is_pending());
        token.stop();
        assert_eq!(old.0.load(Ordering::SeqCst), 0);
        assert_eq!(new.0.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn cancelled_waiter_unregisters_and_is_not_woken() {
        let (token, mut flag) = mk_stop_token();
        let _still_live = flag.clone();
        let (wakes, waker) = counting_waker();
        assert!(poll_flag(&mut flag, &waker).is_pending());
        assert_eq!(token.0.waiters().len(), 2);
        drop(flag);
        assert_eq!(token.0.waiters().len(), 1);
        token.stop();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn wake_can_reenter_flag_registration() {
        struct Reenter(StopFlag, std::sync::mpsc::Sender<()>);
        impl Wake for Reenter {
            fn wake(self: Arc<Self>) {
                assert!(self.0.clone().is_stopped());
                self.1.send(()).unwrap();
            }
        }
        let (token, mut flag) = mk_stop_token();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Waker::from(Arc::new(Reenter(flag.clone(), tx)));
        assert!(poll_flag(&mut flag, &waker).is_pending());
        let runner = std::thread::spawn(move || token.stop());
        rx.recv_timeout(std::time::Duration::from_secs(2)).expect("waker reentered");
        runner.join().unwrap();
    }

    #[test]
    fn repolling_with_same_waker_registers_once() {
        let (token, mut flag) = mk_stop_token();
        let (wakes, waker) = counting_waker();

        assert!(poll_flag(&mut flag, &waker).is_pending());
        assert!(poll_flag(&mut flag, &waker).is_pending());

        token.stop();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 1);
    }
}
