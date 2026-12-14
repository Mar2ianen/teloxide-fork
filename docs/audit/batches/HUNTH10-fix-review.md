# HUNTH10 fix review — independent adversarial review of `bfc6ce20`

Scope: commit `bfc6ce20d115a3dd5e884ed5fc84818abfff2273` ("fix(outbound):
hunt H10 — clear expired reservation backlink; guard lane grant
transfer") in `crates/teloxide-core/src/outbound/scheduler.rs`, against
`docs/audit/batches/HUNT-scheduler-ownership.md` (H1–H9) and the
`HUNT-H10` row in `docs/audit/defects.md`. Worktree HEAD verified as
`bfc6ce20`; `scheduler.rs` clean before mutants
(sha256 `0653ff0ca0da075c9ec7a2c93dae13d0daaa985ae2bd980c5f9511768ba39b7f`).
Production diff under review: promote-clear in `promote_reservations`
plus the `fwd_matches` guard in `grant`, plus three tests (changed pin
`lane_owner_backlink_skips_cancelled_successor`, new pins
`expired_reservation_promotion_clears_lane_successor_backlink` and
`grant_transfer_skips_successor_when_forward_reservation_gone`, and the
`randomized_ownership_invariants_wide_alphabet` driver).

## Verdict

accept-with-notes

The two production changes are correct on every reachable trace
constructed during this review, the changed pin is not weakened, the
driver's tracking assumptions hold up, and both mandated mutants are
killed (details below). The notes are coverage caveats, not defects in
the fix: the grant guard is defense-in-depth that the randomized
driver cannot kill by itself, and the driver omits `start()` and a few
alphabet corners. No production code was modified by this review
(mutants applied and restored byte-identical; see Test runs).

## Findings

### F1 (core, correct) — promote-clear targets exactly the expired window's live owner carrier

`scheduler.rs:1549-1600` (`promote_reservations`): `expired_owner` is
captured from `reservation.owner` inside the same `get_mut` block that
drains dead queue fronts, so it is the owner as of the drop decision.
When `remove == true` (queue empty after draining dead fronts — by
construction no head is promoted from this window), the FWD entry is
removed and the carrier is resolved as `Job(id)` directly, or for
`Lane(lane)` as the first LIVE pending job (same `find_map` shape used
at `:1406-1432`, `:1604-1609`, `:1865-1873`). The clear is gated on
`job.reservation_owner.as_ref() == Some(&window)` (`:1596`): a carrier
whose backlink points at a *different* window is untouched, a dead
`Job` owner resolves to `jobs.get_mut == None` (no-op), and a lane
whose first-live job carries another window does not lose it. That
equality gate is what makes the fix safe (see F2).

Carrier == first-live is an invariant of all assignment sites, not an
assumption introduced here: the Blocked arm (`:1858`) sets the backlink
on the popped candidate (a live lane head by `pop_candidate`'s
draining), the refund recompute (`:1436`) sets it on the first-live
head, and grant-time transfer (`:2236-2244`) lands it on the first-live
successor. The head can only change via death (cancel/supersede →
`remove_waiting` → `release_reservation` removes the FWD entry, so
there is nothing left to clear) or via grant (→ transfer, see F3).
Theoretical residual (unreachable under current assignment sites): a
non-head job carrying a stale backlink to the expired window while the
head carries a different one would not be cleared, because only the
first-live job is consulted. No assignment site creates a non-head
carrier, so this is not a counter-example to the fix.

### F2 (core, correct) — several expired windows in one promote loop: order-independent

`expired` is a snapshot `Vec<WindowRef>` collected from HashMap
iteration (`:1541-1546`); iteration order is unspecified. Processing
is safe in any order, including when `owner_job` for window W1 is the
head promoted from another expired window W2 in the same loop:

- Each iteration touches only its own window's reservation and queue;
  no grants or transfers happen inside the loop (`grant_ready` calls
  `promote_reservations` before the pop loop, `:1821` vs `:1825`), so
  clearing a backlink cannot race a transfer.
- Promoted heads are only pushed as candidates (`push_reference`,
  `:1614`) and recorded in the `promoted` tuple; neither
  `push_job_candidate` nor `push_lane_head_candidate` reads
  `reservation_owner` (the lane push only drains *dead* pending
  fronts, `:1186-1192`, which cannot change the first-live carrier).
- If the same job is the resolved carrier for two expired windows
  (e.g. a lane named owner of both), the `:1596` equality gate means
  exactly the window named by its single backlink is cleared and the
  other iteration is a no-op — order-independent by construction.
- A promoted head whose backlink was just cleared still pops later in
  the same `grant_ready`: admission keys off the FWD entry
  (`reservation_owner_is`, `:2193-2198`), not the backlink; if it
  re-blocks, the Blocked arm reassigns/restores the backlink
  (`:1853-1896`); if it passes, the struct is discarded. `was_promoted`
  matching in the Reserved arm uses the captured tuple, unaffected.

### F3 (core, correct) — grant-transfer guard: FWD must exist and name this lane; successor is first-live after `pop_first`, including Bounded

`grant()` (`:2229-2247`): transfer runs only if
`reservations[owned_window].owner == Some(Lane(lane))`. This correctly
suppresses transfer when the FWD entry is gone (promotion already
dropped it and cleared the granted head's backlink, so the block is
not even entered) and when the FWD entry now names someone else
(stolen/displaced owner — the successor must not inherit a link to a
window owned by another candidate). The guard deliberately does not
check `until > now`: an expired-but-retained reservation (non-empty
queue) still legitimately owns the transfer, and `rearm_reservations`
after the grant re-paces `until` (owner untouched); a lingering
expired FWD is reclaimed and cleared at the next promotion. The
strict driver invariant I1 BACK->FWD checks owner equality, not
expiry, consistent with this.

Successor resolution happens after `pop_first()` of the granted head
(`:2206`), via first-live `find_map` over the remaining pending
(`:2236-2239`), so dead B is skipped for live C exactly as the
original H1 fix intended; `successor != candidate.job` is a harmless
belt (the granted job is no longer pending). Bounded lanes
(`BoundedOrderedStart`, lane 9 in the driver): transfer precedes the
tail `has_capacity` push (`:2277-2286`), so when capacity remains the
successor is pushed as candidate in the same pass already carrying
the backlink and can chain-grant (transferring onward, guard
re-checked); when at capacity the successor sits pending with the
backlink, cancel of it releases the hold via the `Lane` construction
in `remove_waiting` (`:965-973`), and a later completion pushes it as
head. This matches the Ordered behaviour and is exercised by the
driver's lane-9 traces (the mutant-A driver failure history includes
lane-9 jobs).

Caveat (non-blocking): in driver-reachable traces the guard is
masked by the promote-clear — `grant_ready` always promotes before
granting, so a granted head with a missing FWD entry has already had
its backlink cleared and the transfer block is not entered. That is
why mutant B (below) survives the driver and is killed only by the
white-box pin. The guard is still worthwhile defense-in-depth: it is
the only thing standing between a stale backlink (e.g. manufactured
by the pre-existing `set_limits` gap in F5) and a successor inheriting
a dangling link, and it costs nothing when FWD matches. The commit
message's "both mutants killed" is accurate only with the pins
attributed correctly: driver kills mutant A; the white-box pin kills
mutant B.

### F4 (correct, not weakened) — changed pin `lane_owner_backlink_skips_cancelled_successor`

The pin now grants A via a `NoRequest` refund of X at `t0` while the
reservation is active, instead of at expiry `t0+61`. Semantics are
preserved and arguably strengthened:

- The expiry-time grant it replaced would now (correctly) *not*
  transfer: `grant_ready` runs `promote_blocked` then
  `promote_reservations`, which drops the empty-queue Global entry
  and clears A's backlink before A pops and passes; `grant()` then
  finds `reservation_owner == None` and transfers nothing. Asserting
  C's backlink on that trace would be asserting the old buggy
  behaviour, so migrating the trace is mandatory, not a weakening.
- The refund path exercises the identical transfer code (first-live
  `find_map` skipping dead B) with the guard satisfied, and the pin
  now additionally asserts the reservation is still live at transfer
  time (`reservations[&window].owner == Lane(7)`, `:7229-7233`)
  before asserting C carries the backlink and that cancelling C
  really removes the reservation (`:7238-7243`). The final
  release-on-cancel assertion is unchanged from the original pin.
- Coverage partition is complete: expiry-grant-no-transfer is pinned
  by `expired_reservation_promotion_clears_lane_successor_backlink`
  (which also asserts the intermediate transfer landed, so it cannot
  pass vacuously) and by the white-box guard pin; if the transfer
  code were deleted outright, `lane_owner_backlink_skips_cancelled_successor`
  would fail on C's backlink assert.

### F5 (notes) — driver blind spots and pre-existing residuals (none introduced by this commit)

`randomized_ownership_invariants_wide_alphabet` (`:7658-7896`) was
audited for false tracking assumptions; none that invalidate results
were found, but the following bounds its evidentiary reach:

1. **No `start()` calls.** OrderedStart successors can only grant
   after the predecessor *completes* in the driver, whereas the
   production actor calls `scheduler.start()` after grant
   (`actor.rs:1141`), releasing the lane while the predecessor is
   still in flight. The "successor grants/blocks while predecessor
   in-flight" interleaving is therefore absent for Ordered lanes.
   Bounded lanes are unaffected (`start()` is Ordered-only), and the
   transfer code path is identical, so this is a trace restriction,
   not a soundness hole — but the driver does not cover that
   interleaving.
2. **Invariants checked only at grant-loop settle.** `check()` runs
   after the actor-shaped grant loop (`:7870-7890`), not between
   `grant_ready` ticks inside the loop. A transient violation
   created and repaired within one loop (e.g. cleared by the next
   tick's promotion) would be masked. Quiescent-state invariants are
   the meaningful contract and the deterministic pins cover the
   expiry mechanism, hence note-grade.
3. **Alphabet corners absent:** Serial lanes, class windows
   (`ClassGlobal`/`ClassChat` — promote-clear is window-generic and
   only Global/Chat plain windows are pinned), delayed
   (`not_before`) jobs, Resource scopes, priorities other than
   NORMAL/CRITICAL. Acceptable for H10; the fix code is
   `WindowRef`-generic.
4. **One-directional I2 and lane-tolerant I1.** I2 asserts
   `parked_in → queue membership` but not the converse for `Job`
   refs. I1 BACK->FWD for a laned job accepts `Lane(lane)` from any
   carrier in that lane, so a hypothetical double-carrier (head +
   stale non-head both pointing at the window) would pass BACK->FWD;
   FWD->BACK would still catch a missing head carrier. No site
   creates a double carrier (F1), so this is a theoretical masking.
   I4 (`dead Job entries ≤ stale`) can be masked by lane stale
   increments from the H5 fix in the same reservation; direction is
   still conservative for compaction safety.
5. **Pre-existing `set_limits` gap the driver cannot reach (not
   H10).** `rearm_blocked_and_parked` clears backlinks only for
   blocked/queued references (`:2522-2570`). A refund-recompute
   successor-owner is pushed as a *candidate* with a backlink and no
   queue/blocked entry (`:1406-1440`); a `set_limits` interleaved
   before the next `grant_ready` would drop all reservations and
   leave that backlink dangling. The driver cannot interleave this
   because its grant loop drains candidates after every op (and the
   production actor serializes scheduler ops similarly). The H10
   grant guard mitigates the consequence (no transfer to successor
   in that state). Recorded as a residual for a future hunt, not a
   defect of this commit.

Tracking assumptions audited and found sound:

- **Supersede (lane and non-lane):** `outcome.superseded` is removed
  from `pending_ids` and the replacement pushed (`:7817-7820`). The
  superseded job is by construction pending (coalesce lookup requires
  `jobs.contains && !in_flight`, `:686`), never in-flight, so
  `in_flight` tracking is unaffected; lane replacement inherits lane
  order (`:727-730`) and the driver tracks only the new id.
- **Enqueue `Err` branches do not break tracking:** weight pre-check
  (`:655-669`) and the coalesce weight-mismatch check (`:687-689`,
  reachable in the driver: weights 1–2 × `user_key` 0–2) both return
  before any mutation (the mismatch return precedes
  `remove_waiting` at `:698`); `QueueFull` is unreachable with
  `queue_capacity = usize::MAX`. On `Err` the driver pushes nothing
  (`:7826`), matching production. Even a hypothetical post-supersede
  `Err` would be benign for tracking (cancel/complete of a dead id
  are no-ops and the id is never in `in_flight`).
- **`set_limits` rejection preserves `limits_b_active`:** correct —
  all validation (`:2455-2486`) precedes any mutation (`:2488+`), so
  a rejected toggle leaves effective limits unchanged and the driver
  flag (flipped only on `Ok`, `:7856-7860`) stays truthful. Both
  polarities are exercised; limits-B (cap 1) is frequently rejected
  with weight-2 pending (`PendingWeightExceedsWindow`, visible in
  mutant-A failure history) and retried later, limits-A (cap 2)
  always fits the driver's weights 1–2.
- **Grants/completes/cancels:** grants move ids pending→in-flight
  exactly once (`:7874-7876`); completes (all four kinds) and cancels
  remove from the corresponding tracking vec before calling in;
  `RetryAfter` is terminal for the scheduler job, matching the
  driver's drop. Guard fall-throughs (complete with empty in-flight,
  cancel with empty pending, enqueue at the 48 cap) degrade to
  `advance`, which is modelled honestly. `immediate_terminates`
  (32-tick bound) found no false assumption in 6 seeds × 300 steps;
  each Immediate tick passes through promotion, which makes progress
  or settles.

### F6 (correct) — other FWD-removal sites do not reintroduce the H10 dangle

Enumerated all `reservations.remove` sites: `release_reservation`
(`:907`, carrier is dying or explicitly cleared by the
window-change caller `:1777-1781`), refund recompute (`:1380` —
removes only when `owner_gone` and queue drained empty; a dead `Job`
owner has no live carrier and a dead `Lane` owner has no live pending
job, so there is no backlink to clear), promotion (this fix), and
wholesale `set_limits` rearm (clears blocked/queued carriers; the
candidate-state exception is F5.5, pre-existing). The H10 fix needed
no changes at those sites.

## Test runs

All cargo invocations prefixed with `TMPDIR=$PWD/target/tmp` in the
worktree `/home/chechulin/Projects/teloxide-audit-wt` at HEAD
`bfc6ce20`. Mutants were applied with this reviewer's own edits
(read-before-write), backed up to `target/tmp/scheduler.rs.bfc6ce20.bak`
(sha256 `0653ff0c…39b7f`, identical to HEAD file), and restored from
that backup after each mutant with sha256 re-verification.

| Run | Command / scope | Outcome |
|---|---|---|
| Baseline suite | `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 138 passed, 0 failed, 2 ignored |
| Mutant A (promote-clear removed: clear block replaced by `let _ = owner_job;`) | `expired_reservation_promotion_clears_lane_successor_backlink` | FAIL as required — panicked `:7279` "expired FWD entry must not leave a dangling successor backlink" |
| Mutant A | `randomized_ownership_invariants_wide_alphabet` | FAIL as required — I1 BACK->FWD violated for `JobId(24)` at `Global`, seed 42 step 67 (history in panic) |
| Mutant A (control) | `grant_transfer_skips_successor_when_forward_reservation_gone`, `lane_owner_backlink_skips_cancelled_successor` | PASS (expected: different mechanisms unaffected) |
| Restore A | `cp` backup → sha256 `0653ff0c…39b7f`, `git diff` empty | OK |
| Mutant B (`fwd_matches = true`, guard removed) | `grant_transfer_skips_successor_when_forward_reservation_gone` | FAIL as required — panicked `:7327` "transfer must not resurrect a dangling backlink without a FWD entry" |
| Mutant B (control) | `expired_reservation_promotion_clears_lane_successor_backlink`, `lane_owner_backlink_skips_cancelled_successor` | PASS |
| Mutant B (honest negative) | `randomized_ownership_invariants_wide_alphabet` | PASS — driver does **not** kill mutant B (promote-clear masks the guard in all driver traces; see F3) |
| Restore B | `cp` backup → sha256 `0653ff0c…39b7f`, `git diff` empty | OK |
| Post-restore suite | `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 138 passed, 0 failed, 2 ignored |
| Clippy | `cargo clippy -p teloxide-core --lib --all-features -- -D warnings` | PASS — clean (`Finished`, no warnings) |

Final worktree state: `git diff` empty for `scheduler.rs` (and all
tracked files); the only untracked entry is the pre-existing
`scripts/audit_inventory.py`, untouched by this review. This review
file is the sole artifact; nothing was committed.
