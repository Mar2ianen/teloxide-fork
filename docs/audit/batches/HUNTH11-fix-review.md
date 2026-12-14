# HUNTH11 fix review — independent adversarial review of `01f9ff66`

Scope: commit `01f9ff66240ec868ddbc260db81459acbd8f0811` ("fix(outbound):
hunt H11 — set_limits clears recompute candidate-owner backlink") in
`crates/teloxide-core/src/outbound/scheduler.rs`, against the residual
recorded in `docs/audit/batches/HUNTH10-fix-review.md` §F5.5 and the
`HUNT-H11` row in `docs/audit/defects.md`. Worktree HEAD verified as
`01f9ff66`; `scheduler.rs` clean before the mutant (sha256
`70ad826dd2e21f60c92cd61fc102f0ac99209d35dd3d7455bd2289448677faf3`).
Production diff under review: the wholesale
`reservation_owner = None` loop at the entry of
`rearm_blocked_and_parked` (`scheduler.rs:2522-2530`) plus the pin
`set_limits_clears_recompute_candidate_owner_backlink`
(`:7152-7182`).

## Verdict

accept-with-notes

The fix is correct on every reachable trace constructed during this
review: the wholesale clear exactly matches the wholesale reservation
drop, covers both limits entry points and every job state that can
carry a backlink, and does not disturb candidate pushing. The pin is
honest and its key assertion is discriminating (the wholesale-clear
mutant is killed, see Test runs); the pre-existing lane-head pin is
unchanged. The notes are coverage caveats only (synthetic precondition,
implicit candidate-state assertions, unpinned lane/class variants of a
generic loop), not defects in the fix. No production code was modified
by this review (mutant applied and restored byte-identical; see Test
runs).

## Findings

### F1 (core, correct) — wholesale clear matches the wholesale FWD drop, on both entry points; rejected updates keep the backlink legitimately

`rearm_blocked_and_parked` has exactly two call sites
(`grep rearm_blocked_and_parked(`): `set_limits` (`:2515`) and
`set_class_limits` (`:2643`). Both funnels therefore get the new loop
(`:2528-2530`). Its placement is the strongest part of the fix: it runs
*before* the blocked loop (`:2531-2536`) and before
`std::mem::take(&mut self.reservations)` (`:2537`), i.e. before every
path that could consult a backlink, and the map it precedes is dropped
whole — there is no selective retention of reservations anywhere in
the rearm, so on the success path *no* `reservation_owner` may
legitimately survive: FWD is gone for all windows, all job states
(candidate, blocked, queued, delayed, lane-pending successor), and
`self.jobs.values_mut()` covers exactly the structs that can carry the
field (granted jobs have already left `jobs` at `:2201` and live in
the separate in-flight map, which has no backlink). A surviving
backlink would dangle in precisely the H10 BACK-without-FWD class, and
could later diverge if a new candidate took the same window.

The rejected-update path is also correct for both entry points:
`set_limits` validates zero windows, kind-specific global windows and
pending-weight fit (`:2455-2486`) and returns `Err` before any
mutation (`:2488+`); `set_class_limits` validates zero windows and
pending-weight fit (`:2587-2608`) and returns before
`collect_events`/replacement (`:2610+`). On rejection `rearm_*` is
never called, reservations stay intact, and the backlink correctly
survives with its FWD entry. No caller-visible state requires a
backlink to survive a *successful* limits change.

The per-reference clears in `rearm_reference` (Job arm `:2553`, Lane
head arm `:2567-2571`) are now redundant for `reservation_owner` but
still load-bearing for `parked_in`/blocked flags, and harmless:
clearing `None` twice is idempotent, and no assignment to
`reservation_owner` happens inside the rearm (assignment sites were
enumerated: recompute `:1436`, promote-clear `:1597`, window-change
clear `:1779`, blocked arm `:1858`/`:1879`/`:1893`, grant transfer
`:2243` — none reachable from `rearm_reference`).

### F2 (core, correct) — repeated candidate pushes in `rearm_reference` are independent of the backlink

Neither push path reads `reservation_owner`:

- `push_job_candidate` (`:1047-1062`) reads only effective priority,
  sequence, base priority and `ready_at`, sets
  `in_candidate_heap`/`candidate_effective`, pushes the `CandidateKey`
  and schedules aging.
- `push_lane_head_candidate` (`:1173-1236`) reads lane capacity,
  blocked/candidate flags, live pending head and its delayed status,
  and the head's priority fields; it never touches a job's
  `reservation_owner`.

`rearm_reference` already cleared the backlink immediately before
pushing (Job `:2553` before `:2554`; Lane `:2569` before `:2575`), so
hoisting the clear to rearm entry cannot change push behaviour.
Crucially, the recompute successor that motivated H11 is *not*
re-pushed by the rearm at all: it already sits in the candidate heap
(`push_reference` at recompute, `:1440`), has no blocked entry and no
queue entry (popped at `:1411`), so no duplicate candidate is created
for it — it simply competes again under the new limits with a clean
backlink. The blocked job in the pin trace is pushed exactly once, as
before.

### F3 (core, correct; pin not weakened) — the pin constructs the real recompute-candidate state, and its discriminating assertion is the c backlink

Trace audit of `set_limits_clears_recompute_candidate_owner_backlink`
(`:7152-7182`):

- `a` is granted; `b` then blocks holding the Global reservation
  (blocked-arm assignment `:1858` + `block_candidate` `:1898`), `c`
  parks in the reservation queue. The one synthetic step
  (`reservations[&window].owner = None`, `:7167`) manufactures the
  ownerless precondition — the same established setup as the two
  predecessor recompute pins (`:7101`, `:7136`); the natural
  alternative trigger (dead owner reference) exercises the same
  `owner_gone` branch (`:1357-1362`).
- Everything after that is production code: `complete(a, NoRequest)`
  refunds and calls `recompute_ownerless_reservation_after_refund`
  (`:2406-2407`), which pops `c` from the queue (`:1411`), assigns FWD
  owner `Job(c)` (`:1406`), sets the backlink (`:1436`), clears
  `parked_in` (`:1437`) and pushes `c` as a bare candidate (`:1440`).
  The pin asserts both pointers before `set_limits`
  (`:7171-7172`) and that no grant pass intervenes — exactly the
  §F5.5 interleaving (candidate + backlink, no blocked/queued entry
  for the rearm loops to visit).
- After `set_limits(limits(1))`: reservations map is empty
  (`:7175`), `c`'s backlink is `None` (`:7176-7179` — the
  discriminating assertion: without the wholesale loop, neither the
  blocked loop, which visits only `b`, nor the queue loop, now empty,
  ever reaches `c`), and `b`'s backlink is `None` (`:7180`, already
  guaranteed by the per-reference Job clear — redundant but harmless).
- The final `grant_ready == [b]` (`:7181`) is adequate for this pin's
  scope: `a`'s debit was refunded (`NoRequest`) and history is carried
  over by `set_limits`, so capacity 1 is free; `b` (re-pushed from
  blocked, earlier sequence) wins, `c` re-blocks/reserves. It proves
  liveness is restored after the wholesale drop rather than ordering
  in general — fair for a backlink-clearing pin.

The pre-existing `set_limits_clears_lane_head_reservation_owner_backlink`
pin (`:7498-7533`) is byte-identical to its parent-commit version
(verified against `01f9ff66^`; only its line number shifted by the new
pin's insertion). It was not weakened: it still asserts the lane head
carried `Some(Global)` before `set_limits` and `None` after, and under
this reviewer's mutant it still passes (control run below) because that
trace goes through the per-reference Lane clear — clean partition
between the H6 pin and the H11 pin.

### F4 (notes, non-blocking) — coverage caveats around an otherwise correct fix

1. The pin rests on the synthetic `owner = None` precondition (see F3).
   Acceptable and consistent with predecessor pins, but the pin never
   exercises the dead-owner-reference branch of `owner_gone`
   (`:1360`) for the set_limits interleaving.
2. The pin asserts FWD owner + backlink (`:7171-7172`) but not the
   candidate-state facts that make the trace discriminating in so
   many words: `c` absent from the reservation queue (asserted in the
   predecessor pin at `:7115-7118`, not repeated here), `c` in the
   candidate heap and not in the blocked heap. The mutant kill (below)
   proves the assertion set is sufficient; making the state explicit
   would harden the pin against future refactors that change *why*
   the old code missed `c`.
3. Only the `Job(c)` recompute-successor variant is pinned. The lane
   variant (recompute successor `CandidateRef::Lane`, head backlink
   set at `:1436` via first-live resolution, pushed at `:1440`) is
   cleared by the same generic `jobs.values_mut()` loop by
   construction, and `set_class_limits` (same rearm funnel, `:2643`)
   is likewise covered by construction — but neither has a direct
   `set_limits`-interleaved pin. Note-grade for a one-loop fix whose
   genericity is the point; the H10 driver's blind spot for
   set_limits interleavings (H10 review §F5.5) is not re-examined by
   this pin either.
4. The pin does not assert `c`'s post-grant state (re-blocked with a
   fresh backlink, or parked). Not required for the H11 property
   (BACK cleared with FWD), recorded for completeness.

None of these affect the verdict: the mutant is killed by the pin as
written, and the uncovered variants share the single loop under test.

## Test runs

All cargo invocations prefixed with `TMPDIR=$PWD/target/tmp` in the
worktree `/home/chechulin/Projects/teloxide-audit-wt` at HEAD
`01f9ff66`. The mutant was this reviewer's own edit (wholesale-clear
loop and its comment removed from `rearm_blocked_and_parked`), backed
up beforehand to `target/tmp/scheduler.rs.01f9ff66.bak` (sha256
`70ad826d…faf3`, identical to the HEAD file) and restored from that
backup afterwards with sha256 re-verification.

| Run | Command / scope | Outcome |
|---|---|---|
| Baseline suite | `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 139 passed, 0 failed, 2 ignored |
| Mutant (wholesale-clear removed) | `set_limits_clears_recompute_candidate_owner_backlink` | FAIL as required — panicked at the c-backlink assert (`left: Some(Global), right: None`, "set_limits must clear the recompute candidate-owner backlink") |
| Mutant (control) | `set_limits_clears_lane_head_reservation_owner_backlink` | PASS (expected: H6 trace is covered by the per-reference Lane clear, not the wholesale loop — partition confirmed) |
| Restore mutant | `cp` backup → sha256 `70ad826d…faf3` matches HEAD file, `git diff -- crates/teloxide-core/src/outbound/scheduler.rs` empty (0 bytes) | OK |
| Post-restore suite | `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 139 passed, 0 failed, 2 ignored |
| Clippy | `cargo clippy -p teloxide-core --lib --all-features -- -D warnings` | PASS — clean (`Finished`, no warnings) |

Final worktree state: `git diff` for `scheduler.rs` is empty (sha256
`70ad826d…faf3`, byte-identical to HEAD); no production code was
modified by this review. Unrelated concurrent modifications in the
same worktree (`crates/teloxide-moderation/src/lib.rs`,
`docs/audit/defects.md` — appeared during this review from another
session, plus the pre-existing untracked `scripts/audit_inventory.py`)
were not touched. This review file is the sole artifact of this
review; nothing was committed.
