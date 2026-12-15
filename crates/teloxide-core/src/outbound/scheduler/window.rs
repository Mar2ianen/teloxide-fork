//! Rolling-window accounting primitives for the deterministic scheduler.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::{JobId, OutboundClassWindowLimit, WindowChatKind, WindowLimit};

pub(super) type WindowEvent = (Instant, u32, Option<JobId>);

/// Canonical chat-window applicability (#353): a chat window applies
/// to a chat when it is kind-agnostic or targets the chat's kind.
/// Used by window-set construction and by weight-fit validation so
/// the runtime debit selection and the preflight policy cannot drift.
pub(super) fn chat_window_applies(limit_kind: WindowChatKind, chat_kind: WindowChatKind) -> bool {
    limit_kind == WindowChatKind::Any || limit_kind == chat_kind
}

/// Sliding window with weighted entries. The budget is debited at grant time
/// and refunded only for an explicitly confirmed local no-op.
struct RollingWindow {
    capacity: u32,
    window: Duration,
    history: VecDeque<WindowEvent>,
    used: u64,
}

impl RollingWindow {
    fn new(limit: WindowLimit) -> Self {
        Self { capacity: limit.capacity, window: limit.window, history: VecDeque::new(), used: 0 }
    }

    fn prune(&mut self, now: Instant) {
        let Some(cutoff) = now.checked_sub(self.window) else { return };
        while let Some(&(at, weight, _job)) = self.history.front() {
            if at <= cutoff {
                self.used -= u64::from(weight);
                self.history.pop_front();
            } else {
                break;
            }
        }
    }

    fn is_idle(&mut self, now: Instant) -> bool {
        self.prune(now);
        super::policy::retire_window(self.history.len())
    }

    fn can_consume(&mut self, now: Instant, weight: u32) -> bool {
        self.prune(now);
        self.used + u64::from(weight) <= u64::from(self.capacity)
    }

    fn consume(&mut self, now: Instant, weight: u32, job: JobId) {
        debug_assert!(
            self.can_consume(now, weight),
            "window budget must be admitted before consumption"
        );
        self.history.push_back((now, weight, Some(job)));
        self.used += u64::from(weight);
    }

    fn refund(&mut self, now: Instant, job: JobId, weight: u32) -> bool {
        self.prune(now);
        let Some(index) = self
            .history
            .iter()
            .position(|&(_, debited, owner)| owner == Some(job) && debited == weight)
        else {
            // The event may already have expired or been removed while limits
            // were rebuilt; in either case there is nothing left to refund.
            return false;
        };
        let (_, debited, _) = self.history.remove(index).expect("history index exists");
        self.used -= u64::from(debited);
        true
    }

    /// Inserts a debited event without an admission check. Used when the
    /// windows are rebuilt with new limits: the carried history may
    /// legitimately exceed the new capacity (a grant is never refunded).
    fn insert(&mut self, at: Instant, weight: u32, job: Option<JobId>) {
        self.history.push_back((at, weight, job));
        self.used += u64::from(weight);
    }

    /// The earliest moment at which `weight` would fit again.
    ///
    /// The history is not pruned here: an already expired entry yields an
    /// instant in the past, which the caller caps with `now`.
    fn earliest_for(&self, now: Instant, weight: u32) -> Option<Instant> {
        if self.used + u64::from(weight) <= u64::from(self.capacity) {
            return Some(now);
        }
        let mut remaining = self.used;
        for &(at, w, _job) in &self.history {
            remaining -= u64::from(w);
            if remaining + u64::from(weight) <= u64::from(self.capacity) {
                return at.checked_add(self.window);
            }
        }
        None
    }
}

/// A set of windows a request must pass all at once.
pub(super) struct WindowSet {
    windows: Vec<RollingWindow>,
}

impl WindowSet {
    pub(super) fn new(limits: &[WindowLimit], kind: WindowChatKind) -> Self {
        Self {
            windows: limits
                .iter()
                .filter(|limit| chat_window_applies(limit.kind, kind))
                .copied()
                .map(RollingWindow::new)
                .collect(),
        }
    }

    pub(super) fn new_class(
        limits: &[OutboundClassWindowLimit],
        class: super::OutboundClass,
    ) -> Self {
        Self {
            windows: limits
                .iter()
                .filter(|limit| limit.class == class)
                .map(|limit| WindowLimit::new(limit.capacity, limit.window))
                .map(RollingWindow::new)
                .collect(),
        }
    }

    pub(super) fn can_consume(&mut self, now: Instant, weight: u32) -> bool {
        self.windows.iter_mut().all(|window| window.can_consume(now, weight))
    }

    pub(super) fn consume(&mut self, now: Instant, weight: u32, job: JobId) {
        for window in &mut self.windows {
            window.consume(now, weight, job);
        }
    }

    pub(super) fn refund(&mut self, now: Instant, job: JobId, weight: u32) -> bool {
        let mut refunded = false;
        for window in &mut self.windows {
            refunded |= window.refund(now, job, weight);
        }
        refunded
    }

    pub(super) fn is_idle(&mut self, now: Instant) -> bool {
        self.windows.iter_mut().all(|window| window.is_idle(now))
    }

    pub(super) fn has_events(&self) -> bool {
        self.windows.iter().any(|window| !window.history.is_empty())
    }

    fn longest_window(&self) -> Option<&RollingWindow> {
        self.windows.iter().max_by_key(|window| window.window)
    }

    /// Returns the longest-window ledger after pruning the old windows.
    pub(super) fn collect_events(&mut self, now: Instant) -> Vec<WindowEvent> {
        for window in &mut self.windows {
            window.prune(now);
        }
        self.longest_window()
            .map(|window| window.history.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Reads the per-chat ledger without pruning the other old windows, which
    /// will be discarded. The policy is prospective: events that already
    /// expired under the old longest window cannot constrain future grants,
    /// even if the new limits include a longer window.
    pub(super) fn read_current_events(&self, now: Instant) -> Vec<WindowEvent> {
        self.longest_window()
            .map(|window| {
                let cutoff = now.checked_sub(window.window);
                window
                    .history
                    .iter()
                    .copied()
                    .filter(|(at, _, _)| cutoff.is_none_or(|cutoff| *at > cutoff))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Carries a debited event over to every window of the set that still
    /// covers it.
    pub(super) fn insert_at(&mut self, now: Instant, at: Instant, weight: u32, job: Option<JobId>) {
        for window in &mut self.windows {
            match now.checked_sub(window.window) {
                Some(cutoff) if at <= cutoff => continue, // already expired
                _ => window.insert(at, weight, job),
            }
        }
    }

    /// The earliest moment the whole set admits `weight`: every window must
    /// allow it, so the set is ready when the last blocking window is.
    pub(super) fn earliest_for(&self, now: Instant, weight: u32) -> Option<Instant> {
        self.windows
            .iter()
            .map(|window| window.earliest_for(now, weight))
            .try_fold(now, |acc, t| Some(acc.max(t?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earliest_for_overflow_is_none_never_not_a_panic_or_reset() {
        // Normal path: budget frees exactly one window after the grant.
        let mut window = RollingWindow::new(WindowLimit::new(1, Duration::from_secs(60)));
        let t0 = Instant::now();
        window.consume(t0, 1, JobId(0));
        assert_eq!(window.earliest_for(t0, 1), Some(t0 + Duration::from_secs(60)));

        // Overflow path: `at + window` is unrepresentable — previously
        // `at + window` panicked. It now reports "never" (callers map
        // to BlockedForever) instead of resetting the budget. (The
        // scheduler's config validation rejects such windows up front;
        // this pins the runtime path regardless.)
        let mut window = RollingWindow::new(WindowLimit::new(1, Duration::MAX));
        window.consume(t0, 1, JobId(1));
        assert_eq!(window.earliest_for(t0, 1), None);
    }
}
