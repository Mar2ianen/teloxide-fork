# Independent review: reconciliation merge f323b794 + oracle port / B3R-08 residual fix a4e18d05

Scope: merge commit `f323b794` (parents `5d5e61c3` audit branch and
`1908a62c` origin/next) and follow-up `a4e18d05` (scheduler test port +
`recompute_ownerless_reservation_after_refund` + registry updates), against
`docs/audit/reconciliation-next-5b7553e2.md` and the maintainer plan
(scheduler production = next #779–#781; B3-D02 FIFO from #780; independent
oracles ported; every reproducer re-run on the new base).

## Verdict

accept-with-notes

The merge is a clean union: scheduler production at the merge is
byte-identical to origin/next, the dispatcher auto-merge loses nothing from
either parent, and every other merged file blob-equals one parent. The
recompute fix is semantically sound on the production-reachable paths
(dead owner after grant), preserves FIFO, and is pinned by a mutant that
fails exactly the three refund reproducers. All seven ported test functions
are byte-identical to their pre-merge versions; no oracle was weakened in
the port. Notes below are residuals/documentation items, none blocking.

## Findings

### 1. Merge correctness — verified, no losses on either side

- `git show f323b794:.../scheduler.rs` is byte-identical to
  `1908a62c:.../scheduler.rs` (`diff -q` clean; identical length). The only
  conflict (scheduler.rs) was resolved wholesale to next, as planned.
- HEAD vs next scheduler diff (`git diff 1908a62c HEAD`) has exactly two
  production hunks: (a) the new `recompute_ownerless_reservation_after_refund`
  fn at scheduler.rs:1341–1392, and (b) its call site + 3-line comment change
  at scheduler.rs:2253–2261 (one comment line replaced). Everything else is
  inside `mod tests` (line 2621+): the new `BoundedOp` variant, its
  early-return arm, and the appended ported tests. No other production drift
  from next.
- `scheduler/window.rs` at merge == next (the `chat_window_applies` #353
  unification); shutdown_token.rs, drafter/telegram.rs, keyboard_button.rs,
  storage benches, CHANGELOG/MIGRATION and the 0.21 ledger files at merge ==
  next; all branch-only files (storage, polling, multipart/codegen,
  moderation, auth, docs/audit/**) blob-equal the branch parent. Cargo.lock
  == branch and next's lock == base lock (4216c424), so no lockfile loss.
- Dispatcher: merge vs branch parent is exactly +36 lines — the ac939902
  guard (`EndCancelledCycle` Drop calling `self.0.cancelled()`, dispatcher
  :636–646 at HEAD) plus its `dropping_dispatch_cycle_releases_admitted_shutdown`
  test. Merge vs next contains only the pre-existing branch fixes, reviewed
  line-by-line with no accidental rollbacks: phase-tagged panics
  (`PanicPhase`, `ErrorHandlerPanicked`/`DefaultHandlerPanicked`), drop
  reports (`MalformedUpdate`/`ErrorUpdate`/`DistributionPanicked`),
  privacy-safe `summarize_unhandled_update` replacing the `Debug` warn, and
  the matching `WorkerError` variants/Display/tests. The only next-side
  lines changed relative to next are the warn line and the
  `handle_update` signature — both already changed identically on the branch
  pre-merge. Guard test present at HEAD; suite green (below).
- dialogue.rs at merge/HEAD == branch (B5-D10 store-then-readback,
  `self.get().await` at dialogue.rs:255); next's dialogue blob == base blob,
  so there was nothing on the next side to lose.

### 2. Recompute fix — correct on reachable paths; three minor notes

Semantics verified against `complete()` (scheduler.rs:2175–2268),
`promote_reservations` (:1490–1546) and `window.rs`:

- Live-owner path unchanged: recompute returns immediately when
  `reference_alive(owner)`; the preceding `rearm_reservation_owner` keeps
  next's behaviour. Cancelled-owner path: `remove_waiting` →
  `release_reservation` already wakes the queue, so such reservations do not
  persist to refund time. The production-reachable trigger is the
  granted-owner case: `grant()` removes the owner job, leaving
  `reservation.owner` pointing at a dead ref — exactly the
  `refund_releases_...` second-refund scenario (natural trace, no surgery).
- Absent-set = `now` is justified by call order: in `complete()`, chat and
  class-chat sets are refunded and removed-if-idle (:2226–2251) *before* the
  refund loop (:2253). Idle means history pruned to empty
  (`retire_window(0)`, policy.rs:14), i.e. `earliest_for == now` on an empty
  set anyway. The Global branch uses the always-present field directly. The
  ClassGlobal absent branch is unreachable in this call path (that map is
  never removed in `complete()`); treating absent as unconstrained there is
  harmless and defensive.
- Dead-front dropping mirrors `promote_reservations` verbatim (pop_front +
  `stale.saturating_sub(1)`), removes the reservation when the queue drains
  to nothing (no live parked jobs remain by construction), and takes
  `head_ref` = first live front. FIFO is preserved: the queue is otherwise
  untouched, the head stays at the front and becomes owner, and promotion
  pops that same front first; newer candidates still park behind it. The
  deadline is `earliest_for(now, head_weight).max(now)` — the same pacing
  `rearm_reservations` applies — and grant-time admission rechecks all
  windows/penalties, so recomputing one window's deadline cannot over-grant.
- Mutant (local, scheduler.rs only): commenting out the recompute call fails
  exactly the three refund tests (124 passed / 3 failed); file restored and
  sha256-verified byte-identical
  (`27bf26f3…ac260` before and after; `git diff` empty).

Notes (non-blocking):

- N1 (back-pointer): recompute sets `reservation.owner = Some(head)` but not
  the head job's `reservation_owner` back-pointer (cf. creation at :1785,
  singular per job). Consequence: cancelling the new owner later does not
  trigger `release_reservation` for this window, and re-blocking the head on
  a different window does not release this reservation via
  `release_previous_reservation_if_changed`; followers wake at the
  recomputed deadline instead of immediately. Liveness-delay only (deadline
  is the head's own earliest-fit), no safety impact; the safety replay
  (which cancels oldest-pending throughout) passes. Also, one head can
  become owner of several refunded windows at once, which the singular
  back-pointer model does not represent — same bounded consequence.
- N2 (lane head): for a `CandidateRef::Lane` head,
  `reference_weight` uses `pending.first()`, so a cancelled-but-not-yet-
  compacted lane head yields `None` and recompute returns with the old
  deadline/owner (dead fronts already dropped). This quirk is inherited
  verbatim from next's `rearm_reservations`; `promote_reservations` finds
  the first *live* lane job instead. Liveness delayed to the old expiry,
  never lost; worth a follow-up aligning the weight lookup, not a blocker.
- N3 (`owner == None` reachability): on next, persisted `owner == None` is
  not production-reachable (creation at :1779–1783 overwrites it
  immediately); the two `owner = None` tests use surgical state. The None
  branch is harmless defence-in-depth, but the load-bearing production case
  is dead-owner-after-grant, pinned naturally by
  `refund_releases_reservation_for_queued_head_immediately`.

### 3. Ported tests — byte-identical functions; depth-6 exclusion correct

- Function-level extraction from `5d5e61c3:.../scheduler.rs` vs HEAD:
  `bounded_safety_liveness_full_alphabet` (14222 chars), the wide randomized
  driver, all three refund reproducers, `retry_after_penalty_blocks_scope_until_expiry`
  and `refund_priority_trace_now_agrees_with_model` are byte-identical to
  pre-merge. The safety oracle's independent ledger, journal-selected
  targets, capacity/identity checks and liveness loop were not weakened.
- `BoundedOp::CompleteOldestGrantedNoRequest` (scheduler.rs:5893) is added;
  the next depth-6 *policy* enumeration alphabet (:5963–5968) still lists
  only the original four ops, and its replay arm returns early (:5936) —
  unreachable via enumeration, present for match exhaustiveness. The safety
  enumeration (:7346–7351) includes the new op. Correct split.
- One coverage note: HEAD's depth-6 policy driver is next's shorter version
  (grant-order comparison only); the branch's expanded depth-6 replay with
  embedded liveness invariants was not ported. That coverage is carried by
  the ported safety replay's Immediate-termination / no-lost-wakeup loop +
  eventual-grant drain and by the wide driver, so nothing is lost in
  aggregate — but the substitution should be understood, not assumed
  identical.
- `refund_priority_trace` passing: under the disable-recompute mutant this
  test still passes, i.e. its trace exercises next's live-owner
  `rearm_reservation_owner` path (owner cancelled → released, then live
  owner re-armed on refund), not the recompute. B3R-08's remainder on the
  canonical scheduler is therefore exactly the dead-owner case, now fixed;
  live-owner refund release and cancelled-owner release were already handled
  by next. The trace test's doc comment attributing agreement to "the
  recompute" is slightly inaccurate (documentation nit).

### 4. Registry dispositions — justified

- B3-D01 `verified-on-next`: justified. #781 (07f266db) literally ports the
  branch fix — `next_deadline` now considers every reservation deadline
  (scheduler.rs:2557–2565, `at <= now` ⇒ Immediate) — with its contract and
  natural-rearm regression tests present at HEAD; the ported wide/safety
  liveness oracles pass on top.
- B3-D02 `closed (next #780)`: justified. #780 (5499adaf/8621d768/71be2e5c)
  is the maintainer FIFO-preserving succession decision; HEAD pins
  `bounded_model_reservation_succession_preserves_fifo` ([0,1,2,3]) and the
  branch's `inverts_fifo` pin was deliberately not ported. Registry wording
  ("branch pin deliberately not ported") matches the tree.
- B3R-08 `fixed (review pending)`: consistent with finding 2/3 — residual
  fixed on the canonical scheduler, mutant-pinned. This review is that
  pending review. Lean boundary: the a4e18d05 commit and registry line do
  not restate it; per the established series disposition (B3D01/B3R08 fix
  reviews) reservation-deadline recompute sits outside the
  `OutboundScheduler` spec model. Acceptable as unchanged-boundary, but the
  boundary should be recorded for this change rather than inherited silently.

## Test runs

All runs with `TMPDIR=$PWD/target/tmp` in the audit worktree at HEAD
`a4e18d05`; tree otherwise untouched (mutant applied to scheduler.rs only
and restored byte-identical, sha256 `27bf26f3…ac260`).

- `cargo test -p teloxide-core --lib outbound::scheduler` — PASS:
  127 passed, 0 failed, 2 ignored (next alone was 120+2; +7 ported).
- `cargo test -p teloxide --lib dispatching` — PASS:
  58 passed, 0 failed, 1 ignored (includes the #781 cancelled-cycle guard
  test and the B5-D05/D06/D12 regression tests).
- Mutant (recompute call disabled): FAIL as designed — exactly
  `refund_releases_reservation_for_queued_head_immediately`,
  `refund_recomputes_ownerless_reservation_from_live_queue_head`,
  `refund_recomputes_ownerless_global_reservation_from_present_set`
  (124 passed, 3 failed); `refund_priority_trace_now_agrees_with_model`
  still passes (see finding 3). Restored byte-identical; post-restore
  `refund` filter: 4/4 ok.
- Exact-head CI: NOT RUN (no checks reported, as recorded in f323b794;
  pre-existing tracked gap, not introduced by these commits). Clippy not
  re-run in this review.
