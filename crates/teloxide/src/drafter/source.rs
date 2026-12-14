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
        // Take the replaced preview out under the lock, but drop it after
        // releasing the lock: user-defined `Drop` for a generic preview
        // is not part of the revision/dirty-state transition (#351).
        let (revision, replaced) = {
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
            let replaced = state.preview.replace(update);
            (state.revision, replaced)
        };
        drop(replaced);
        Ok(revision)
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
        // As in `apply`, the cleared preview drops after the lock is
        // released; all segment fields are already reset by then.
        let replaced = {
            let mut state = self.state.lock().expect("drafter source mutex poisoned");
            if state.gate == SourceGate::Closed {
                return; // close wins over reopen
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
    use std::{
        sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc, Arc, Mutex,
        },
        time::Duration,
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

    /// Preview whose `Drop` counts invocations (benign probe).
    #[derive(Debug)]
    struct CountDrop {
        id: u8,
        drops: Arc<AtomicUsize>,
    }

    impl Clone for CountDrop {
        fn clone(&self) -> Self {
            Self { id: self.id, drops: Arc::clone(&self.drops) }
        }
    }

    impl Drop for CountDrop {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn count_probe(id: u8) -> (CountDrop, Arc<AtomicUsize>) {
        let drops = Arc::new(AtomicUsize::new(0));
        (CountDrop { id, drops: Arc::clone(&drops) }, drops)
    }

    /// Preview whose first `Drop` signals entry and then blocks until
    /// released, so tests can observe whether the source lock is held
    /// while user destruction runs.
    type DropGate = Arc<(Mutex<Option<mpsc::Receiver<()>>>, mpsc::Sender<()>)>;

    #[derive(Debug)]
    struct BlockingDrop {
        id: u8,
        gate: DropGate,
    }

    impl Clone for BlockingDrop {
        fn clone(&self) -> Self {
            Self { id: self.id, gate: Arc::clone(&self.gate) }
        }
    }

    impl Drop for BlockingDrop {
        fn drop(&mut self) {
            if let Some(rx) = self.gate.0.lock().unwrap().take() {
                let _ = self.gate.1.send(());
                let _ = rx.recv_timeout(Duration::from_secs(10));
            }
        }
    }

    fn blocking_probe(id: u8) -> (BlockingDrop, mpsc::Sender<()>, mpsc::Receiver<()>) {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let probe = BlockingDrop { id, gate: Arc::new((Mutex::new(Some(release_rx)), entered_tx)) };
        (probe, release_tx, entered_rx)
    }

    fn inert_probe(id: u8) -> BlockingDrop {
        let (entered_tx, _entered_rx) = mpsc::channel();
        BlockingDrop { id, gate: Arc::new((Mutex::new(None), entered_tx)) }
    }

    #[test]
    fn replace_preview_revision_and_dirty_lifecycle() {
        let source: ReplacePreview<CountDrop> = ReplacePreview::new();
        assert_eq!(source.current_revision(), DraftRevision::default());
        assert!(source.dirty_since().is_none());
        assert!(source.snapshot().is_none());
        assert!(source.is_running());

        let (first, first_drops) = count_probe(1);
        assert_eq!(source.apply(first).unwrap(), DraftRevision(1));
        assert!(source.dirty_since().is_some());
        let snapshot = source.snapshot().unwrap();
        assert_eq!(snapshot.revision, DraftRevision(1));
        assert_eq!(snapshot.preview.id, 1);
        // Cloning via snapshot does not drop the stored preview.
        assert_eq!(first_drops.load(Ordering::SeqCst), 0);
        drop(snapshot);

        let (second, second_drops) = count_probe(2);
        assert_eq!(source.apply(second).unwrap(), DraftRevision(2));
        // Two drops share the counter: the snapshot clone above and the
        // replaced stored preview.
        assert_eq!(first_drops.load(Ordering::SeqCst), 2, "replaced preview dropped once");
        assert_eq!(second_drops.load(Ordering::SeqCst), 0);
        assert_eq!(source.snapshot().unwrap().preview.id, 2);

        // Rejected updates leave revision/dirty/preview untouched and
        // drop the candidate exactly once.
        source.begin_transition();
        let (rejected, rejected_drops) = count_probe(3);
        assert_eq!(source.apply(rejected), Err(DraftPushError::ClosedForTransition));
        assert_eq!(rejected_drops.load(Ordering::SeqCst), 1);
        assert_eq!(source.current_revision(), DraftRevision(2));
        assert_eq!(source.snapshot().unwrap().preview.id, 2);

        source.reopen_segment();
        // Two snapshot clones + stored preview dropped by the reset.
        assert_eq!(second_drops.load(Ordering::SeqCst), 3, "segment reset dropped preview");
        assert_eq!(source.current_revision(), DraftRevision::default());
        assert!(source.dirty_since().is_none());
        assert!(source.snapshot().is_none());
        assert!(source.is_running());

        assert_eq!(source.apply(inert_count(4)).unwrap(), DraftRevision(1));
        source.close();
        assert!(!source.is_running());
        let (rejected, rejected_drops) = count_probe(5);
        assert_eq!(source.apply(rejected), Err(DraftPushError::Closed));
        assert_eq!(rejected_drops.load(Ordering::SeqCst), 1);
        assert_eq!(source.current_revision(), DraftRevision(1));
    }

    fn inert_count(id: u8) -> CountDrop {
        count_probe(id).0
    }

    #[test]
    fn replaced_preview_drops_outside_source_lock() {
        let source = Arc::new(ReplacePreview::<BlockingDrop>::new());
        let (first, release_tx, entered_rx) = blocking_probe(1);
        source.apply(first).unwrap();

        let replacer = {
            let source = Arc::clone(&source);
            std::thread::spawn(move || source.apply(inert_probe(2)).expect("replacement applies"))
        };
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("replaced preview drop entered");

        // The old preview is blocked mid-Drop; the source lock must
        // already be free and the new state fully visible.
        let (done_tx, done_rx) = mpsc::channel();
        {
            let source = Arc::clone(&source);
            std::thread::spawn(move || {
                let revision = source.current_revision();
                let dirty = source.dirty_since();
                let _ = done_tx.send((revision, dirty.is_some()));
            });
        }
        let (revision, dirty) = done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("source lock was held during replaced preview Drop");
        assert_eq!(revision, DraftRevision(2));
        assert!(dirty);

        release_tx.send(()).unwrap();
        assert_eq!(replacer.join().unwrap(), DraftRevision(2));
        assert_eq!(source.snapshot().unwrap().preview.id, 2);
    }

    #[test]
    fn reopen_drops_preview_outside_source_lock() {
        let source = Arc::new(ReplacePreview::<BlockingDrop>::new());
        let (first, release_tx, entered_rx) = blocking_probe(1);
        source.apply(first).unwrap();
        source.begin_transition();

        let reopener = {
            let source = Arc::clone(&source);
            std::thread::spawn(move || source.reopen_segment())
        };
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("cleared preview drop entered");

        let (done_tx, done_rx) = mpsc::channel();
        {
            let source = Arc::clone(&source);
            std::thread::spawn(move || {
                let revision = source.current_revision();
                let dirty = source.dirty_since();
                let running = source.is_running();
                let _ = done_tx.send((revision, dirty.is_none(), running));
            });
        }
        let (revision, not_dirty, running) = done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("source lock was held during cleared preview Drop");
        assert_eq!(revision, DraftRevision::default());
        assert!(not_dirty && running);

        release_tx.send(()).unwrap();
        reopener.join().unwrap();
        assert!(source.snapshot().is_none());
    }

    struct DropCountingAccumulator {
        stored: Option<CountDrop>,
        resets: Arc<AtomicUsize>,
    }

    impl DraftAccumulator for DropCountingAccumulator {
        type Update = CountDrop;
        type Preview = u8;

        fn apply(&mut self, update: CountDrop) {
            self.stored = Some(update);
        }

        fn snapshot(&self) -> Option<u8> {
            self.stored.as_ref().map(|probe| probe.id)
        }

        fn reset_segment(&mut self) {
            self.resets.fetch_add(1, Ordering::SeqCst);
            self.stored = None;
        }
    }

    #[test]
    fn accumulator_reopen_resets_segment_state() {
        let resets = Arc::new(AtomicUsize::new(0));
        let source = AccumulatorSource::new(DropCountingAccumulator {
            stored: None,
            resets: Arc::clone(&resets),
        });
        let (first, first_drops) = count_probe(7);
        assert_eq!(source.apply(first).unwrap(), DraftRevision(1));
        assert_eq!(source.snapshot().unwrap().preview, 7);

        source.reopen_segment();
        assert_eq!(resets.load(Ordering::SeqCst), 1);
        // The accumulator's own reset dropped the stored value inside
        // its `reset_segment` contract (unavoidable: it needs `&mut`
        // access to the accumulator behind the mutex).
        assert_eq!(first_drops.load(Ordering::SeqCst), 1);
        assert_eq!(source.current_revision(), DraftRevision::default());
        assert!(source.dirty_since().is_none());
        assert!(source.snapshot().is_none());
        assert!(source.is_running());
    }
}
