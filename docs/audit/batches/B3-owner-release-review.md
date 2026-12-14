# B3 owner-release review — commit `e19d49a7`

Scope: `perf(outbound): O(1) reservation release on owner completion via
carried reservation_owner`. The O(R) `release_finished_owner_reservations`
scan is replaced by carrying `Job.reservation_owner` into
`InFlight.reservation_owner` at grant (`scheduler.rs:2009`) and calling the
existing guarded `release_reservation` from `complete()`
(`scheduler.rs:2068-2073`); the duplicate scan call in `cancel()` is dropped
because `remove_waiting` already releases via the carried field
(`scheduler.rs:929-938`).

All runs were executed in a detached clean worktree at `e19d49a7` (see Test
runs for why). Line numbers cite that tree.

## Verdict

**Reject** — blocking F1. The unlaned path is sound: field accuracy is
guarded, cancel equivalence holds, capacity/cross-window safety is preserved
by the admission re-check, and the full suite is green. But the new
`CandidateRef::Lane` reconstruction in `complete()` changes lane-owner
semantics in a perf-only commit: completing a lane job now deletes a
reservation whose owner reference (`Lane`) still represents the lane's live
successor, destroying successor protection and its refund wake. This reverses
the behaviour explicitly probe-verified as correct in the parent review
(B3R08 F5(b): successor grants before the queued head) and is confirmed by a
temporary probe below. F2 (mutant survives the committed test) must also be
fixed before re-review. The fix for F1 is small.

## Findings

### F1 (blocking) — Lane-owner release at `complete()` deletes the successor's reservation and its refund wake

`complete()` reconstructs the owner as `CandidateRef::Lane(lane)` for lane
jobs (`scheduler.rs:2069-2072`). `release_reservation` only checks
`reservation.owner == Some(owner)` (`scheduler.rs:885-888`); for a lane that
equality is about the lane *reference*, not the completing job. After the
blocked head is granted, the reservation stays in the map with
`owner = Lane(..)` and the successor head is the current representative of
that reference (grant does not clear the reservation; `rearm_reservations`
only repaces `until`). Deleting it on the predecessor's completion therefore
deletes the successor's hold.

The parent code did not do this: `release_finished_owner_reservations`
matched only `owner == Some(CandidateRef::Job(finished))`, which never matches
a `Lane` owner, so on a lane job's `NoRequest` completion the refund loop's
`rearm_reservation_owner` woke the current lane head (B3R08 F5(b)).

Probe-confirmed trace (temporary test, `BoundedOrderedStart(2)`, global
cap 4/60s, all at t0): `a` w2 granted → lane `j1` w3 blocks (owner=`Lane`,
residual 2) → `p` w2 parks → lane successor `j2` w3 enqueued → `a`
`NoRequest` refund → `grant_ready == [j1]` (j2 now blocked on the same
window, `p` parked, `until=t0+60`) → `complete(j1, NoRequest)` →
`grant_ready` on HEAD returns `[JobId(2)]` (`p`), expected `[JobId(3)]`
(`j2`). Mechanism: release (2068-2073) runs *before* the lane release and the
refund loop; it wakes `p` as a candidate, the lane-head push is suppressed by
`in_blocked_heap`, and the refund rearm (`scheduler.rs:2145-2150`) then finds
no reservation to wake `j2` from. `p` (w2) grants, consuming the refunded
capacity, so `j2` is delayed to its blocked deadline and beyond (t0+60
promotion finds residual 2 < 3; eventual grant at t0+120). No capacity
violation and no lost wakeup in the unbounded sense (`next_deadline` still
surfaces the blocked node), but this is a fairness/latency regression and a
silent ordering-semantics change in a perf commit, with no test or doc pinning
the new lane order. `OrderedStart` reaches the same shape (successor blocks
after `start()` while the predecessor is still in flight); `Serial` leaves
the successor heap-ordered against the woken queue (sequence-dependent).

Causality was verified with a mechanism mutant (skip the release when
`in_flight.lane.is_some()`): both probes pass, i.e. the lane release is
exactly what flips the order.

Suggested fix: do not `release_reservation` for a lane completion while the
lane still has a live pending/blocked successor — leave the reservation
owned by `Lane` for the successor/refund-rearm/expiry paths (the parent
behaviour), and only release when the lane is idle or gone; or rearm instead
of release for `Lane` owners. Add the probe trace (and a `Serial` variant) as
committed regression tests, and update the F5 note. Related stale-field
sub-case: `rearm_reference` for `Lane` refs does not clear the head job's
`reservation_owner` (`scheduler.rs:2301-2306`, unlike the `Job` branch at
2297), so a stale lane field plus the equality guard makes F1 easier to hit
after `set_limits`; clear/refresh it in the same fix.

### F2 (blocking for re-review) — The committed regression test does not pin the new release call (mutant survives)

Mutant: delete the `release_reservation(window, owner, now)` call in
`complete()` (locally, restored after). Expected per the commit's changed
test, `refund_releases_reservation_for_queued_head_immediately` should fail.
It **passes**: without the release, `b`'s `NoRequest` refund reaches
`rearm_reservation_owner(Chat)` with owner gone and the chat window set
removed as idle, so the set-missing branch pulls `until` to `now` and
`promote_reservations` grants the queued head `c` anyway. The changed
assertion (grant `[c]` instead of the old `next_deadline == Immediate`)
is satisfied by both paths, so the suite no longer detects removal of the
feature this commit exists to add.

The release call *is* load-bearing in other traces. Probe (temporary):
cap 3/60s, `a` w2 granted, heavy `h` w2 blocks as owner with empty queue,
`a` refunded, `h` granted (residual 1, reservation lingers with empty queue),
`complete(h, Success)`, new arrival `l` w1 → HEAD grants `[l]`; under the
full-removal mutant it grants `[]` (lingering reservation parks `l` until
expiry). Commit this trace (or equivalent) so the mutant dies.

### F3 (low, perf claim) — "O(1)" overstates the new path; one-head-per-tick pacing dropped for owner completion

`release_reservation` iterates the entire parked queue and pushes every
reference into the candidate heap (`scheduler.rs:890-899`): cost per
owner completion is O(queue log N), then the next `grant_ready` re-parks all
but the first-popped candidate. The commit removes the O(R) map scan (a real
win when R ≫ Q), but in the Q ≫ R succession chain each completion re-wakes
the whole queue — O(Q²) churn is possible where the old path cost O(R) scan +
front-only rearm and `promote_reservations` deliberately promoted exactly one
head per tick to keep the drain linear (`scheduler.rs:330-334`,
`docs/OUTBOUND_SCHEDULER.md:129-132`). No benchmark is included in the commit.
This is acceptable only as an explicitly noted trade-off, not as O(1).

### Checked OK (no finding)

- **Single ownership, `Job` refs.** `reservation_owner` is set only together
  with becoming reservation owner in the `Blocked` arm
  (`scheduler.rs:1698-1703`), cleared by `release_previous_reservation_if_changed`
  on window change (`1613-1632`, guarded clear at 1628-1630) before a new
  owner is assigned, and copied at grant (2009). Reblocking onto a *different*
  window therefore leaves the field accurate at grant: cleared for the old
  window, set only if the candidate actually becomes owner of the new one.
  Stale fields can still exist (expiry-steal by a later candidate while the
  old owner was parked/blocked), but for `Job` refs the owner-equality guard
  in `release_reservation` makes the completion-time call a safe no-op.
  `reservation_owner == None` → `complete()` skips release entirely: correct.
- **Cancel equivalence.** Dropping the scan from `cancel()` is sound for
  `Job` refs: the field is set exactly when `reservation.owner` becomes
  `Job(job)` and cleared only together with a release or a `set_limits`
  rebuild that drops the reservations, so `remove_waiting`'s carried-field
  release covers every case the old Job-only scan matched. (For `Lane` refs
  `remove_waiting` already released before this commit; unchanged here.)
- **Cross-window / FIFO semantics for unlaned owners.** Waking all queued
  jobs does not bypass a live owner of another window: `admission()` first
  checks *every* applicable window and returns `Reserved` for any active
  reservation the candidate does not own (`scheduler.rs:1876-1882`), and
  also re-checks penalties and capacity in all windows, so a woken queued
  job cannot grant ahead of a live cross-window owner or over capacity. The
  first-popped candidate that re-blocks re-establishes ownership in the same
  tick and the rest re-park. Within one effective priority the candidate
  heap preserves sequence FIFO; cross-priority reordering versus the parked
  queue front is policy-visible but consistent with normal arbitration
  (aging is recomputed at wake). The ordering risk is lane-specific (F1),
  not cross-window.
- **Refund ordering (unlaned).** Release-before-refund is harmless for
  unlaned owners: the woken head is already a candidate, the subsequent
  refund rearm for the removed window no-ops, and non-owner refunds still go
  through `rearm_reservation_owner` unchanged.

## Test runs

Environment: the main worktree (`/home/chechulin/Projects/teloxide-audit-wt`)
was concurrently modified by another session during this review (uncommitted
`scheduler.rs` test rewrites; a first suite run there showed transient
mid-edit failures and was discarded). All results below are from a detached
clean worktree at `e19d49a7`, `TMPDIR=<worktree>/target/tmp`, package
`teloxide-core`, removed after review.

- PASS — scheduler suite
  `cargo test -p teloxide-core --lib outbound::scheduler::`:
  116 passed, 0 failed, 2 ignored (matches the commit claim).
- PASS — bounded filter (`outbound::scheduler::tests::bounded_`, 7 tests
  including the exact depth-6 enumeration
  `bounded_model_enumerates_depth6_traces` and
  `bounded_safety_liveness_full_alphabet`): 7 passed.
- PASS — `cargo clippy -p teloxide-core --all-targets -- -D warnings`: exit 0,
  no warnings.
- FAIL as expected under mutant is **not** obtained — mutant survives:
  release call deleted in `complete()` → committed
  `refund_releases_reservation_for_queued_head_immediately` still PASS
  (F2). Mutant fully restored.
- PASS on HEAD / FAIL under mutant — temporary probe
  `probe_success_complete_releases_empty_reservation` (F2 trace): PASS on
  HEAD; with the release call deleted, FAIL (`[]` vs `[l]`).
- FAIL on HEAD / PASS under lane-skip mutant — temporary probe
  `probe_lane_successor_bounded_blocked_on_prior_complete` (F1 trace):
  HEAD grants `[JobId(2)]` (parked `p`), expected `[JobId(3)]` (successor
  `j2`); skipping the release for lane jobs restores `[j2]`.
- Restore check: all mutants/probes were local-only in the detached worktree
  and reverted with `git checkout`; `scheduler.rs` sha256
  `e812f788114d88af0b723b682b18908be30761bbca672c05adc2aacd6f870efe` verified
  identical before/after, tree clean. No other files were edited besides this
  review document.
- NOT RUN — Lean formal gate (no Lean change in this commit; boundary
  unchanged), workspace-wide tests/clippy (package-scoped per task),
  benchmarks (none in commit; see F3).

**Final: reject**
