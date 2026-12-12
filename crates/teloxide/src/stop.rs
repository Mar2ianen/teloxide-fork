//! Stopping asynchronous tasks, e.g., [listeners].
//!
//! [listeners]: crate::update_listeners

use std::{
    future::Future,
    sync::{Arc, Mutex, MutexGuard},
    task::{self, Waker},
};

struct StopState {
    stopped: bool,
    wakers: Vec<Waker>,
}

struct StopShared {
    state: Mutex<StopState>,
}

impl StopShared {
    fn lock(&self) -> MutexGuard<'_, StopState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn stop(&self) {
        let wakers = {
            let mut state = self.lock();
            if state.stopped {
                return;
            }
            state.stopped = true;
            std::mem::take(&mut state.wakers)
        };
        for waker in wakers {
            waker.wake();
        }
    }

    fn is_stopped(&self) -> bool {
        self.lock().stopped
    }

    fn register(&self, waker: &Waker) -> bool {
        let mut state = self.lock();
        if state.stopped {
            return true;
        }
        state.wakers.retain(|registered| !registered.will_wake(waker));
        state.wakers.push(waker.clone());
        false
    }
}

/// Create a new token/flag pair.
#[must_use]
pub fn mk_stop_token() -> (StopToken, StopFlag) {
    let shared = Arc::new(StopShared {
        state: Mutex::new(StopState { stopped: false, wakers: Vec::new() }),
    });
    (StopToken(Arc::clone(&shared)), StopFlag(shared))
}

/// A stop token which corresponds to a [`StopFlag`].
#[derive(Clone)]
pub struct StopToken(Arc<StopShared>);

/// A flag which corresponds to [`StopToken`].
///
/// Every clone registers its own waker independently, so all pending clones
/// are woken when the token fires.
///
/// To know if the stop token was used you can either repeatedly call
/// [`is_stopped`] or use this type as a `Future`.
///
/// [`is_stopped`]: StopFlag::is_stopped
#[derive(Clone)]
pub struct StopFlag(Arc<StopShared>);

impl StopToken {
    /// "Stops" the flag associated with this token.
    ///
    /// Note that calling this function multiple times does nothing, only the
    /// first call changes the state.
    pub fn stop(&self) {
        self.0.stop();
    }
}

impl StopFlag {
    /// Returns true if the stop token linked to `self` was used.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.0.is_stopped()
    }
}

/// This future resolves when a stop token was used.
impl Future for StopFlag {
    type Output = ();

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut task::Context<'_>,
    ) -> task::Poll<Self::Output> {
        if self.0.register(cx.waker()) {
            task::Poll::Ready(())
        } else {
            task::Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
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

    fn poll_flag(flag: &mut StopFlag, waker: &Waker) -> task::Poll<()> {
        let mut cx = task::Context::from_waker(waker);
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
    fn repolling_with_same_waker_registers_once() {
        let (token, mut flag) = mk_stop_token();
        let (wakes, waker) = counting_waker();

        assert!(poll_flag(&mut flag, &waker).is_pending());
        assert!(poll_flag(&mut flag, &waker).is_pending());

        token.stop();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll};

    fn poll_flag(flag: &mut StopFlag) -> Poll<()> {
        let waker = task::Waker::noop();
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
