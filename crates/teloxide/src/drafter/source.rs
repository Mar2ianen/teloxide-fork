use std::sync::Mutex;

use tokio::time::Instant;

use super::{DraftPushError, DraftRevision};

/// A state machine that turns producer updates into a fresh preview.
pub trait DraftAccumulator: Send + 'static {
    type Update: Send + 'static;
    type Preview: Send + 'static;

    fn apply(&mut self, update: Self::Update);
    fn snapshot(&self) -> Option<Self::Preview>;
    fn reset_segment(&mut self);
}

/// An owned snapshot produced by a source after a permit was acquired.
#[derive(Debug)]
pub struct PreviewSnapshot<P> {
    pub revision: DraftRevision,
    pub preview: P,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SourceGate {
    Running,
    Transition,
    Closed,
}

/// Internal source contract shared by snapshot and accumulator modes.
pub trait PreviewSource: Send + Sync + 'static {
    type Update: Send + 'static;
    type Preview: Send + 'static;

    fn apply(&self, update: Self::Update) -> Result<DraftRevision, DraftPushError>;
    /// Builds a preview while the source mutex is held.
    ///
    /// Accumulators must keep this operation bounded and non-blocking. Heavy
    /// rendering here stalls every producer calling `push`, so expensive
    /// rendering belongs after `snapshot` has returned, outside the source
    /// lock.
    fn snapshot(&self) -> Option<PreviewSnapshot<Self::Preview>>;
    fn current_revision(&self) -> DraftRevision;
    fn dirty_since(&self) -> Option<Instant>;
    fn mark_delivered(&self, revision: DraftRevision);
    fn begin_transition(&self);
    /// Rotates into a fresh segment after a successful commit.
    ///
    /// Precedence (#352): `close` is terminal and wins over reopen — if
    /// a stop/finish closed the source while a transition was in flight,
    /// reopening must not resurrect it to `Running` (producers would
    /// accept updates that no worker will ever deliver). Reopen from
    /// `Transition` (or `Running`) resets the segment; from `Closed` it
    /// is a no-op.
    fn reopen_segment(&self);
    /// Closes the source permanently; producers are rejected from now on.
    fn close(&self);
    fn is_running(&self) -> bool;
}

struct SnapshotState<P> {
    gate: SourceGate,
    revision: DraftRevision,
    preview: Option<P>,
    dirty_since: Option<Instant>,
}

/// Replace-the-latest source used by
/// [`DraftSink::update`](super::DraftSink::update).
pub struct ReplacePreview<P> {
    state: Mutex<SnapshotState<P>>,
}

impl<P> ReplacePreview<P> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(SnapshotState {
                gate: SourceGate::Running,
                revision: DraftRevision::default(),
                preview: None,
                dirty_since: None,
            }),
        }
    }
}

impl<P> Default for ReplacePreview<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Clone + Send + 'static> PreviewSource for ReplacePreview<P> {
    type Update = P;
    type Preview = P;

    fn apply(&self, update: Self::Update) -> Result<DraftRevision, DraftPushError> {
        let mut state = self.state.lock().expect("drafter source mutex poisoned");
        match state.gate {
            SourceGate::Running => {}
            SourceGate::Transition => return Err(DraftPushError::ClosedForTransition),
            SourceGate::Closed => return Err(DraftPushError::Closed),
        }
        state.revision.0 = state.revision.0.saturating_add(1);
        if state.dirty_since.is_none() {
            state.dirty_since = Some(Instant::now());
        }
        state.preview = Some(update);
        Ok(state.revision)
    }

    fn snapshot(&self) -> Option<PreviewSnapshot<Self::Preview>> {
        let state = self.state.lock().expect("drafter source mutex poisoned");
        Some(PreviewSnapshot { revision: state.revision, preview: state.preview.clone()? })
    }

    fn current_revision(&self) -> DraftRevision {
        self.state.lock().expect("drafter source mutex poisoned").revision
    }

    fn dirty_since(&self) -> Option<Instant> {
        self.state.lock().expect("drafter source mutex poisoned").dirty_since
    }

    fn mark_delivered(&self, revision: DraftRevision) {
        let mut state = self.state.lock().expect("drafter source mutex poisoned");
        if state.revision <= revision {
            state.dirty_since = None;
        }
    }

    fn begin_transition(&self) {
        let mut state = self.state.lock().expect("drafter source mutex poisoned");
        if state.gate == SourceGate::Running {
            state.gate = SourceGate::Transition;
        }
    }

    fn reopen_segment(&self) {
        let replaced = {
            let mut state = self.state.lock().expect("drafter source mutex poisoned");
            if state.gate == SourceGate::Closed {
                return; // close wins over reopen (#352)
            }
            state.gate = SourceGate::Running;
            state.revision = DraftRevision::default();
            let replaced = state.preview.take();
            state.dirty_since = None;
            replaced
        };
        drop(replaced);
    }

    fn close(&self) {
        self.state.lock().expect("drafter source mutex poisoned").gate = SourceGate::Closed;
    }

    fn is_running(&self) -> bool {
        self.state.lock().expect("drafter source mutex poisoned").gate == SourceGate::Running
    }
}

struct AccumulatorState<A> {
    gate: SourceGate,
    revision: DraftRevision,
    accumulator: A,
    dirty_since: Option<Instant>,
}

/// Source backed by a user-owned semantic accumulator.
pub struct AccumulatorSource<A: DraftAccumulator> {
    state: Mutex<AccumulatorState<A>>,
}

impl<A: DraftAccumulator> AccumulatorSource<A> {
    #[must_use]
    pub fn new(accumulator: A) -> Self {
        Self {
            state: Mutex::new(AccumulatorState {
                gate: SourceGate::Running,
                revision: DraftRevision::default(),
                accumulator,
                dirty_since: None,
            }),
        }
    }
}

impl<A: DraftAccumulator> PreviewSource for AccumulatorSource<A> {
    type Update = A::Update;
    type Preview = A::Preview;

    fn apply(&self, update: Self::Update) -> Result<DraftRevision, DraftPushError> {
        let mut state = self.state.lock().expect("drafter accumulator mutex poisoned");
        match state.gate {
            SourceGate::Running => {}
            SourceGate::Transition => return Err(DraftPushError::ClosedForTransition),
            SourceGate::Closed => return Err(DraftPushError::Closed),
        }
        state.accumulator.apply(update);
        state.revision.0 = state.revision.0.saturating_add(1);
        if state.dirty_since.is_none() {
            state.dirty_since = Some(Instant::now());
        }
        Ok(state.revision)
    }

    fn snapshot(&self) -> Option<PreviewSnapshot<Self::Preview>> {
        let state = self.state.lock().expect("drafter accumulator mutex poisoned");
        Some(PreviewSnapshot { revision: state.revision, preview: state.accumulator.snapshot()? })
    }

    fn current_revision(&self) -> DraftRevision {
        self.state.lock().expect("drafter accumulator mutex poisoned").revision
    }

    fn dirty_since(&self) -> Option<Instant> {
        self.state.lock().expect("drafter accumulator mutex poisoned").dirty_since
    }

    fn mark_delivered(&self, revision: DraftRevision) {
        let mut state = self.state.lock().expect("drafter accumulator mutex poisoned");
        if state.revision <= revision {
            state.dirty_since = None;
        }
    }

    fn begin_transition(&self) {
        let mut state = self.state.lock().expect("drafter accumulator mutex poisoned");
        if state.gate == SourceGate::Running {
            state.gate = SourceGate::Transition;
        }
    }

    fn reopen_segment(&self) {
        let mut state = self.state.lock().expect("drafter accumulator mutex poisoned");
        if state.gate == SourceGate::Closed {
            return; // close wins over reopen (#352)
        }
        state.accumulator.reset_segment();
        state.gate = SourceGate::Running;
        state.revision = DraftRevision::default();
        state.dirty_since = None;
    }

    fn close(&self) {
        self.state.lock().expect("drafter accumulator mutex poisoned").gate = SourceGate::Closed;
    }

    fn is_running(&self) -> bool {
        self.state.lock().expect("drafter accumulator mutex poisoned").gate == SourceGate::Running
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    use super::*;

    struct CountingAccumulator {
        current: Option<String>,
        resets: Arc<AtomicUsize>,
    }

    impl DraftAccumulator for CountingAccumulator {
        type Update = String;
        type Preview = String;

        fn apply(&mut self, update: String) {
            self.current = Some(update);
        }

        fn snapshot(&self) -> Option<String> {
            self.current.clone()
        }

        fn reset_segment(&mut self) {
            self.resets.fetch_add(1, Ordering::SeqCst);
            self.current = None;
        }
    }

    #[test]
    fn replace_source_reopen_after_close_stays_closed() {
        let source: ReplacePreview<String> = ReplacePreview::new();
        assert_eq!(source.apply("one".to_owned()).unwrap(), DraftRevision(1));
        source.begin_transition();
        assert_eq!(source.apply("two".to_owned()), Err(DraftPushError::ClosedForTransition));
        // A stop lands while the transition is in flight: close wins,
        // and the rotation that follows must not resurrect the source.
        source.close();
        source.reopen_segment();
        assert!(!source.is_running());
        assert_eq!(source.apply("three".to_owned()), Err(DraftPushError::Closed));
        // Closed reopen is a no-op: segment state is not reset.
        assert_eq!(source.current_revision(), DraftRevision(1));
        assert_eq!(source.snapshot().unwrap().preview, "one");
    }

    #[test]
    fn replace_source_reopen_rotates_after_normal_transition() {
        let source: ReplacePreview<String> = ReplacePreview::new();
        assert_eq!(source.apply("one".to_owned()).unwrap(), DraftRevision(1));
        source.begin_transition();
        source.reopen_segment();
        assert!(source.is_running());
        assert_eq!(source.current_revision(), DraftRevision::default());
        assert!(source.snapshot().is_none());
        assert_eq!(source.apply("two".to_owned()).unwrap(), DraftRevision(1));
    }

    #[test]
    fn accumulator_source_reopen_after_close_stays_closed_without_reset() {
        let resets = Arc::new(AtomicUsize::new(0));
        let source = AccumulatorSource::new(CountingAccumulator {
            current: None,
            resets: Arc::clone(&resets),
        });
        assert_eq!(source.apply("one".to_owned()).unwrap(), DraftRevision(1));
        source.begin_transition();
        source.close();
        source.reopen_segment();
        assert!(!source.is_running());
        assert_eq!(source.apply("two".to_owned()), Err(DraftPushError::Closed));
        assert_eq!(resets.load(Ordering::SeqCst), 0, "closed reopen must not run user reset");
        assert_eq!(source.current_revision(), DraftRevision(1));
    }

    #[test]
    fn accumulator_source_reopen_rotates_after_normal_transition() {
        let resets = Arc::new(AtomicUsize::new(0));
        let source = AccumulatorSource::new(CountingAccumulator {
            current: None,
            resets: Arc::clone(&resets),
        });
        assert_eq!(source.apply("one".to_owned()).unwrap(), DraftRevision(1));
        source.begin_transition();
        source.reopen_segment();
        assert!(source.is_running());
        assert_eq!(resets.load(Ordering::SeqCst), 1);
        assert!(source.snapshot().is_none());
        assert_eq!(source.apply("two".to_owned()).unwrap(), DraftRevision(1));
    }
}
