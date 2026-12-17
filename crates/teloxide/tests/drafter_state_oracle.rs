//! GOAL #375 — bounded, independent oracle over the *observable* Drafter
//! contract. This file is test-only and lives outside the production
//! crate on purpose: it drives the public `telorite::drafter` API with a
//! scripted journal backend and asserts producer-level invariants on the
//! journal + observer events. It does not copy the production state
//! machine; the checker below encodes the documented contract
//! independently.
//!
//! Explored bounds: enumerated traces are source mode {snapshots,
//! accumulating} x pushes {0,1,2} x preview outcome {ok,
//! transient-once} x terminal {commit+finish, abort} x capability
//! profile {native draft_id, edit-in-place preview_message_id}
//! = 3*2*2*2*2 = 48 traces. Dedicated traces (14): sequential pushes
//! with flushes between x 2 capability profiles (2), one segment
//! rotation (1), stop-during-gated-commit x 2 capability profiles (2),
//! ambiguous finish (1), defective-backend controls — duplicate
//! finish, stale preview replay, missing cleanup (3), preview timeout
//! (hang once) x 2 capability profiles (2), preview RetryAfter delay
//! (1), cancellation (dropped flush + stop during gated preview) (1),
//! and transient-Unknown delivery certainty (1). Total explored
//! traces: 48 + 14 = 62. At pushes=0 only terminal-shape invariants
//! are exercised. Hand-built synthetic checker probes (feeding
//! mutated traces straight to `check()`) are not counted as explored
//! traces.
//! Reductions: consecutive pushes before a flush collapse to the latest
//! revision (latest-wins is the documented snapshot semantics); time is
//! collapsed to "advance past coalesce + retry delays". Completeness
//! is claimed only inside these bounds.
//!
//! Explicitly excluded (unspecified here, not defects): dropping the
//! drafter mid-flight, backend panics, blocking observers, exact
//! interleavings of the spawned worker vs producer (assertions are
//! causal, not total-order), terminal (commit/final) request timeouts
//! and terminal RetryAfter scripting, and commit-segment failure
//! outcomes other than the ambiguous-finish control.
//!
//! Assumption: `classify_error` is backend-supplied; the oracle scripts
//! it and asserts the *machine's* reaction to each disposition, not the
//! classification itself.
//!
//! Cleanup contract (probed against production behaviour, justified by
//! `backend.rs`): `cleanup_after_delivery` "runs best-effort cleanup
//! after a segment or final delivery has already succeeded", gated by
//! `cleanup_after_delivery_possible` / `prepare_cleanup_after_delivery`
//! (default: capability-only). The machine calls its success-cleanup
//! step after *each* successful commit and after *each* successful
//! finish. This oracle's backend therefore always reports cleanup
//! possible and does not consume the offer, so the encoded contract
//! is: every Cleanup journal entry immediately follows the Commit or
//! Finish entry it cleans up after, cleanups-after-Commit == Commit
//! count and cleanups-after-Finish == Finish count — 2 for
//! commit+finish, 1 for a lone finish or a commit followed by stop,
//! 0 when no delivery succeeded. This
//! assumes a backend that reports cleanup possible after each delivery
//! has a cleanup target per delivery; a backend that wants at most
//! one cleanup overall must report possible only once (the previous
//! one-shot fake masked exactly this distinction).

#![cfg(feature = "drafter")]

use std::{
    fmt,
    sync::{Arc, Mutex},
    time::Duration,
};

use telorite::drafter::{
    CleanupFailure, DeliveryCertainty, DraftAccumulator, DraftConfig, DraftId, DraftPushError,
    DraftRevision, Drafter, DrafterAcquireError, DrafterBackend, DrafterCapabilities,
    DrafterErrorClass, DrafterErrorDisposition, DrafterErrorEvent, DrafterEvent, DrafterEventKind,
    DrafterMode, DrafterObserver, DrafterOperation, DrafterPermit, DrafterPriority,
    DrafterRateLimitKey, DrafterRateLimitScope, DrafterRateLimiter, DrafterRequestClass,
    PreviewAck,
};
use teloxide_core::types::{ChatId, MessageId};
use tokio::sync::Notify;

// ---------- scripted error + classification (backend-supplied) ----------

#[derive(Clone, Copy, Debug)]
enum TestError {
    Transient,
    Ambiguous,
    RetryAfter { delay: Duration },
}

impl fmt::Display for TestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for TestError {}

// ---------- journal backend ----------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum JournalKind {
    PreviewOk,
    PreviewTransientFail,
    PreviewRetryAfterFail,
    /// A preview attempt entered a hang/gate and has not completed.
    PreviewHang,
    Commit,
    Finish,
    FinishAmbiguousFail,
    Abort,
    Cleanup,
}

/// One journaled backend call. `payload` is the preview/final payload the
/// machine handed to the backend (segment identity is carried by the
/// surrounding call order plus the observer's per-event segment);
/// `elapsed_ms` is the paused-clock time since backend creation at the
/// moment the call was journaled.
#[derive(Clone, Debug, PartialEq)]
struct JournalEntry {
    kind: JournalKind,
    payload: Option<String>,
    elapsed_ms: u128,
}

impl JournalEntry {
    fn kinds(entries: &[JournalEntry]) -> Vec<JournalKind> {
        entries.iter().map(|e| e.kind).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Caps {
    Native,
    EditInPlace,
}

struct JournalBackend {
    journal: Arc<Mutex<Vec<JournalEntry>>>,
    previews: Arc<Mutex<Vec<String>>>,
    origin: tokio::time::Instant,
    preview_failures_left: usize,
    retry_after_preview: Option<Duration>,
    hang_preview_once: bool,
    caps: Caps,
    gated_commit: Option<(Arc<Notify>, Arc<Notify>)>,
    gated_preview: Option<(Arc<Notify>, Arc<Notify>)>,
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
            origin: tokio::time::Instant::now(),
            preview_failures_left: 0,
            retry_after_preview: None,
            hang_preview_once: false,
            caps: Caps::EditInPlace,
            gated_commit: None,
            gated_preview: None,
            ambiguous_finish: false,
            // Always offer cleanup (no consuming override): the checker
            // encodes cleanup-per-successful-delivery (see header).
            cleanup_possible: true,
            stale_preview: false,
            duplicate_finish: false,
        }
    }

    fn record(&self, kind: JournalKind, payload: Option<String>) {
        let elapsed_ms = self.origin.elapsed().as_millis();
        self.journal.lock().unwrap().push(JournalEntry { kind, payload, elapsed_ms });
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
        if self.hang_preview_once {
            self.hang_preview_once = false;
            self.record(JournalKind::PreviewHang, Some(preview));
            std::future::pending::<()>().await;
            unreachable!("hanging preview was released without cancellation");
        }
        if let Some((entered, release)) = &self.gated_preview {
            self.record(JournalKind::PreviewHang, Some(preview.clone()));
            entered.notify_one();
            release.notified().await;
        }
        if let Some(delay) = self.retry_after_preview.take() {
            self.record(JournalKind::PreviewRetryAfterFail, Some(preview));
            return Err(TestError::RetryAfter { delay });
        }
        if self.preview_failures_left > 0 {
            self.preview_failures_left -= 1;
            self.record(JournalKind::PreviewTransientFail, Some(preview));
            return Err(TestError::Transient);
        }
        self.record(JournalKind::PreviewOk, Some(preview.clone()));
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
        self.record(JournalKind::Commit, Some(final_payload.clone()));
        if let Some((entered, release)) = &self.gated_commit {
            entered.notify_one();
            release.notified().await;
        }
        Ok(final_payload.clone())
    }

    async fn finish(&mut self, final_payload: &String) -> Result<String, Self::Error> {
        if self.ambiguous_finish {
            self.record(JournalKind::FinishAmbiguousFail, Some(final_payload.clone()));
            return Err(TestError::Ambiguous);
        }
        self.record(JournalKind::Finish, Some(final_payload.clone()));
        if self.duplicate_finish {
            // Defect injection: report a second successful finish.
            self.record(JournalKind::Finish, Some(final_payload.clone()));
        }
        Ok(final_payload.clone())
    }

    async fn abort(&mut self) -> Result<(), Self::Error> {
        self.record(JournalKind::Abort, None);
        Ok(())
    }

    fn cleanup_after_delivery_possible(&self) -> bool {
        self.cleanup_possible
    }

    // No `prepare_cleanup_after_delivery` override: the trait default
    // (capability-only) applies, matching the encoded contract that
    // cleanup is offered after every successful delivery.

    async fn cleanup_after_delivery(&mut self) -> Result<(), Self::Error> {
        self.record(JournalKind::Cleanup, None);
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
            TestError::RetryAfter { delay } => (
                DrafterErrorClass::RetryAfter {
                    delay: *delay,
                    scope: DrafterRateLimitScope::Global,
                },
                DeliveryCertainty::Rejected,
            ),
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
    errors: Arc<Mutex<Vec<DrafterErrorEvent>>>,
}

impl DrafterObserver for RecordingObserver {
    fn record(&self, event: DrafterEvent) {
        self.events.lock().unwrap().push(event);
    }

    fn record_error(&self, error: DrafterErrorEvent) {
        self.events.lock().unwrap().push(error.event);
        self.errors.lock().unwrap().push(error);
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum TraceMode {
    Snapshot,
    Accumulator,
}

struct Trace {
    journal: Vec<JournalEntry>,
    previews: Vec<String>,
    events: Vec<DrafterEvent>,
    error_events: Vec<DrafterErrorEvent>,
    pushes: usize,
    pushed_payloads: Vec<String>,
    max_revision_pushed: u64,
    terminal: Terminal,
    /// Snapshot mode only: the last preview must be the latest push.
    latest_expected: Option<String>,
    /// Whether the machine must run success cleanup exactly once per
    /// successful delivery (commit/finish), immediately after that
    /// delivery. Encodes the probed cleanup-per-delivery contract
    /// (see file header): every real runner's backend always reports
    /// cleanup possible, so this is `true`. The missing-cleanup
    /// control keeps it `true` while scripting
    /// `cleanup_possible == false` at the backend.
    cleanup_expected: bool,
    /// Payload every Commit/Finish journal entry must carry, when the
    /// trace claims one. Enumerated runners hand `"final"` to both
    /// commit and finish. Segment-rotation traces hand segment
    /// payloads (`"seg"`/`"seg1"`) to commit, so they set `None` and
    /// assert their finish payload bespoke instead of claiming a
    /// uniform terminal payload.
    expected_terminal_payload: Option<String>,
    mode: TraceMode,
    /// The trace is expected to end with previews disabled (preview
    /// timeout on a first edit-in-place preview), so zero
    /// PreviewSuccess events are legal.
    allow_no_preview_success: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Terminal {
    CommitFinish,
    Abort,
    Stopped,
    /// Finish without any commit — used only by the duplicate-finish
    /// defective control (a lone `finish()` call, duplicated by the
    /// fake). Shape: at least one Finish, no Commit, no Abort;
    /// duplicate detection is the separate `finishes > 1` invariant.
    FinishOnly,
}

/// Encodes the documented contract. Returns the first violated invariant.
fn check(trace: &Trace) -> Result<(), String> {
    let journal = &trace.journal;
    let count = |k: JournalKind| journal.iter().filter(|j| j.kind == k).count();
    let position = |k: JournalKind| journal.iter().position(|j| j.kind == k);

    // I1: successful preview deliveries carry strictly increasing
    // revisions within a segment, bounded by what was pushed. Every
    // PreviewSuccess must carry a revision — silently skipping `None`
    // would make this invariant vacuous if event reporting regressed.
    // Revisions restart per segment (segment rotation), so monotonicity
    // is tracked per observer segment.
    let mut last: Option<(u64, u64)> = None;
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
            if let Some((prev_segment, prev)) = last {
                if event.segment == prev_segment && revision <= prev {
                    return Err(format!("preview revisions not increasing: {prev} -> {revision}"));
                }
            }
            last = Some((event.segment, revision));
        }
    }
    if trace.pushes > 0 && preview_successes == 0 && !trace.allow_no_preview_success {
        return Err("pushes happened but no PreviewSuccess was reported".to_owned());
    }

    // I1b: observer/journal preview bijection. Every journaled
    // successful preview must be reported exactly once, and vice versa.
    let journal_previews = count(JournalKind::PreviewOk);
    if (journal_previews > 0 || preview_successes > 0) && journal_previews != preview_successes {
        return Err(format!(
            "preview count mismatch: journal PreviewOk={journal_previews} vs observer \
             PreviewSuccess={preview_successes}"
        ));
    }

    // I1c: latest-wins payload freshness (snapshot traces): the last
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

    // I2: segment/revision/payload linkage. The previews recorded by
    // the backend must be exactly the payloads journaled as handed to
    // `update`, and each delivered payload must be a pushed payload.
    // Snapshot mode: push-indices strictly increase (every delivered
    // preview is fresher than the previous — intermediate freshness,
    // not only the last). Accumulator mode: every delivered preview
    // equals the concatenation of pushes up to some prefix, prefix
    // indices are nondecreasing, and each preview prefix-extends the
    // previous one.
    let journal_payloads: Vec<Option<String>> = journal
        .iter()
        .filter(|j| j.kind == JournalKind::PreviewOk)
        .map(|j| j.payload.clone())
        .collect();
    if journal_payloads.len() != trace.previews.len()
        || journal_payloads
            .iter()
            .zip(trace.previews.iter())
            .any(|(journaled, delivered)| journaled.as_ref() != Some(delivered))
    {
        return Err(format!(
            "journal/preview payload divergence: journal={journal_payloads:?} previews={:?}",
            trace.previews
        ));
    }
    match trace.mode {
        TraceMode::Snapshot => {
            let mut last_index: Option<usize> = None;
            for payload in &trace.previews {
                let Some(index) = trace.pushed_payloads.iter().position(|p| p == payload) else {
                    return Err(format!("delivered preview {payload:?} was never pushed"));
                };
                if let Some(prev) = last_index {
                    if index <= prev {
                        return Err(format!(
                            "snapshot preview push-indices not strictly increasing: {prev} -> \
                             {index} (previews={:?})",
                            trace.previews
                        ));
                    }
                }
                last_index = Some(index);
            }
        }
        TraceMode::Accumulator => {
            let mut prefixes: Vec<String> = Vec::new();
            let mut acc = String::new();
            for push in &trace.pushed_payloads {
                acc.push_str(push);
                prefixes.push(acc.clone());
            }
            let mut last_index: Option<usize> = None;
            let mut previous: Option<&String> = None;
            for payload in &trace.previews {
                let Some(index) = prefixes.iter().position(|p| p == payload) else {
                    return Err(format!(
                        "accumulator preview {payload:?} is not a concatenation prefix of pushes"
                    ));
                };
                if let Some(prev) = last_index {
                    if index < prev {
                        return Err("accumulator preview prefix indices decreasing".to_owned());
                    }
                }
                if let Some(prev) = previous {
                    if !payload.starts_with(prev.as_str()) {
                        return Err(format!(
                            "accumulator preview {payload:?} does not prefix-extend {prev:?}"
                        ));
                    }
                }
                last_index = Some(index);
                previous = Some(payload);
            }
        }
    }

    // I3: terminal counts shared by the invariants below.
    let (commits, finishes, aborts) =
        (count(JournalKind::Commit), count(JournalKind::Finish), count(JournalKind::Abort));

    // I3a: a FinishAmbiguousFail is never legal inside an enumerated
    // terminal trace, whatever the terminal shape: the ambiguous-finish
    // contract (Unknown certainty, not retried, no abort fall-through)
    // is covered by its bespoke test, not via check(). Checked first
    // among the terminal invariants so no enumerated shape can mask it.
    let ambiguous_finishes = count(JournalKind::FinishAmbiguousFail);
    if ambiguous_finishes != 0 {
        return Err(format!(
            "FinishAmbiguousFail forbidden in enumerated terminal traces: \
             count={ambiguous_finishes} (ambiguous finish is covered by its bespoke test, not via \
             check()), journal={:?}",
            JournalEntry::kinds(journal)
        ));
    }

    // I3b: at-most-once successful deliveries/abort, reported before
    // cleanup counts and terminal shape so a duplicated delivery is
    // named as the duplicate it is.
    if commits > 1 {
        return Err(format!("duplicate successful Commit count {commits}"));
    }
    if finishes > 1 {
        return Err(format!("duplicate successful Finish count {finishes}"));
    }
    if aborts > 1 {
        return Err(format!("duplicate abort count {aborts}"));
    }

    // I3c: terminal payload linkage — every Commit/Finish journal
    // entry must carry the payload the trace claims was handed to the
    // terminal call (`expected_terminal_payload`, `"final"` for all
    // enumerated runners).
    if let Some(expected_payload) = &trace.expected_terminal_payload {
        for entry in
            journal.iter().filter(|e| matches!(e.kind, JournalKind::Commit | JournalKind::Finish))
        {
            if entry.payload.as_deref() != Some(expected_payload.as_str()) {
                return Err(format!(
                    "terminal payload linkage: {:?} entry payload {:?} != expected terminal \
                     payload {expected_payload:?}",
                    entry.kind, entry.payload
                ));
            }
        }
    }

    // I3d: cleanup adjacency + exact-once-per-delivery (see header
    // contract). Every Cleanup entry must immediately follow the
    // Commit/Finish entry it cleans up after (consecutive journal
    // entries), and — when the trace's backend contract reports
    // cleanup possible (`cleanup_expected`, always true for the real
    // runners) — cleanups-after-Commit must equal the Commit count
    // and cleanups-after-Finish must equal the Finish count. Missing
    // cleanup leaks the preview resource; surplus cleanup duplicates
    // a delivery side effect. Checked before terminal shape so the
    // missing-cleanup control reports the cleanup mismatch rather
    // than a shape mismatch.
    let mut cleanups_after_commit = 0_usize;
    let mut cleanups_after_finish = 0_usize;
    for (pos, _) in journal.iter().enumerate().filter(|(_, e)| e.kind == JournalKind::Cleanup) {
        match pos.checked_sub(1).and_then(|prev| journal.get(prev)).map(|e| e.kind) {
            Some(JournalKind::Commit) => cleanups_after_commit += 1,
            Some(JournalKind::Finish) => cleanups_after_finish += 1,
            other => {
                return Err(format!(
                    "Cleanup at journal[{pos}] does not immediately follow a Commit/Finish entry \
                     (previous={other:?}), journal={:?}",
                    JournalEntry::kinds(journal)
                ));
            }
        }
    }
    if trace.cleanup_expected {
        if cleanups_after_commit != commits {
            return Err(format!(
                "cleanup after Commit count {cleanups_after_commit} != Commit deliveries \
                 {commits} (exactly one cleanup per successful delivery), journal={:?}",
                JournalEntry::kinds(journal)
            ));
        }
        if cleanups_after_finish != finishes {
            return Err(format!(
                "cleanup after Finish count {cleanups_after_finish} != Finish deliveries \
                 {finishes} (exactly one cleanup per successful delivery), journal={:?}",
                JournalEntry::kinds(journal)
            ));
        }
    } else if cleanups_after_commit + cleanups_after_finish != 0 {
        return Err(format!(
            "cleanup ran although cleanup not expected: after-Commit={cleanups_after_commit} \
             after-Finish={cleanups_after_finish}, journal={:?}",
            JournalEntry::kinds(journal)
        ));
    }

    // I4: terminal-shape exclusivity. CommitFinish forbids Abort;
    // Stopped forbids Finish; Abort forbids both deliveries;
    // FinishOnly (duplicate-finish control) forbids Commit/Abort and
    // requires at least one Finish (duplicates caught by I3b).
    match trace.terminal {
        Terminal::CommitFinish => {
            if aborts != 0 {
                return Err(format!("commit+finish trace must not abort: {journal:?}"));
            }
            if commits != 1 || finishes != 1 {
                return Err(format!(
                    "commit+finish trace must commit and finish exactly once: {journal:?}"
                ));
            }
        }
        Terminal::Abort => {
            if aborts != 1 || commits != 0 || finishes != 0 {
                return Err(format!("abort trace shape violated: {journal:?}"));
            }
        }
        Terminal::Stopped => {
            if finishes != 0 {
                return Err(format!("stopped trace must not finish: {journal:?}"));
            }
            if commits != 1 || aborts != 1 {
                return Err(format!("stopped trace shape violated: {journal:?}"));
            }
        }
        Terminal::FinishOnly => {
            if commits != 0 || aborts != 0 || finishes == 0 {
                return Err(format!(
                    "finish-only trace shape violated (need Finish>=1, no Commit/Abort): \
                     {journal:?}"
                ));
            }
        }
    }

    // I5a: observer after-Abort ordering. After the observer Abort
    // event, no FinalSuccess, SegmentCommit, PreviewStart or
    // PreviewSuccess may be reported (WorkerStop legitimately follows
    // it — worker shutdown — and remains allowed). Only observer
    // event kinds are constrained here: the machine records Abort
    // *before* calling `backend.abort()`, so the journal Abort entry
    // legitimately follows the observer Abort event; journal entries
    // are never forbidden by cross-stream observer order.
    if let Some(abort_pos) = trace.events.iter().position(|e| e.kind == DrafterEventKind::Abort) {
        if let Some(bad) = trace.events[abort_pos + 1..].iter().find(|e| {
            matches!(
                e.kind,
                DrafterEventKind::FinalSuccess
                    | DrafterEventKind::SegmentCommit
                    | DrafterEventKind::PreviewStart
                    | DrafterEventKind::PreviewSuccess
            )
        }) {
            return Err(format!(
                "observer {:?} event after observer Abort (events={:?})",
                bad.kind,
                trace.events.iter().map(|e| e.kind).collect::<Vec<_>>()
            ));
        }
    }

    // I5b: observer/journal terminal bijection — every successful
    // Commit/Finish journal entry must be reported exactly once as
    // SegmentCommit/FinalSuccess, and vice versa, and likewise every
    // journal Abort must be reported exactly once as an observer Abort
    // (1 for Abort/Stopped shapes, 0 for CommitFinish/FinishOnly).
    // Reported after I5a so a terminal event after Abort is named as
    // the ordering violation it is, not merely a count mismatch.
    let observer_commits =
        trace.events.iter().filter(|e| e.kind == DrafterEventKind::SegmentCommit).count();
    if observer_commits != commits {
        return Err(format!(
            "observer SegmentCommit count {observer_commits} != journal Commit count {commits}"
        ));
    }
    let observer_finishes =
        trace.events.iter().filter(|e| e.kind == DrafterEventKind::FinalSuccess).count();
    if observer_finishes != finishes {
        return Err(format!(
            "observer FinalSuccess count {observer_finishes} != journal Finish count {finishes}"
        ));
    }
    let observer_aborts = trace.events.iter().filter(|e| e.kind == DrafterEventKind::Abort).count();
    if observer_aborts != aborts {
        return Err(format!(
            "observer Abort count {observer_aborts} != journal Abort count {aborts}"
        ));
    }

    // I6: forbidden-after-terminal (journal causal order).
    // After Abort: nothing at all — no preview attempt, commit, finish
    // (successful or ambiguous), or cleanup.
    if let Some(abort_pos) = position(JournalKind::Abort) {
        if journal[abort_pos + 1..].iter().any(|e| {
            matches!(
                e.kind,
                JournalKind::PreviewOk
                    | JournalKind::PreviewTransientFail
                    | JournalKind::PreviewRetryAfterFail
                    | JournalKind::PreviewHang
                    | JournalKind::Commit
                    | JournalKind::Finish
                    | JournalKind::FinishAmbiguousFail
                    | JournalKind::Cleanup
            )
        }) {
            return Err("backend entry after abort".to_owned());
        }
    }
    // After a successful Finish: no preview, commit, abort, or further
    // finish attempt. Cleanup is the sole legal follower, and its
    // adjacency/counts are enforced by I3d.
    if let Some(finish_pos) = position(JournalKind::Finish) {
        if journal[finish_pos + 1..].iter().any(|e| {
            matches!(
                e.kind,
                JournalKind::PreviewOk
                    | JournalKind::PreviewTransientFail
                    | JournalKind::PreviewRetryAfterFail
                    | JournalKind::PreviewHang
                    | JournalKind::Commit
                    | JournalKind::Finish
                    | JournalKind::FinishAmbiguousFail
                    | JournalKind::Abort
            )
        }) {
            return Err("backend entry after successful finish".to_owned());
        }
    }
    Ok(())
}

fn config() -> DraftConfig {
    DraftConfig {
        coalesce_window: Duration::from_millis(10),
        min_update_interval: Duration::from_millis(1),
        ..DraftConfig::default()
    }
}

fn has_kind(journal: &Arc<Mutex<Vec<JournalEntry>>>, kind: JournalKind) -> bool {
    journal.lock().unwrap().iter().any(|e| e.kind == kind)
}

async fn wait_for_preview(journal: &Arc<Mutex<Vec<JournalEntry>>>) {
    wait_for_kind(journal, JournalKind::PreviewOk).await;
}

async fn wait_for_kind(journal: &Arc<Mutex<Vec<JournalEntry>>>, kind: JournalKind) {
    for _ in 0..400 {
        tokio::task::yield_now().await;
        if has_kind(journal, kind) {
            return;
        }
        tokio::time::advance(Duration::from_millis(25)).await;
    }
    panic!("{kind:?} never appeared; journal: {:?}", journal.lock().unwrap());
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

fn clone_errors(observer: &RecordingObserver) -> Vec<DrafterErrorEvent> {
    observer.errors.lock().unwrap().clone()
}

#[allow(clippy::too_many_arguments)]
fn make_trace(
    journal: &Arc<Mutex<Vec<JournalEntry>>>,
    previews: &Arc<Mutex<Vec<String>>>,
    observer: &RecordingObserver,
    pushes: usize,
    pushed_payloads: Vec<String>,
    max_revision_pushed: u64,
    terminal: Terminal,
    latest_expected: Option<String>,
    mode: TraceMode,
) -> Trace {
    Trace {
        journal: journal_of(journal),
        previews: clone_previews(previews),
        events: clone_events(observer),
        error_events: clone_errors(observer),
        pushes,
        pushed_payloads,
        max_revision_pushed,
        terminal,
        latest_expected,
        cleanup_expected: true,
        expected_terminal_payload: Some("final".to_owned()),
        mode,
        allow_no_preview_success: false,
    }
}

// ---------- trace runners ----------

#[allow(clippy::too_many_arguments)]
async fn run_snapshot_trace(
    pushes: usize,
    preview_fails_once: bool,
    caps: Caps,
    terminal: Terminal,
) -> Trace {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver::default();
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.caps = caps;
    backend.preview_failures_left = usize::from(preview_fails_once);
    let gated = if terminal == Terminal::Stopped {
        Some((Arc::new(Notify::new()), Arc::new(Notify::new())))
    } else {
        None
    };
    if let Some((entered, release)) = &gated {
        backend.gated_commit = Some((Arc::clone(entered), Arc::clone(release)));
    }
    let (drafter, sink) = Drafter::snapshots_with_observer(
        backend,
        NoopLimiter,
        config(),
        Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
    )
    .unwrap();

    let mut max_revision = 0_u64;
    let mut pushed_payloads = Vec::new();
    for i in 0..pushes {
        let revision = sink.update(format!("p{i}")).unwrap();
        max_revision = revision.get();
        pushed_payloads.push(format!("p{i}"));
    }
    if pushes > 0 {
        tokio::time::advance(Duration::from_millis(25)).await;
        wait_for_preview(&journal).await;
        drafter.flush().await.unwrap();
    }

    match terminal {
        Terminal::CommitFinish => {
            let mut drafter = drafter;
            drafter.commit_segment("final".to_owned()).await.unwrap();
            drafter.finish("final".to_owned()).await.unwrap();
        }
        Terminal::Abort => {
            drafter.abort().await.unwrap();
        }
        Terminal::Stopped => {
            let (entered, release) = gated.unwrap();
            let mut drafter = drafter;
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
                Err(telorite::drafter::DraftAbortError::WorkerStopped)
            ));
            assert!(matches!(sink.update("late".to_owned()), Err(DraftPushError::Closed)));
        }
        // FinishOnly labels the duplicate-finish defective control
        // only; it is never run through this runner.
        Terminal::FinishOnly => unreachable!("FinishOnly is a control label, not a runner trace"),
    }

    make_trace(
        &journal,
        &previews,
        &observer,
        pushes,
        pushed_payloads,
        max_revision,
        terminal,
        (pushes > 0).then(|| format!("p{}", pushes - 1)),
        TraceMode::Snapshot,
    )
}

#[allow(clippy::too_many_arguments)]
async fn run_accumulator_trace(
    pushes: usize,
    preview_fails_once: bool,
    caps: Caps,
    terminal: Terminal,
) -> Trace {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver::default();
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.caps = caps;
    backend.preview_failures_left = usize::from(preview_fails_once);
    let (drafter, sink) = Drafter::accumulating_with_observer(
        ConcatAccumulator::default(),
        backend,
        NoopLimiter,
        config(),
        Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
    )
    .unwrap();

    let mut max_revision = 0_u64;
    let mut pushed_payloads = Vec::new();
    for i in 0..pushes {
        let revision = sink.push(format!("p{i};")).unwrap();
        max_revision = revision.get();
        pushed_payloads.push(format!("p{i};"));
    }
    if pushes > 0 {
        tokio::time::advance(Duration::from_millis(25)).await;
        wait_for_preview(&journal).await;
        drafter.flush().await.unwrap();
    }
    // Gated stop is exercised in snapshot mode; accumulator traces use
    // abort as their third terminal shape.
    let effective_terminal = if terminal == Terminal::Stopped { Terminal::Abort } else { terminal };
    match effective_terminal {
        Terminal::CommitFinish => {
            let mut drafter = drafter;
            drafter.commit_segment("final".to_owned()).await.unwrap();
            drafter.finish("final".to_owned()).await.unwrap();
        }
        Terminal::Abort | Terminal::Stopped => drafter.abort().await.unwrap(),
        Terminal::FinishOnly => unreachable!("FinishOnly is a control label, not a runner trace"),
    }
    make_trace(
        &journal,
        &previews,
        &observer,
        pushes,
        pushed_payloads,
        max_revision,
        effective_terminal,
        None,
        TraceMode::Accumulator,
    )
}

// ---------- enumerated traces ----------

#[tokio::test(start_paused = true)]
async fn oracle_snapshot_traces_satisfy_contract_invariants() {
    for pushes in [0_usize, 1, 2] {
        for fails in [false, true] {
            for caps in [Caps::Native, Caps::EditInPlace] {
                for terminal in [Terminal::CommitFinish, Terminal::Abort] {
                    let trace = run_snapshot_trace(pushes, fails, caps, terminal).await;
                    check(&trace).unwrap_or_else(|e| {
                        panic!(
                            "invariant violated (pushes={pushes} fails={fails} caps={caps:?} \
                             terminal={terminal:?}): {e}\njournal={:?}\npreviews={:?}",
                            JournalEntry::kinds(&trace.journal),
                            trace.previews
                        )
                    });
                    // Latest-wins: with no failures the last delivered
                    // preview is the last pushed payload.
                    if pushes > 0 && !fails {
                        assert_eq!(
                            trace.previews.last().map(String::as_str),
                            Some(format!("p{}", pushes - 1).as_str()),
                            "journal={:?}",
                            JournalEntry::kinds(&trace.journal)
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
                    let trace = run_accumulator_trace(pushes, fails, caps, terminal).await;
                    check(&trace).unwrap_or_else(|e| {
                        panic!(
                            "invariant violated (pushes={pushes} fails={fails} caps={caps:?} \
                             terminal={terminal:?}): {e}\njournal={:?}\npreviews={:?}",
                            JournalEntry::kinds(&trace.journal),
                            trace.previews
                        )
                    });
                    if pushes > 0 && !fails {
                        let expected: String = (0..pushes).map(|i| format!("p{i};")).collect();
                        assert_eq!(
                            trace.previews.last(),
                            Some(&expected),
                            "journal={:?}",
                            JournalEntry::kinds(&trace.journal)
                        );
                    }
                }
            }
        }
    }
}

/// Multi-event monotonicity: flushes between pushes produce multiple
/// PreviewSuccess events whose revisions must strictly increase. This
/// exercises the branch of I1 that single-flush traces cannot reach,
/// and the snapshot payload linkage (indices 0 then 1).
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

        let mut trace = make_trace(
            &journal,
            &previews,
            &observer,
            2,
            vec!["p0".to_owned(), "p1".to_owned()],
            2,
            Terminal::CommitFinish,
            Some("p1".to_owned()),
            TraceMode::Snapshot,
        );
        // This trace's commit carries the segment payload "seg", not
        // the terminal "final", so it claims no uniform terminal
        // payload; the finish payload is asserted bespoke below.
        trace.expected_terminal_payload = None;
        check(&trace).unwrap();
        assert_eq!(
            trace
                .journal
                .iter()
                .find(|e| e.kind == JournalKind::Finish)
                .and_then(|e| e.payload.as_deref()),
            Some("final"),
            "finish must carry the terminal payload"
        );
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
/// segment; previews continue in the new segment (revisions restart
/// per segment, payload indices keep increasing across segments).
#[tokio::test(start_paused = true)]
async fn oracle_segment_rotation_reopens_and_previews_again() {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver::default();
    let backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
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
    let mut trace = make_trace(
        &journal,
        &previews,
        &observer,
        2,
        vec!["p0".to_owned(), "next".to_owned()],
        1,
        Terminal::CommitFinish,
        Some("next".to_owned()),
        TraceMode::Snapshot,
    );
    // This trace's commit carries the segment payload "seg1", not the
    // terminal "final", so it claims no uniform terminal payload; the
    // finish payload is asserted bespoke below.
    trace.expected_terminal_payload = None;
    check(&trace).unwrap();
    assert_eq!(
        trace
            .journal
            .iter()
            .find(|e| e.kind == JournalKind::Finish)
            .and_then(|e| e.payload.as_deref()),
        Some("final"),
        "finish must carry the terminal payload"
    );
    let journal = journal_of(&journal);
    assert_eq!(journal.iter().filter(|e| e.kind == JournalKind::Commit).count(), 1);
    assert_eq!(journal.iter().filter(|e| e.kind == JournalKind::Finish).count(), 1);
    // Probed cleanup contract: one success-cleanup per delivery.
    assert_eq!(journal.iter().filter(|e| e.kind == JournalKind::Cleanup).count(), 2);
}

#[tokio::test(start_paused = true)]
async fn oracle_stop_during_gated_commit_never_resurrects_source() {
    for caps in [Caps::Native, Caps::EditInPlace] {
        let trace = run_snapshot_trace(1, false, caps, Terminal::Stopped).await;
        check(&trace).unwrap();
        let journal = &trace.journal;
        assert_eq!(
            journal.iter().filter(|e| e.kind == JournalKind::Commit).count(),
            1,
            "{journal:?}"
        );
        assert_eq!(
            journal.iter().filter(|e| e.kind == JournalKind::Abort).count(),
            1,
            "{journal:?}"
        );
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
        Err(telorite::drafter::DraftFinishError::Backend { delivery, class, .. }) => {
            assert_eq!(delivery, DeliveryCertainty::Unknown);
            assert_eq!(class, DrafterErrorClass::Ambiguous);
        }
        other => panic!("expected Backend{{Unknown}}, got {other:?}"),
    }
    let attempts = journal
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e.kind == JournalKind::FinishAmbiguousFail)
        .count();
    assert_eq!(attempts, 1, "ambiguous finish must not be retried as a plain failure");
    assert_eq!(
        journal.lock().unwrap().iter().filter(|e| e.kind == JournalKind::Abort).count(),
        0,
        "ambiguous finish must not fall through to abort cleanup"
    );
}

/// Preview timeout: the first `update` hangs past `request_timeout`.
/// The machine must surface a PreviewTimeout classified Unknown. For
/// a first edit-in-place preview the timeout is not retry-safe (the
/// request may have created the preview message), so previews become
/// disabled — flush fails terminally with PreviewDisabled and no
/// PreviewSuccess is ever reported for that revision — while commit +
/// finish still succeed. For a native draft the same timeout is
/// retry-safe, the retry delivers the same revision, and flush then
/// succeeds.
#[tokio::test(start_paused = true)]
async fn oracle_preview_timeout_is_unknown_and_terminal_only_when_unsafe() {
    for caps in [Caps::Native, Caps::EditInPlace] {
        let journal = Arc::new(Mutex::new(Vec::new()));
        let previews = Arc::new(Mutex::new(Vec::new()));
        let observer = RecordingObserver::default();
        let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
        backend.caps = caps;
        backend.hang_preview_once = true;
        let timeout_config = DraftConfig {
            coalesce_window: Duration::from_millis(10),
            min_update_interval: Duration::from_millis(1),
            request_timeout: Duration::from_millis(60),
            retry_initial: Duration::from_millis(20),
            retry_max: Duration::from_millis(40),
            ..DraftConfig::default()
        };
        let (mut drafter, sink) = Drafter::snapshots_with_observer(
            backend,
            NoopLimiter,
            timeout_config,
            Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
        )
        .unwrap();
        sink.update("p0".to_owned()).unwrap();
        // Advance until the timeout disposition is observable.
        for _ in 0..400 {
            tokio::task::yield_now().await;
            // The hang attempt must have been journaled first.
            if clone_errors(&observer)
                .iter()
                .any(|e| e.event.kind == DrafterEventKind::PreviewTimeout)
            {
                break;
            }
            tokio::time::advance(Duration::from_millis(10)).await;
        }
        let timeout_errors: Vec<DrafterErrorEvent> = clone_errors(&observer)
            .into_iter()
            .filter(|e| e.event.kind == DrafterEventKind::PreviewTimeout)
            .collect();
        assert_eq!(timeout_errors.len(), 1, "errors={:?}", clone_errors(&observer));
        assert_eq!(timeout_errors[0].disposition.delivery, DeliveryCertainty::Unknown);
        assert_eq!(
            timeout_errors[0].disposition.class,
            DrafterErrorClass::Transient { retry_safe: caps == Caps::Native }
        );

        let mut allow_no_preview_success = false;
        match caps {
            Caps::EditInPlace => {
                // Terminal preview error shape: flush is disabled and
                // the timed-out revision is never delivered.
                allow_no_preview_success = true;
                assert!(matches!(
                    drafter.flush().await,
                    Err(telorite::drafter::DraftFlushError::PreviewDisabled)
                ));
                assert!(clone_previews(&previews).is_empty(), "timed-out revision delivered");
                assert!(
                    !clone_events(&observer)
                        .iter()
                        .any(|e| e.kind == DrafterEventKind::PreviewSuccess),
                    "PreviewSuccess reported for timed-out revision"
                );
            }
            Caps::Native => {
                tokio::time::advance(Duration::from_millis(25)).await;
                wait_for_preview(&journal).await;
                drafter.flush().await.unwrap();
                assert_eq!(clone_previews(&previews), vec!["p0".to_owned()]);
            }
        }
        drafter.commit_segment("final".to_owned()).await.unwrap();
        drafter.finish("final".to_owned()).await.unwrap();

        let mut trace = make_trace(
            &journal,
            &previews,
            &observer,
            1,
            vec!["p0".to_owned()],
            1,
            Terminal::CommitFinish,
            (caps == Caps::Native).then(|| "p0".to_owned()),
            TraceMode::Snapshot,
        );
        trace.allow_no_preview_success = allow_no_preview_success;
        check(&trace).unwrap();
        assert!(has_kind(&journal, JournalKind::PreviewHang));
    }
}

/// Preview RetryAfter: the first preview attempt is rejected with an
/// explicit RetryAfter delay. The retry must not be journaled before
/// the delay has elapsed (paused-clock journal timestamps), and the
/// eventual preview carries the pushed payload.
#[tokio::test(start_paused = true)]
async fn oracle_preview_retry_after_delay_is_respected() {
    let delay = Duration::from_millis(90);
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver::default();
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.retry_after_preview = Some(delay);
    let (mut drafter, sink) = Drafter::snapshots_with_observer(
        backend,
        NoopLimiter,
        config(),
        Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
    )
    .unwrap();
    sink.update("p0".to_owned()).unwrap();
    tokio::time::advance(Duration::from_millis(25)).await;
    wait_for_kind(&journal, JournalKind::PreviewRetryAfterFail).await;
    let fail_elapsed = journal_of(&journal)
        .iter()
        .find(|e| e.kind == JournalKind::PreviewRetryAfterFail)
        .map(|e| e.elapsed_ms)
        .expect("retry-after failure journaled");
    assert!(
        !has_kind(&journal, JournalKind::PreviewOk),
        "preview delivered before RetryAfter delay elapsed: {:?}",
        journal_of(&journal)
    );
    wait_for_preview(&journal).await;
    let ok_elapsed = journal_of(&journal)
        .iter()
        .find(|e| e.kind == JournalKind::PreviewOk)
        .map(|e| e.elapsed_ms)
        .expect("retry preview journaled");
    assert!(
        ok_elapsed >= fail_elapsed + delay.as_millis(),
        "retry preview at {ok_elapsed}ms, only {}ms after RetryAfter failure at {fail_elapsed}ms \
         (delay {}ms)",
        ok_elapsed.saturating_sub(fail_elapsed),
        delay.as_millis()
    );
    assert!(
        clone_events(&observer).iter().any(|e| e.kind == DrafterEventKind::RetryAfter),
        "RetryAfter event missing: {:?}",
        clone_events(&observer)
    );
    drafter.flush().await.unwrap();
    drafter.commit_segment("final".to_owned()).await.unwrap();
    drafter.finish("final".to_owned()).await.unwrap();

    let trace = make_trace(
        &journal,
        &previews,
        &observer,
        1,
        vec!["p0".to_owned()],
        1,
        Terminal::CommitFinish,
        Some("p0".to_owned()),
        TraceMode::Snapshot,
    );
    check(&trace).unwrap();
}

/// Cancellation: a flush waiter is dropped mid-preview and `stop()` is
/// issued while the preview is gated. Releasing the preview afterwards
/// must not produce any backend entry after the abort, and pushes are
/// closed from the moment stop begins.
#[tokio::test(start_paused = true)]
async fn oracle_stop_during_gated_preview_never_previews_after_abort() {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver::default();
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    let (entered, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    backend.gated_preview = Some((Arc::clone(&entered), Arc::clone(&release)));
    let (drafter, sink) = Drafter::snapshots_with_observer(
        backend,
        NoopLimiter,
        config(),
        Arc::new(observer.clone()) as Arc<dyn DrafterObserver>,
    )
    .unwrap();
    sink.update("p0".to_owned()).unwrap();
    tokio::time::advance(Duration::from_millis(25)).await;
    wait_for_kind(&journal, JournalKind::PreviewHang).await;

    // Drop a flush future mid-preview: the worker's preview is not
    // cancelled by losing its waiter.
    {
        let mut flush_fut = std::pin::pin!(drafter.flush());
        assert!(futures::poll!(&mut flush_fut).is_pending());
        assert!(futures::poll!(&mut flush_fut).is_pending());
    }

    let handle = drafter.handle();
    let mut stop = std::pin::pin!(handle.stop());
    assert!(futures::poll!(&mut stop).is_pending());
    assert!(matches!(sink.update("during-stop".to_owned()), Err(DraftPushError::Closed)));

    // Release after stop began: the gated preview completes *before*
    // the queued abort runs, never after it.
    release.notify_one();
    stop.await.unwrap();
    assert!(matches!(sink.update("late".to_owned()), Err(DraftPushError::Closed)));

    let trace = make_trace(
        &journal,
        &previews,
        &observer,
        1,
        vec!["p0".to_owned()],
        1,
        Terminal::Abort,
        Some("p0".to_owned()),
        TraceMode::Snapshot,
    );
    check(&trace).unwrap();
    let kinds = JournalEntry::kinds(&trace.journal);
    let abort_pos = kinds.iter().position(|k| *k == JournalKind::Abort).expect("abort journaled");
    assert!(
        kinds[abort_pos + 1..].iter().all(|k| !matches!(
            k,
            JournalKind::PreviewOk
                | JournalKind::PreviewHang
                | JournalKind::Commit
                | JournalKind::Finish
                | JournalKind::Cleanup
        )),
        "backend entry after abort: {kinds:?}"
    );
}

/// Delivery certainty: a transient preview failure classified Unknown
/// (the request may have been applied) is not a terminal NotAttempted
/// outcome. The machine retries the preview, the retry delivers, and
/// commit+finish still succeed — journal order fail -> ok.
#[tokio::test(start_paused = true)]
async fn oracle_transient_unknown_preview_failure_recovers_to_finish() {
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver::default();
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.preview_failures_left = 1;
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
    drafter.commit_segment("final".to_owned()).await.unwrap();
    drafter.finish("final".to_owned()).await.unwrap();

    let trace = make_trace(
        &journal,
        &previews,
        &observer,
        1,
        vec!["p0".to_owned()],
        1,
        Terminal::CommitFinish,
        Some("p0".to_owned()),
        TraceMode::Snapshot,
    );
    // Journal order: transient failure strictly before the successful
    // retry delivery of the same payload.
    let kinds = JournalEntry::kinds(&trace.journal);
    let fail_pos = kinds
        .iter()
        .position(|k| *k == JournalKind::PreviewTransientFail)
        .expect("transient failure journaled");
    let ok_pos =
        kinds.iter().position(|k| *k == JournalKind::PreviewOk).expect("retry delivery journaled");
    assert!(fail_pos < ok_pos, "journal order must be fail -> ok: {kinds:?}");
    assert_eq!(trace.journal[ok_pos].payload.as_deref(), Some("p0"));
    // The failure was classified Unknown — not a NotAttempted terminal.
    let preview_error = trace
        .error_events
        .iter()
        .find(|e| e.event.kind == DrafterEventKind::PreviewError)
        .expect("PreviewError disposition observable");
    assert_eq!(preview_error.disposition.delivery, DeliveryCertainty::Unknown);
    assert_eq!(preview_error.disposition.class, DrafterErrorClass::Transient { retry_safe: true });
    check(&trace).unwrap();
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
    // Honestly labelled FinishOnly: a lone finish() call was made (no
    // commit), so the Finish>=1 shape holds and rejection is justified
    // by duplicate detection (Finish count 2), not by a commits!=1
    // shape mismatch under a mislabelled CommitFinish terminal.
    let trace = make_trace(
        &journal,
        &previews,
        &observer,
        1,
        vec!["p0".to_owned()],
        1,
        Terminal::FinishOnly,
        Some("p0".to_owned()),
        TraceMode::Snapshot,
    );
    let err = check(&trace).expect_err("duplicate finish must trip the checker");
    assert!(
        err.contains("duplicate") && err.contains("Finish"),
        "expected duplicate-Finish failure, got: {err} (journal={:?})",
        JournalEntry::kinds(&trace.journal)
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
    let trace = make_trace(
        &journal,
        &previews,
        &observer,
        2,
        vec!["p0".to_owned(), "p1".to_owned()],
        2,
        Terminal::CommitFinish,
        Some("p1".to_owned()),
        TraceMode::Snapshot,
    );
    let err = check(&trace).expect_err("stale preview must trip the checker");
    assert!(err.contains("stale preview"), "expected staleness failure, got: {err}");

    // Missing-cleanup control — an expectation-vs-offer demonstration,
    // NOT a machine defect: the trace expects the cleanup owed after
    // the successful finish (`cleanup_expected` stays true, the
    // contract this oracle encodes), while the scripted backend
    // reports `cleanup_possible == false`, so the machine — correctly
    // following the backend's missing offer — runs no cleanup. The
    // checker rejects the trace because cleanups-after-Finish (0) !=
    // Finish count (1): the count expectation tracks the backend
    // offer, it does not accuse the machine of misbehaviour.
    let journal = Arc::new(Mutex::new(Vec::new()));
    let previews = Arc::new(Mutex::new(Vec::new()));
    let mut backend = JournalBackend::new(Arc::clone(&journal), Arc::clone(&previews));
    backend.cleanup_possible = false;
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
    assert_eq!(
        journal_of(&journal).iter().filter(|e| e.kind == JournalKind::Cleanup).count(),
        0,
        "scripted backend must exhibit the missing cleanup offer for this control to mean anything"
    );
    let trace = make_trace(
        &journal,
        &previews,
        &observer,
        1,
        vec!["p0".to_owned()],
        1,
        Terminal::CommitFinish,
        Some("p0".to_owned()),
        TraceMode::Snapshot,
    );
    let err = check(&trace).expect_err("missing cleanup must trip the checker");
    assert!(err.contains("cleanup"), "expected cleanup failure, got: {err}");
}

// ---------- synthetic checker probes (hand-built traces) ----------

fn synthetic_journal(kind: JournalKind, payload: Option<&str>) -> JournalEntry {
    JournalEntry { kind, payload: payload.map(str::to_owned), elapsed_ms: 0 }
}

fn synthetic_event(kind: DrafterEventKind, revision: Option<DraftRevision>) -> DrafterEvent {
    DrafterEvent {
        instance_id: 1,
        kind,
        mode: DrafterMode::EditInPlace,
        chat_id: ChatId(1),
        segment: 0,
        revision,
        from_revision: None,
        to_revision: None,
        operation: None,
        draft_id: None,
        preview_message_id: Some(MessageId(1)),
    }
}

/// Synthetic probes for the round-3 checker holes: each mutation of a
/// known-good hand-built trace must be rejected by `check()` for the
/// named invariant. The unmutated bases pass first, so a rejection
/// cannot be vacuous (an always-failing checker would fail the bases).
#[test]
fn oracle_checker_rejects_synthetic_terminal_holes() {
    let commit_finish = || Trace {
        journal: vec![
            synthetic_journal(JournalKind::PreviewOk, Some("p0")),
            synthetic_journal(JournalKind::Commit, Some("final")),
            synthetic_journal(JournalKind::Cleanup, None),
            synthetic_journal(JournalKind::Finish, Some("final")),
            synthetic_journal(JournalKind::Cleanup, None),
        ],
        previews: vec!["p0".to_owned()],
        events: vec![
            synthetic_event(DrafterEventKind::PreviewStart, None),
            synthetic_event(DrafterEventKind::PreviewSuccess, Some(DraftRevision(1))),
            synthetic_event(DrafterEventKind::SegmentCommit, None),
            synthetic_event(DrafterEventKind::FinalSuccess, None),
        ],
        error_events: Vec::new(),
        pushes: 1,
        pushed_payloads: vec!["p0".to_owned()],
        max_revision_pushed: 1,
        terminal: Terminal::CommitFinish,
        latest_expected: Some("p0".to_owned()),
        cleanup_expected: true,
        expected_terminal_payload: Some("final".to_owned()),
        mode: TraceMode::Snapshot,
        allow_no_preview_success: false,
    };
    check(&commit_finish()).expect("synthetic commit+finish base trace must pass");

    // Hole 1: FinishAmbiguousFail is forbidden in every enumerated
    // terminal shape (count must be 0), not only after a terminal entry.
    for terminal in
        [Terminal::CommitFinish, Terminal::Abort, Terminal::Stopped, Terminal::FinishOnly]
    {
        let mut trace = commit_finish();
        trace.terminal = terminal;
        trace.journal.insert(1, synthetic_journal(JournalKind::FinishAmbiguousFail, Some("final")));
        let err = check(&trace).expect_err("ambiguous finish must be rejected");
        assert!(
            err.contains("FinishAmbiguousFail"),
            "expected FinishAmbiguousFail failure for {terminal:?}, got: {err}"
        );
    }

    // Hole 2a: observer/journal terminal bijection.
    let mut trace = commit_finish();
    trace.events.retain(|e| e.kind != DrafterEventKind::FinalSuccess);
    let err = check(&trace).expect_err("unreported Finish must be rejected");
    assert!(err.contains("FinalSuccess"), "expected FinalSuccess bijection failure, got: {err}");

    let mut trace = commit_finish();
    trace.events.retain(|e| e.kind != DrafterEventKind::SegmentCommit);
    let err = check(&trace).expect_err("unreported Commit must be rejected");
    assert!(err.contains("SegmentCommit"), "expected SegmentCommit bijection failure, got: {err}");

    // Hole 2b: no FinalSuccess/SegmentCommit/PreviewStart/PreviewSuccess
    // after the observer Abort event (WorkerStop after Abort is legal
    // and present in the passing base).
    let abort_trace = || Trace {
        journal: vec![
            synthetic_journal(JournalKind::PreviewOk, Some("p0")),
            synthetic_journal(JournalKind::Abort, None),
        ],
        previews: vec!["p0".to_owned()],
        events: vec![
            synthetic_event(DrafterEventKind::PreviewStart, None),
            synthetic_event(DrafterEventKind::PreviewSuccess, Some(DraftRevision(1))),
            synthetic_event(DrafterEventKind::Abort, None),
            synthetic_event(DrafterEventKind::WorkerStop, None),
        ],
        error_events: Vec::new(),
        pushes: 1,
        pushed_payloads: vec!["p0".to_owned()],
        max_revision_pushed: 1,
        terminal: Terminal::Abort,
        latest_expected: Some("p0".to_owned()),
        cleanup_expected: true,
        expected_terminal_payload: Some("final".to_owned()),
        mode: TraceMode::Snapshot,
        allow_no_preview_success: false,
    };
    check(&abort_trace()).expect("synthetic abort base (WorkerStop after Abort) must pass");

    // Hole 2c: observer Abort count must biject with journal Abort
    // count (1 here). Zero observer Aborts (unreported abort) and two
    // observer Aborts (duplicated report) are both rejected; the
    // unmutated bases above (Abort with one, CommitFinish with zero)
    // still pass, so the rejection is not vacuous.
    let mut trace = abort_trace();
    trace.events.retain(|e| e.kind != DrafterEventKind::Abort);
    let err = check(&trace).expect_err("unreported Abort must be rejected");
    assert!(err.contains("observer Abort count"), "expected Abort bijection failure, got: {err}");

    let mut trace = abort_trace();
    let abort_pos = trace.events.iter().position(|e| e.kind == DrafterEventKind::Abort).unwrap();
    trace.events.insert(abort_pos + 1, synthetic_event(DrafterEventKind::Abort, None));
    let err = check(&trace).expect_err("duplicated observer Abort must be rejected");
    assert!(err.contains("observer Abort count"), "expected Abort bijection failure, got: {err}");

    for kind in [
        DrafterEventKind::FinalSuccess,
        DrafterEventKind::SegmentCommit,
        DrafterEventKind::PreviewStart,
    ] {
        let mut trace = abort_trace();
        let abort_pos =
            trace.events.iter().position(|e| e.kind == DrafterEventKind::Abort).unwrap();
        trace.events.insert(abort_pos + 1, synthetic_event(kind, None));
        let err = check(&trace).expect_err("terminal/preview event after Abort must be rejected");
        assert!(
            err.contains("after observer Abort"),
            "expected after-Abort failure for {kind:?}, got: {err}"
        );
    }
    // PreviewSuccess after Abort, built so the earlier preview
    // invariants (revision order, journal bijection, payload indices)
    // hold and only the after-Abort ordering is violated.
    let mut trace = abort_trace();
    trace.journal.insert(1, synthetic_journal(JournalKind::PreviewOk, Some("p1")));
    trace.previews.push("p1".to_owned());
    trace.pushed_payloads.push("p1".to_owned());
    trace.max_revision_pushed = 2;
    trace.latest_expected = Some("p1".to_owned());
    let abort_pos = trace.events.iter().position(|e| e.kind == DrafterEventKind::Abort).unwrap();
    trace.events.insert(
        abort_pos + 1,
        synthetic_event(DrafterEventKind::PreviewSuccess, Some(DraftRevision(2))),
    );
    let err = check(&trace).expect_err("PreviewSuccess after Abort must be rejected");
    assert!(err.contains("after observer Abort"), "expected after-Abort failure, got: {err}");

    // Hole 3a: Cleanup must immediately follow its Commit/Finish entry.
    let mut trace = commit_finish();
    let cleanup = trace.journal.remove(2); // cleanup after Commit
    trace.journal.insert(1, cleanup); // ...moved to after PreviewOk
    let err = check(&trace).expect_err("non-adjacent cleanup must be rejected");
    assert!(
        err.contains("Cleanup") && err.contains("immediately follow"),
        "expected cleanup-adjacency failure, got: {err}"
    );

    // Hole 3b: exactly one cleanup per delivery, per delivery kind.
    let mut trace = commit_finish();
    trace.journal.remove(4); // drop cleanup after Finish
    let err = check(&trace).expect_err("missing cleanup after Finish must be rejected");
    assert!(err.contains("cleanup after Finish"), "expected per-kind cleanup failure, got: {err}");

    let mut trace = commit_finish();
    trace.journal.remove(2); // drop cleanup after Commit
    let err = check(&trace).expect_err("missing cleanup after Commit must be rejected");
    assert!(err.contains("cleanup after Commit"), "expected per-kind cleanup failure, got: {err}");

    // Hole 4: Commit/Finish entries must carry the expected terminal
    // payload ("final").
    for pos in [1_usize, 3_usize] {
        let mut trace = commit_finish();
        trace.journal[pos].payload = Some("wrong".to_owned());
        let err = check(&trace).expect_err("wrong terminal payload must be rejected");
        assert!(
            err.contains("terminal payload"),
            "expected terminal-payload failure at journal[{pos}], got: {err}"
        );
    }
}
