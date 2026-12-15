//! GOAL #375 — bounded, independent oracle over the *observable* Drafter
//! contract. This file is test-only and lives outside the production
//! crate on purpose: it drives the public `teloxide::drafter` API with a
//! scripted journal backend and asserts producer-level invariants on the
//! journal + observer events. It does not copy the production state
//! machine; the checker below encodes the documented contract
//! independently.
//!
//! Explored bounds (pilot): source mode {snapshots, accumulating} x
//! pushes {0,1,2} x preview outcome {ok, transient-once} x terminal
//! {commit+finish, abort} x capability profile {native draft_id,
//! edit-in-place preview_message_id} = 48 traces, plus dedicated
//! traces: stop-during-gated-commit (snapshot source, both capability
//! profiles), sequential pushes with flushes between (multi-event
//! preview revisions), one segment rotation (commit, push, preview,
//! finish), ambiguous finish, and defective-backend controls. At
//! pushes=0 only terminal-shape invariants are exercised.
//! Reductions: consecutive pushes before a flush collapse to the latest
//! revision (latest-wins is the documented snapshot semantics); time is
//! collapsed to "advance past coalesce + retry delays". Completeness
//! is claimed only inside these bounds.
//!
//! Explicitly excluded (unspecified here, not defects): dropping the
//! drafter mid-flight, backend panics, blocking observers, exact
//! interleavings of the spawned worker vs producer (assertions are
//! causal, not total-order), preview/final timeouts, RetryAfter
//! preview scripting, terminal retry/cancellation, and
//! commit-segment failure outcomes — none are enumerated in this pilot.
//!
//! Assumption: `classify_error` is backend-supplied; the oracle scripts
//! it and asserts the *machine's* reaction to each disposition, not the
//! classification itself.

#![cfg(feature = "drafter")]

use std::{
    fmt,
    sync::{Arc, Mutex},
    time::Duration,
};

use teloxide::drafter::{
    CleanupFailure, DeliveryCertainty, DraftAccumulator, DraftConfig, DraftId, DraftPushError,
    DraftRevision, Drafter, DrafterAcquireError, DrafterBackend, DrafterCapabilities,
    DrafterErrorClass, DrafterErrorDisposition, DrafterEvent, DrafterEventKind, DrafterMode,
    DrafterObserver, DrafterOperation, DrafterPermit, DrafterPriority, DrafterRateLimitKey,
    DrafterRateLimitScope, DrafterRateLimiter, DrafterRequestClass, PreviewAck,
};
use teloxide_core::types::MessageId;
use tokio::sync::Notify;

// ---------- scripted error + classification (backend-supplied) ----------

#[derive(Clone, Copy, Debug)]
enum TestError {
    Transient,
    Ambiguous,
}

impl fmt::Display for TestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for TestError {}

// ---------- journal backend ----------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum JournalEntry {
    PreviewOk,
    PreviewTransientFail,
    Commit,
    Finish,
    FinishAmbiguousFail,
    Abort,
    Cleanup,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Caps {
    Native,
    EditInPlace,
}

struct JournalBackend {
    journal: Arc<Mutex<Vec<JournalEntry>>>,
    previews: Arc<Mutex<Vec<String>>>,
    preview_failures_left: usize,
    caps: Caps,
    gated_commit: Option<(Arc<Notify>, Arc<Notify>)>,
    ambiguous_finish: bool,
    cleanup_possible: bool,
    // Defective-fake switches, used only by the non-vacuity test.
    stale_preview: bool,
    duplicate_finish: bool,
}

impl JournalBackend {
    fn new(journal: Arc<Mutex<Vec<JournalEntry>>>, previews: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            journal,
            previews,
            preview_failures_left: 0,
            caps: Caps::EditInPlace,
            gated_commit: None,
            ambiguous_finish: false,
            cleanup_possible: false,
            stale_preview: false,
            duplicate_finish: false,
        }
    }

    fn record(&self, entry: JournalEntry) {
        self.journal.lock().unwrap().push(entry);
    }
}

impl DrafterBackend for JournalBackend {
    type Preview = String;
    type Final = String;
    type SegmentOutput = String;
    type Output = String;
    type Error = TestError;

    fn capabilities(&self) -> DrafterCapabilities {
        match self.caps {
            Caps::Native => DrafterCapabilities {
                mode: DrafterMode::NativeDraft,
                expires_without_refresh: true,
                supports_draft_thinking: false,
                supports_rich_preview: false,
            },
            Caps::EditInPlace => DrafterCapabilities {
                mode: DrafterMode::EditInPlace,
                expires_without_refresh: false,
                supports_draft_thinking: false,
                supports_rich_preview: false,
            },
        }
    }

    fn draft_id(&self) -> Option<DraftId> {
        match self.caps {
            Caps::Native => DraftId::new(7),
            Caps::EditInPlace => None,
        }
    }

    fn preview_message_id(&self) -> Option<MessageId> {
        match self.caps {
            Caps::Native => None,
            Caps::EditInPlace => Some(MessageId(1)),
        }
    }

    async fn update(&mut self, preview: String) -> Result<PreviewAck, Self::Error> {
        if self.preview_failures_left > 0 {
            self.preview_failures_left -= 1;
            self.record(JournalEntry::PreviewTransientFail);
            return Err(TestError::Transient);
        }
        self.record(JournalEntry::PreviewOk);
        if self.stale_preview {
            // Defect injection: replay the first pushed payload instead
            // of the current preview (stale overwrite).
            self.previews.lock().unwrap().push("p0".to_owned());
        } else {
            self.previews.lock().unwrap().push(preview);
        }
        Ok(PreviewAck)
    }

    async fn commit_segment(&mut self, final_payload: &String) -> Result<String, Self::Error> {
        self.record(JournalEntry::Commit);
        if let Some((entered, release)) = &self.gated_commit {
            entered.notify_one();
            release.notified().await;
        }
        Ok(final_payload.clone())
    }

    async fn finish(&mut self, final_payload: &String) -> Result<String, Self::Error> {
        if self.ambiguous_finish {
            self.record(JournalEntry::FinishAmbiguousFail);
            return Err(TestError::Ambiguous);
        }
        self.record(JournalEntry::Finish);
        if self.duplicate_finish {
            // Defect injection: report a second successful finish.
            self.record(JournalEntry::Finish);
        }
        Ok(final_payload.clone())
    }

    async fn abort(&mut self) -> Result<(), Self::Error> {
        self.record(JournalEntry::Abort);
        Ok(())
    }

    fn cleanup_after_delivery_possible(&self) -> bool {
        self.cleanup_possible
    }

    fn prepare_cleanup_after_delivery(&mut self) -> bool {
        // Consume the one-shot cleanup budget so commit+finish cannot
        // each trigger a cleanup (the contract allows at most one).
        let available = self.cleanup_possible;
        self.cleanup_possible = false;
        available
    }

    async fn cleanup_after_delivery(&mut self) -> Result<(), Self::Error> {
        self.record(JournalEntry::Cleanup);
        Ok(())
    }

    fn classify_error(
        &self,
        _operation: DrafterOperation,
        error: &Self::Error,
    ) -> DrafterErrorDisposition {
        let (class, delivery) = match error {
            TestError::Transient => {
                (DrafterErrorClass::Transient { retry_safe: true }, DeliveryCertainty::Unknown)
            }
            TestError::Ambiguous => (DrafterErrorClass::Ambiguous, DeliveryCertainty::Unknown),
        };
        DrafterErrorDisposition { class, delivery }
    }

    fn take_cleanup_failure(&mut self) -> Option<CleanupFailure<Self::Error>> {
        None
    }
}

// ---------- limiter + observer (test-owned) ----------

#[derive(Clone, Default)]
struct NoopLimiter;

impl DrafterRateLimiter for NoopLimiter {
    async fn acquire(
        &self,
        _key: DrafterRateLimitKey,
        _priority: DrafterPriority,
        _request_class: DrafterRequestClass,
    ) -> Result<DrafterPermit, DrafterAcquireError> {
        Ok(DrafterPermit::new())
    }

    fn penalize(&self, _scope: DrafterRateLimitScope, _retry_after: Duration) {}
}

#[derive(Clone, Default)]
struct RecordingObserver {
    events: Arc<Mutex<Vec<DrafterEvent>>>,
}

impl DrafterObserver for RecordingObserver {
    fn record(&self, event: DrafterEvent) {
        self.events.lock().unwrap().push(event);
    }
}

// ---------- accumulator source for the accumulating mode ----------

#[derive(Default)]
struct ConcatAccumulator {
    current: String,
}

impl DraftAccumulator for ConcatAccumulator {
    type Update = String;
    type Preview = String;

    fn apply(&mut self, update: String) {
        self.current.push_str(&update);
    }

    fn snapshot(&self) -> Option<String> {
        if self.current.is_empty() {
            None
        } else {
            Some(self.current.clone())
        }
    }

    fn reset_segment(&mut self) {
        self.current.clear();
    }
}

// ---------- independent checker over observable traces ----------

struct Trace {
    journal: Vec<JournalEntry>,
    previews: Vec<String>,
    events: Vec<DrafterEvent>,
    pushes: usize,
    max_revision_pushed: u64,
    terminal: Terminal,
    /// Snapshot mode only: the last preview must be the latest push.
    latest_expected: Option<String>,
    /// Cleanup was offered (possible) and a delivery succeeded:
    /// exactly one cleanup entry is required.
    cleanup_expected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Terminal {
    CommitFinish,
    Abort,
    Stopped,
}

/// Encodes the documented contract. Returns the first violated invariant.
fn check(trace: &Trace) -> Result<(), String> {
    let journal = &trace.journal;
    let count = |e: JournalEntry| journal.iter().filter(|j| **j == e).count();

    // I1: successful preview deliveries carry strictly increasing
    // revisions, bounded by what was pushed. Every PreviewSuccess must
    // carry a revision — silently skipping `None` would make this
    // invariant vacuous if event reporting regressed.
    let mut last: Option<u64> = None;
    let mut preview_successes = 0_usize;
    for event in &trace.events {
        if event.kind == DrafterEventKind::PreviewSuccess {
            preview_successes += 1;
            let Some(revision) =
                event.to_revision.or(event.revision).map(|r: DraftRevision| r.get())
            else {
                return Err("PreviewSuccess without revision".to_owned());
            };
            if revision > trace.max_revision_pushed {
                return Err(format!("preview revision {revision} beyond pushed"));
            }
            if let Some(prev) = last {
                if revision <= prev {
                    return Err(format!("preview revisions not increasing: {prev} -> {revision}"));
                }
            }
            last = Some(revision);
        }
    }
    if trace.pushes > 0 && preview_successes == 0 {
        return Err("pushes happened but no PreviewSuccess was reported".to_owned());
    }

    // I1b: latest-wins payload freshness (snapshot traces): the last
    // delivered preview must be the latest pushed payload, never a
    // stale replay. This is what makes the stale-backend control trip
    // the checker instead of a bespoke payload assertion.
    if let Some(expected) = &trace.latest_expected {
        match trace.previews.last() {
            Some(last_preview) if last_preview == expected => {}
            other => {
                return Err(format!(
                    "stale preview: last delivered {other:?}, expected latest push {expected:?}; \
                     previews={:?}",
                    trace.previews
                ));
            }
        }
    }

    // I2: at most one successful commit and one successful finish.
    if count(JournalEntry::Commit) > 1 {
        return Err("duplicate successful commit".to_owned());
    }
    if count(JournalEntry::Finish) > 1 {
        return Err("duplicate successful finish".to_owned());
    }

    // I3: nothing is previewed after abort (journal causal order).
    if let Some(abort_pos) = journal.iter().position(|e| *e == JournalEntry::Abort) {
        if journal[abort_pos..]
            .iter()
            .any(|e| matches!(e, JournalEntry::PreviewOk | JournalEntry::PreviewTransientFail))
        {
            return Err("preview attempted after abort".to_owned());
        }
        if count(JournalEntry::Abort) > 1 {
            return Err("duplicate abort".to_owned());
        }
    }

    // I4: cleanup at most once, and only after a successful
    // finish/commit. When cleanup was offered and delivery succeeded,
    // exactly one cleanup is required (missing cleanup is a defect:
    // leaked preview resources).
    if count(JournalEntry::Cleanup) > 1 {
        return Err("duplicate cleanup".to_owned());
    }
    if trace.cleanup_expected && count(JournalEntry::Cleanup) != 1 {
        return Err(format!("cleanup expected exactly once after delivery, journal={journal:?}"));
    }
    if count(JournalEntry::Cleanup) == 1 {
        let cleanup_pos = journal.iter().position(|e| *e == JournalEntry::Cleanup).unwrap();
        let delivered_before = journal[..cleanup_pos]
            .iter()
            .any(|e| matches!(e, JournalEntry::Finish | JournalEntry::Commit));
        if !delivered_before {
            return Err("cleanup before any confirmed delivery".to_owned());
        }
    }

    // I5: terminal-shape expectations.
    match trace.terminal {
        Terminal::CommitFinish => {
            if count(JournalEntry::Commit) != 1 || count(JournalEntry::Finish) != 1 {
                return Err(format!(
                    "commit+finish trace must commit and finish exactly once: {journal:?}"
                ));
            }
        }
        Terminal::Abort => {
            if count(JournalEntry::Abort) != 1
                || count(JournalEntry::Commit) != 0
                || count(JournalEntry::Finish) != 0
            {
                return Err(format!("abort trace shape violated: {journal:?}"));
            }
        }
        Terminal::Stopped => {
            if count(JournalEntry::Commit) != 1 || count(JournalEntry::Abort) != 1 {
                return Err(format!("stopped trace shape violated: {journal:?}"));
            }
        }
    }
    let _ = trace.previews;
    let _ = trace.pushes;
    Ok(())
}

fn config() -> DraftConfig {
    DraftConfig {
        coalesce_window: Duration::from_millis(10),
        min_update_interval: Duration::from_millis(1),
        ..DraftConfig::default()
    }
}

async fn wait_for_preview(journal: &Arc<Mutex<Vec<JournalEntry>>>) {
    for _ in 0..200 {
        tokio::task::yield_now().await;
        if journal.lock().unwrap().contains(&JournalEntry::PreviewOk) {
            return;
        }
        tokio::time::advance(Duration::from_millis(25)).await;
    }
    panic!("preview never delivered; journal: {:?}", journal.lock().unwrap());
}

fn journal_of(backend_journal: &Arc<Mutex<Vec<JournalEntry>>>) -> Vec<JournalEntry> {
    backend_journal.lock().unwrap().clone()
}

fn clone_previews(previews: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    previews.lock().unwrap().clone()
}

fn clone_events(observer: &RecordingObserver) -> Vec<DrafterEvent> {
    observer.events.lock().unwrap().clone()
}

// ---------- trace runners ----------

#[allow(clippy::too_many_arguments)]
async fn run_snapshot_trace(
    pushes: usize,
    preview_fails_once: bool,
    caps: Caps,
    terminal: Terminal,
    cleanup: bool,
) -> Trace {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver::default();
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.caps = caps;
    backend.preview_failures_left = usize::from(preview_fails_once);
    backend.cleanup_possible = cleanup;
    let gated = if terminal == Terminal::Stopped {
        Some((Arc::new(Notify::new()), Arc::new(Notify::new())))
    } else {
        None
    };
    if let Some((entered, release)) = &gated {
        backend.gated_commit = Some((Arc::clone(entered), Arc::clone(release)));
    }
    let (mut drafter, sink) = Drafter::snapshots_with_observer(
        backend,
        NoopLimiter,
        config(),
        Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
    )
    .unwrap();

    let mut max_revision = 0_u64;
    for i in 0..pushes {
        let revision = sink.update(format!("p{i}")).unwrap();
        max_revision = revision.get();
    }
    if pushes > 0 {
        tokio::time::advance(Duration::from_millis(25)).await;
        wait_for_preview(&journal).await;
        drafter.flush().await.unwrap();
    }

    match terminal {
        Terminal::CommitFinish => {
            drafter.commit_segment("final".to_owned()).await.unwrap();
            drafter.finish("final".to_owned()).await.unwrap();
        }
        Terminal::Abort => {
            drafter.abort().await.unwrap();
        }
        Terminal::Stopped => {
            let (entered, release) = gated.unwrap();
            let handle = drafter.handle();
            let commit =
                tokio::spawn(async move { drafter.commit_segment("final".to_owned()).await });
            entered.notified().await;
            let mut stop = std::pin::pin!(handle.stop());
            assert!(futures::poll!(&mut stop).is_pending());
            assert!(matches!(sink.update("during-stop".to_owned()), Err(DraftPushError::Closed)));
            release.notify_one();
            assert_eq!(commit.await.unwrap().unwrap(), "final");
            stop.await.unwrap();
            assert!(matches!(
                handle.stop().await,
                Err(teloxide::drafter::DraftAbortError::WorkerStopped)
            ));
            assert!(matches!(sink.update("late".to_owned()), Err(DraftPushError::Closed)));
        }
    }

    Trace {
        journal: journal_of(&journal),
        previews: clone_previews(&previews),
        events: clone_events(&observer),
        pushes,
        max_revision_pushed: max_revision,
        terminal,
        latest_expected: (pushes > 0).then(|| format!("p{}", pushes - 1)),
        cleanup_expected: cleanup && terminal == Terminal::CommitFinish,
    }
}

async fn run_accumulator_trace(
    pushes: usize,
    preview_fails_once: bool,
    caps: Caps,
    terminal: Terminal,
    cleanup: bool,
) -> Trace {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver::default();
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.caps = caps;
    backend.preview_failures_left = usize::from(preview_fails_once);
    backend.cleanup_possible = cleanup;
    let (mut drafter, sink) = Drafter::accumulating_with_observer(
        ConcatAccumulator::default(),
        backend,
        NoopLimiter,
        config(),
        Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
    )
    .unwrap();

    let mut max_revision = 0_u64;
    for i in 0..pushes {
        let revision = sink.push(format!("p{i};")).unwrap();
        max_revision = revision.get();
    }
    if pushes > 0 {
        tokio::time::advance(Duration::from_millis(25)).await;
        wait_for_preview(&journal).await;
        drafter.flush().await.unwrap();
    }
    match terminal {
        Terminal::CommitFinish => {
            drafter.commit_segment("final".to_owned()).await.unwrap();
            drafter.finish("final".to_owned()).await.unwrap();
        }
        Terminal::Abort => drafter.abort().await.unwrap(),
        Terminal::Stopped => {
            // Gated stop is exercised in snapshot mode; accumulator
            // traces use abort as their third terminal shape.
            drafter.abort().await.unwrap();
        }
    }
    Trace {
        journal: journal_of(&journal),
        previews: clone_previews(&previews),
        events: clone_events(&observer),
        pushes,
        max_revision_pushed: max_revision,
        terminal,
        latest_expected: None,
        cleanup_expected: cleanup && terminal == Terminal::CommitFinish,
    }
}

// ---------- enumerated traces ----------

#[tokio::test(start_paused = true)]
async fn oracle_snapshot_traces_satisfy_contract_invariants() {
    for pushes in [0_usize, 1, 2] {
        for fails in [false, true] {
            for caps in [Caps::Native, Caps::EditInPlace] {
                for terminal in [Terminal::CommitFinish, Terminal::Abort] {
                    let trace = run_snapshot_trace(
                        pushes,
                        fails,
                        caps,
                        terminal,
                        terminal == Terminal::CommitFinish,
                    )
                    .await;
                    check(&trace).unwrap_or_else(|e| {
                        panic!(
                            "invariant violated (pushes={pushes} fails={fails} caps={caps:?} \
                             terminal={terminal:?}): {e}\njournal={:?}\npreviews={:?}",
                            trace.journal, trace.previews
                        )
                    });
                    // Latest-wins: with no failures the last delivered
                    // preview is the last pushed payload.
                    if pushes > 0 && !fails {
                        assert_eq!(
                            trace.previews.last().map(String::as_str),
                            Some(format!("p{}", pushes - 1).as_str()),
                            "journal={:?}",
                            trace.journal
                        );
                    }
                }
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn oracle_accumulator_traces_satisfy_contract_invariants() {
    for pushes in [0_usize, 1, 2] {
        for fails in [false, true] {
            for caps in [Caps::Native, Caps::EditInPlace] {
                for terminal in [Terminal::CommitFinish, Terminal::Abort] {
                    let trace = run_accumulator_trace(
                        pushes,
                        fails,
                        caps,
                        terminal,
                        terminal == Terminal::CommitFinish,
                    )
                    .await;
                    check(&trace).unwrap_or_else(|e| {
                        panic!(
                            "invariant violated (pushes={pushes} fails={fails} caps={caps:?} \
                             terminal={terminal:?}): {e}\njournal={:?}\npreviews={:?}",
                            trace.journal, trace.previews
                        )
                    });
                    if pushes > 0 && !fails {
                        let expected: String = (0..pushes).map(|i| format!("p{i};")).collect();
                        assert_eq!(
                            trace.previews.last(),
                            Some(&expected),
                            "journal={:?}",
                            trace.journal
                        );
                    }
                }
            }
        }
    }
}

/// Multi-event monotonicity: flushes between pushes produce multiple
/// PreviewSuccess events whose revisions must strictly increase. This
/// exercises the branch of I1 that single-flush traces cannot reach.
#[tokio::test(start_paused = true)]
async fn oracle_sequential_pushes_deliver_increasing_revisions() {
    for caps in [Caps::Native, Caps::EditInPlace] {
        let journal = Arc::new(Mutex::new(Vec::new()));
        let previews = Arc::new(Mutex::new(Vec::new()));
        let observer = RecordingObserver::default();
        let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
        backend.caps = caps;
        let (mut drafter, sink) = Drafter::snapshots_with_observer(
            backend,
            NoopLimiter,
            config(),
            Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
        )
        .unwrap();
        sink.update("p0".to_owned()).unwrap();
        tokio::time::advance(Duration::from_millis(25)).await;
        wait_for_preview(&journal).await;
        drafter.flush().await.unwrap();
        sink.update("p1".to_owned()).unwrap();
        tokio::time::advance(Duration::from_millis(25)).await;
        for _ in 0..200 {
            tokio::task::yield_now().await;
            if previews.lock().unwrap().len() >= 2 {
                break;
            }
            tokio::time::advance(Duration::from_millis(25)).await;
        }
        drafter.flush().await.unwrap();
        drafter.commit_segment("seg".to_owned()).await.unwrap();
        drafter.finish("final".to_owned()).await.unwrap();

        let trace = Trace {
            journal: journal_of(&journal),
            previews: clone_previews(&previews),
            events: clone_events(&observer),
            pushes: 2,
            max_revision_pushed: 2,
            terminal: Terminal::CommitFinish,
            latest_expected: Some("p1".to_owned()),
            cleanup_expected: false,
        };
        check(&trace).unwrap();
        let revisions: Vec<u64> = trace
            .events
            .iter()
            .filter(|e| e.kind == DrafterEventKind::PreviewSuccess)
            .map(|e| e.revision.expect("revision").get())
            .collect();
        assert_eq!(revisions, vec![1, 2], "events={:?}", trace.events);
        assert_eq!(trace.previews, vec!["p0".to_owned(), "p1".to_owned()]);
    }
}

/// One segment rotation: commit reopens the producer for a new
/// segment; previews continue in the new segment.
#[tokio::test(start_paused = true)]
async fn oracle_segment_rotation_reopens_and_previews_again() {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    let (mut drafter, sink) = Drafter::snapshots(backend, NoopLimiter, config()).unwrap();
    sink.update("p0".to_owned()).unwrap();
    tokio::time::advance(Duration::from_millis(25)).await;
    wait_for_preview(&journal).await;
    drafter.flush().await.unwrap();

    assert_eq!(drafter.commit_segment("seg1".to_owned()).await.unwrap(), "seg1");
    sink.update("next".to_owned()).unwrap();
    tokio::time::advance(Duration::from_millis(25)).await;
    for _ in 0..200 {
        tokio::task::yield_now().await;
        if previews.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::time::advance(Duration::from_millis(25)).await;
    }
    drafter.flush().await.unwrap();
    drafter.finish("final".to_owned()).await.unwrap();

    assert_eq!(clone_previews(&previews), vec!["p0".to_owned(), "next".to_owned()]);
    let journal = journal_of(&journal);
    assert_eq!(journal.iter().filter(|e| **e == JournalEntry::Commit).count(), 1);
    assert_eq!(journal.iter().filter(|e| **e == JournalEntry::Finish).count(), 1);
}

#[tokio::test(start_paused = true)]
async fn oracle_stop_during_gated_commit_never_resurrects_source() {
    for caps in [Caps::Native, Caps::EditInPlace] {
        let trace = run_snapshot_trace(1, false, caps, Terminal::Stopped, false).await;
        check(&trace).unwrap();
        let journal = &trace.journal;
        assert_eq!(
            journal.iter().filter(|e| **e == JournalEntry::Commit).count(),
            1,
            "{journal:?}"
        );
        assert_eq!(journal.iter().filter(|e| **e == JournalEntry::Abort).count(), 1, "{journal:?}");
        assert_eq!(trace.previews, vec!["p0".to_owned()], "{journal:?}");
        // Observer-level: commit reported once, abort reported once,
        // and no preview lifecycle after the abort event.
        let kinds: Vec<DrafterEventKind> = trace.events.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds.iter().filter(|k| **k == DrafterEventKind::SegmentCommit).count(),
            1,
            "{kinds:?}"
        );
        assert_eq!(kinds.iter().filter(|k| **k == DrafterEventKind::Abort).count(), 1, "{kinds:?}");
        let abort_pos = kinds.iter().position(|k| *k == DrafterEventKind::Abort).unwrap();
        assert!(
            kinds[abort_pos..]
                .iter()
                .all(|k| *k != DrafterEventKind::PreviewStart
                    && *k != DrafterEventKind::PreviewSuccess),
            "preview after abort: {kinds:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn oracle_ambiguous_finish_is_terminal_unknown_not_retried() {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.ambiguous_finish = true;
    let (drafter, sink) = Drafter::snapshots(backend, NoopLimiter, config()).unwrap();
    sink.update("p0".to_owned()).unwrap();
    tokio::time::advance(Duration::from_millis(25)).await;
    wait_for_preview(&journal).await;
    let result = drafter.finish("final".to_owned()).await;
    match result {
        Err(teloxide::drafter::DraftFinishError::Backend { delivery, class, .. }) => {
            assert_eq!(delivery, DeliveryCertainty::Unknown);
            assert_eq!(class, DrafterErrorClass::Ambiguous);
        }
        other => panic!("expected Backend{{Unknown}}, got {other:?}"),
    }
    let attempts =
        journal.lock().unwrap().iter().filter(|e| **e == JournalEntry::FinishAmbiguousFail).count();
    assert_eq!(attempts, 1, "ambiguous finish must not be retried as a plain failure");
    assert_eq!(
        journal.lock().unwrap().iter().filter(|e| **e == JournalEntry::Abort).count(),
        0,
        "ambiguous finish must not fall through to abort cleanup"
    );
}

/// Non-vacuity: the same checker must reject traces from deliberately
/// defective backends. If a future change weakens the checker, this
/// test fails loudly instead of letting the oracle pass vacuously.
#[tokio::test(start_paused = true)]
async fn oracle_checker_rejects_defective_backends() {
    // Duplicate successful finish.
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.duplicate_finish = true;
    let observer = RecordingObserver::default();
    let (drafter, sink) = Drafter::snapshots_with_observer(
        backend,
        NoopLimiter,
        config(),
        Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
    )
    .unwrap();
    sink.update("p0".to_owned()).unwrap();
    tokio::time::advance(Duration::from_millis(25)).await;
    wait_for_preview(&journal).await;
    drafter.finish("final".to_owned()).await.unwrap();
    let trace = Trace {
        journal: journal_of(&journal),
        previews: clone_previews(&previews),
        events: clone_events(&observer),
        pushes: 1,
        max_revision_pushed: 1,
        terminal: Terminal::CommitFinish,
        latest_expected: Some("p0".to_owned()),
        cleanup_expected: false,
    };
    assert!(
        check(&trace).is_err(),
        "duplicate finish must trip the checker: {trace:?}",
        trace = trace.journal
    );

    // Stale preview replay: second delivered preview repeats the first
    // pushed payload after a newer push (snapshot mode, latest-wins).
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.stale_preview = true;
    let observer = RecordingObserver::default();
    let (drafter, sink) = Drafter::snapshots_with_observer(
        backend,
        NoopLimiter,
        config(),
        Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
    )
    .unwrap();
    sink.update("p0".to_owned()).unwrap();
    sink.update("p1".to_owned()).unwrap();
    tokio::time::advance(Duration::from_millis(25)).await;
    wait_for_preview(&journal).await;
    drafter.flush().await.unwrap();
    drafter.finish("final".to_owned()).await.unwrap();
    let delivered = clone_previews(&previews);
    assert_eq!(
        delivered.last().map(String::as_str),
        Some("p0"),
        "defective backend must exhibit the stale replay for this control to mean anything"
    );
    // And the checker itself must reject this trace for staleness —
    // the payload assertion above alone would be a bespoke check
    // outside the oracle.
    let trace = Trace {
        journal: journal_of(&journal),
        previews: delivered,
        events: clone_events(&observer),
        pushes: 2,
        max_revision_pushed: 2,
        terminal: Terminal::CommitFinish,
        latest_expected: Some("p1".to_owned()),
        cleanup_expected: false,
    };
    let err = check(&trace).expect_err("stale preview must trip the checker");
    assert!(err.contains("stale preview"), "expected staleness failure, got: {err}");
}
