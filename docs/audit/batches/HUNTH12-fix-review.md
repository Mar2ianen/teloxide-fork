# HUNTH12 fix review — independent adversarial review of `9daf60bc`

Scope: commit `9daf60bcbc39490d108a655ed3eaadfe8c831d2` ("fix(outbound):
hunt H12 — lane-head carrier restore on lane-key reuse; expanded driver
alphabet") in `crates/teloxide-core/src/outbound/scheduler.rs`, against
the `HUNT-H12` row in `docs/audit/defects.md`, the residual F5 gaps in
`docs/audit/batches/HUNTH10-fix-review.md`, and the H10/H11 pins. Worktree
HEAD verified as `9daf60bc`; `scheduler.rs` clean before mutants
(sha256 `bc944ae6d17b65d30b62084365efa1dfd69d9936e37452cf7e85f7a1c78045b7`).
Production diff under review: `restore_lane_head_carrier` plus its two
call sites, the `rearm_blocked_and_parked` take-before-rearm reorder, one
deterministic lane-reuse pin, and the expanded randomized driver.

## Verdict

accept-with-notes

The restore covers every reachable path by which a lane head can become
the carrier of a lane-owned reservation without a backlink, the rearm
reorder is correct and is exactly what the `set_limits` pin needs, and
both mutants constructed for this review are killed (the required
owned-window mutant by the pin and by the driver at seed 7; an additional
reorder mutant by the deterministic pin alone). The notes are coverage
caveats, not defects in the fix: the deterministic pin covers only the
delayed OrderedStart reuse shape, the driver still lacks Resource scopes
and non-NORMAL/CRITICAL priorities, and its invariants are still checked
only at grant-loop settle. No production code was modified by this review
(mutants applied and restored byte-identical; see Test runs).

## Findings

### F1 (core, correct) — all head-becomes-carrier paths are covered by the two call sites

`restore_lane_head_carrier` (`scheduler.rs:1187-1203`) resolves the first
*LIVE* pending job (`find_map` over the ordered pending set, skipping
dead fronts) and, only if that head has no backlink, scans the
reservations map for an entry whose owner is `Lane(lane)`. Two call sites
exist, and together they cover every path:

1. **Lane-head resolution** — inside `push_lane_head_candidate`
   (`:1246`), after dead-front draining and before the
   `delayed || already_queued` early return. This covers the delayed
   head (restore runs even though no candidate is pushed), the
   already-queued head, and every non-enqueue caller of
   `push_lane_head_candidate`: `promote_delayed` (`:1334`),
   `rearm_reservation_owner` (`:1376`, clears `in_blocked_heap` first),
   `promote_blocked` (`:1556`, same), `push_reference` from
   `promote_reservations` (`:1647`) and `release_reservation`
   (`:921`), the `pop_candidate` rekey path (`:2086`), the defensive
   `push_candidate` (`:2100`), the Bounded grant tail (`:2317`),
   `start()` (`:2342`), `complete()` (`:2384`), and
   `rearm_reference` (`:2612`, reservations already taken — see F3).
2. **After lane enqueue** — unconditionally in the lane arm of
   `enqueue_with_lane_mode_and_correlation` (`:769-774`), after the
   `push_lane_head_candidate` call. `push_lane_head_candidate` returns
   before its internal restore in exactly two states, and this call
   covers both:
   - **at capacity** (`!has_capacity()`, `:1208`): a Bounded lane at its
     permit bound, and a Serial/OrderedStart lane whose predecessor is
     still in flight (`has_capacity` is `in_flight_count == 0` for
     those modes, `types.rs:191-195`). The newly exposed successor
     behind the in-flight predecessor becomes the carrier here; when a
     later completion frees the lane, the internal restore on the
     `complete()` → `push_lane_head_candidate` path finds the backlink
     already set and skips.
   - **in the blocked heap** (`in_blocked_heap`, `:1211`): the lane is
     already represented by a blocked node; the post-enqueue restore
     still installs the current head (which may be a successor exposed
     by a cancelled blocked head's wake node) as carrier and skips dead
     pending fronts via `find_map` even though `push_lane_head_candidate`
     did not drain them.

   The restore is unconditional for lane enqueues (not gated on the new
   job being head): it always resolves the current first-live head, so
   enqueues behind a live head are harmless no-ops (the head already
   carries the backlink, or no reservation names the lane).

Paths by which a job becomes first-live head without an enqueue were
enumerated adversarially; none creates an uncovered carrier-less head:

- **Grant of the predecessor** transfers the backlink at grant time
  (`:2254-2281`, H10-guarded), before any successor push.
- **Cancel/supersede of the predecessor**: if the predecessor was the
  carrier, `remove_waiting` releases the FWD entry
  (`:970-978`, owner constructed as `Lane(lane)`), so the successor
  correctly has no backlink and no FWD entry exists. If the predecessor
  was not the carrier, the lane owned no reservation (only a head can
  be a carrier — every assignment site targets the popped candidate,
  the first-live head, or the granted head's first-live successor; a
  non-head pending job is never assigned a backlink, and enqueues only
  append behind the head). Supersede replacements go through the
  enqueue lane arm anyway.
- **Lane reuse after drain/removal** (the H12 shape): the lane state is
  removed when idle (`complete()` `:2385-2386`, `start()` `:2344`,
  `push_lane_head_candidate` `:1241-1243`) while the FWD entry persists
  until expiry. The next enqueue recreates the state and the
  post-enqueue restore installs the new head — delayed or not. The
  Serial case is identical: production `enqueue()` forces
  `OutboundLaneMode::Serial` (`:590`), a fresh Serial lane has capacity,
  and behind an in-flight predecessor the post-enqueue call covers it.
- **`promote_aging` pushes lane candidates directly** (`:1158-1162`)
  without going through `push_lane_head_candidate`, but there the head
  is unchanged since the aging event was scheduled at push time (push
  already restored), and `pop_candidate` resolves the same head; every
  backlink-clearing site pairs the clear with FWD removal/change
  (promotion `:1610-1633`, `release_previous_reservation_if_changed`
  `:1796-1815`, displaced owner `:1896-1917`, wholesale rearm
  `:2561-2563`), so no carrier-less head can appear between push and pop.

Minor non-blocking observation: when the head has no backlink (the
common non-owner case) the restore scans the whole reservations map, and
a lane enqueue with no owned window scans twice (push-internal, then
post-enqueue). The map holds only windows with active holds, so the cost
is bounded by live reservation count; not a defect.

### F2 (core, correct) — the `is_none` guard: a head carrying a *different* window while FWD names this lane is unreachable

The guard (`:1192`) skips the restore when the head already carries any
backlink. The question is whether the state
`reservations[W1].owner == Lane(lane)` together with
`head.reservation_owner == Some(W2)`, `W2 != W1`, can arise — it would
fail the driver's FWD->BACK invariant (`:7863-7869`). It cannot be first
created, by enumeration of all FWD-owner assignment sites (grep-verified:
only `:1439` and `:1889`, plus `or_insert_with(owner: None)`):

- **Blocked arm** (`:1886-1892`): assigns `owner = Some(reference)` and
  the candidate's backlink to the same window, and is preceded by
  `release_previous_reservation_if_changed` (`:1879`), which releases
  the candidate's previous FWD entry and clears its backlink first. A
  head therefore never carries W2 into a W1 ownership assignment.
- **Refund recompute** (`:1439-1470`): assigns the lane as owner of W1
  and unconditionally sets the first-live head's backlink to W1. The
  lane reached the queue front of W1 by being parked there, which
  requires it popped as a candidate with a Reserved verdict; a lane
  that is blocked as owner of W2 is in the blocked heap, cannot be in
  a candidate queue (its promotion push early-returns on
  `in_blocked_heap`), and a parked lane cannot become a blocked owner
  without first being popped from the queue. The dual
  blocked-owner-and-queued state needed for the overwrite to strand W2
  is unreachable.
- **Grant transfer** (`:2266-2276`): installs the successor's backlink
  only while FWD names the lane, and the successor (non-head until that
  moment) carries no other backlink.
- **Restore itself**: only fills a missing backlink.

Symmetrically, a lane owning two windows at once (which would make the
restore's HashMap `find_map` pick arbitrary) is unreachable: ownership
changes for a candidate go through `release_previous...`, and the lane
has at most one candidate/head at any time. If the guard state were
manufactured white-box, skipping is still the right behaviour: stealing
the backlink would break W2's FWD->BACK instead, whereas skipping fails
loudly at W1 in the driver. The guard is defense-in-depth, correctly
scoped, and matches the commit message ("missing-backlink only").

### F3 (correct) — rearm reorder does not break the queued loop or Job refs; the pin passes for the right reason

`rearm_blocked_and_parked` (`:2555-2580`) now takes `reservations`
before rearming blocked references (`:2568`), then iterates the *taken*
map's queues after the blocked loop (`:2575-2579`).

- **Queued loop unchanged**: the taken map's content and iteration are
  identical to before; previously the take already happened before the
  queued loop, so during queued rearm `self.reservations` was already
  empty. The only behavioural change is during the *blocked* loop,
  where `self.reservations` is now empty instead of the doomed map.
- **Job refs unchanged**: `rearm_reference(Job)` clears the job's flags
  and backlink and calls `push_job_candidate`, which never reads the
  reservations map. Lane refs call `push_lane_head_candidate`, whose
  new internal restore must not resurrect backlinks from FWD entries
  being dropped wholesale — with the map taken, the restore's scan
  finds nothing. This also protects `set_class_limits`, which calls the
  same rearm (`:2680`) and likewise drops all reservations.
- **Pin is non-vacuous**: `set_limits_clears_lane_head_reservation_owner_backlink`
  (`:7589-7624`) asserts the lane head's backlink is `Some(Global)`
  before `set_limits` and `None` after. The wholesale clear
  (`:2561-2563`) alone would not suffice under H12, because
  `rearm_reference(Lane)` clears the head (`:2604-2607`) and then
  `push_lane_head_candidate` would resurrect it from the still-present
  doomed map. Verified by mutant (Test runs): reverting the take to
  after the blocked loop makes the pin fail with
  `left: Some(Global), right: None`.

Honest negative from that mutant: the randomized driver *passes* under
the reorder mutant, because the resurrected backlink is repaired inside
the same step's grant loop (candidate pops, grants or re-blocks via an
arm that releases the old window) before `check()` runs at settle. This
is the pre-existing quiescent-check caveat (H10 review F5.2), not a
defect of the committed order, which prevents resurrection outright.

### F4 (correct, with residuals) — expanded driver tracking assumptions hold

Audited `randomized_ownership_invariants_wide_alphabet` (`:7791-8058`)
for false tracking assumptions; none that invalidate results were found:

- **`start()` tracking**: the driver picks `in_flight[idx]` without
  removing it (`:8005`) and may repeat `start()` on the same job.
  Scheduler `start()` is idempotent: it releases only when
  `lane.in_flight == Some(job)` (`:2330`); after the first call the lane
  is free or holds a different (successor) job, so repeats no-op.
  Serial/Bounded/unlaned jobs no-op on the mode check, and the actor
  permit layer is likewise idempotent (`actor.rs:878-887`). Completes
  remove the driver entry before calling in (`:7984`), so `start()`
  never targets a completed job in the driver; even if it did, the
  scheduler-side `in_flight` lookup (`:2326`) makes it a no-op. The
  predecessor-in-flight/successor-grants interleaving (H10 F5.1) is now
  exercised for OrderedStart lanes.
- **Serial lane mapping**: lane 11 → `Serial` (`:7944-7945`), lane 7 →
  OrderedStart, lane 9 → Bounded(2), deterministically by key, so the
  `debug_assert_eq!` mode-consistency check in `insert_lane_pending`
  (`:1290`) can never trip on a re-created lane state.
- **Class-3 windows**: `new_with_class_limits` with cap-2/10 s
  global+chat class windows for class 3 (`:7887-7895`); driver weights
  are 1–2, which always fit cap 2 — both the enqueue pre-check (which
  includes class limits, `:655-669`) and the `set_limits` validation
  (which passes `&[]` for class limits, `:2505-2508`, and never touches
  `class_limits` or the class window debit sets) therefore keep the
  `limits_b_active` flag truthful, while class reservations/blocks are
  still exercised through admission.
- **Delayed `not_before` in all three enqueue paths**: lane
  (`enqueue_with_lane_mode`, `:7954`), unlaned ReplacePending and
  unlaned Fifo via `enqueue()` (`:7956-7964`), which forwards
  `not_before` (`:593`). Delayed lane heads restore at enqueue (F1) and
  promote through `push_lane_head_candidate`; delayed unlaned jobs sit
  only in the delayed heap until promotion.
- **Supersede of a delayed lane job**: the coalesce key includes the
  lane (`:671-679`); eligibility requires the old job live and not in
  the scheduler in-flight map (`:686`), which a delayed pending job
  satisfies and a granted job never does. The driver removes the
  superseded id from `pending_ids` and pushes the replacement
  (`:7968-7971`); scheduler-side, `remove_waiting(old)` runs before the
  replacement is inserted (releasing the carrier FWD if the delayed
  head carried one), the replacement inherits the lane order
  (`:697`, `:727-730`), its lazy dead pending entry is skipped by the
  restore's first-live resolution, and both pre-mutation `Err` branches
  (weight pre-check, coalesce weight mismatch `:687-689`) leave driver
  tracking untouched because the driver pushes nothing on `Err`.
- **Cancel of a delayed job**: delayed jobs are in `pending_ids` from
  enqueue; `cancel()` → `remove_waiting` accounts the stale delayed
  entry lazily (skipped at promotion, `:1326-1329`), and a delayed
  carrier cancels through the `Lane(lane)` owner construction
  (`:970-978`), releasing the hold.
- **Op-range redistribution**: enqueue 40 / complete 15 / start 10 /
  cancel 15 / set_limits 5 / advance 15 (was 45/15/—/15/5/20). Guard
  fall-throughs (empty `in_flight`/`pending_ids`) degrade honestly to
  the advance arm; the `immediate_terminates` bound still held in all
  seeds.

Residuals (note-grade, none introduced by this commit): invariants are
checked only after the grant-loop settles, so violations created and
repaired within one step are masked (counterexample: the reorder mutant
in F3); Resource scopes and priorities other than NORMAL/CRITICAL are
still absent (the restore is window/scope-generic, so the risk is
coverage, not a known gap); and the deterministic pin covers only the
delayed OrderedStart reuse shape — the at-capacity, in-blocked-heap and
Serial variants are covered by construction (the unconditional
post-enqueue call, F1) and by the driver alphabet, but have no
deterministic pins.

### F5 (correct) — no other FWD-removal site reintroduces divergence under the restore

All `reservations.remove` sites pair with backlink clearing or release:
`release_reservation` (carrier dying/cleared by caller), refund
recompute (owner-gone with no live carrier to clear), promotion expiry
(H10 clear), and wholesale rearm (H11 clear + H12 take-first). The
restore only ever installs a backlink naming a live FWD entry owned by
the same lane, so it cannot resurrect a dangling link anywhere else;
the one place a wholesale drop coexists with lane pushes (rearm) is
exactly the reordered site.

## Test runs

All cargo invocations prefixed with `TMPDIR=$PWD/target/tmp` in the
worktree `/home/chechulin/Projects/teloxide-audit-wt` at HEAD
`9daf60bc`. Mutants were applied with this reviewer's own edits
(read-before-write), backed up to
`target/tmp/scheduler.rs.9daf60bc.bak` (sha256
`bc944ae6…45b7`, identical to the HEAD file), and restored from that
backup after each mutant with sha256 re-verification.

| Run | Command / scope | Outcome |
|---|---|---|
| Baseline suite | `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 140 passed, 0 failed, 2 ignored |
| Mutant A (restore neutralized: owned-window predicate `&& false`) | `lane_key_reuse_restores_reservation_carrier_backlink` | FAIL as required — panicked `:7461` "new lane head must carry the FWD reservation backlink", `left: None, right: Some(Global)` |
| Mutant A | `randomized_ownership_invariants_wide_alphabet` | FAIL as required — I1 FWD->BACK violated for lane 9 head `JobId(11)` at `Global`, seed 7 step 21 (delayed class-3 lane-9 enqueue reusing the lane key; full history in panic) |
| Mutant A (control, same full-suite run) | remaining 138 scheduler tests incl. `set_limits_clears_lane_head_reservation_owner_backlink` | PASS — mutant kills exactly the two targeted tests |
| Restore A | `cp` backup → sha256 `bc944ae6…45b7`, `git diff` empty | OK |
| Mutant B (reviewer's extra: reservations take moved back after the blocked loop) | `set_limits_clears_lane_head_reservation_owner_backlink` | FAIL as required — panicked `:7620` "lane head backlink must be cleared by limit rearm", `left: Some(Global), right: None` (restore resurrects from doomed map) |
| Mutant B (honest negative) | `randomized_ownership_invariants_wide_alphabet`, `set_limits_clears_recompute_candidate_owner_backlink` | PASS — driver does not kill mutant B (resurrection repaired inside the same step's grant loop before the settle-time `check()`; see F3/F4) |
| Restore B | `cp` backup → sha256 `bc944ae6…45b7`, `git diff` empty | OK |
| Post-restore suite | `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 140 passed, 0 failed, 2 ignored |
| Clippy | `cargo clippy -p teloxide-core --lib --all-features -- -D warnings` | PASS — clean (`Finished`, no warnings) |

Final worktree state: `git diff` empty for `scheduler.rs` (and all
tracked files); the only untracked entries are the pre-existing
`scripts/audit_inventory.py` and this review file. Nothing was
committed.
