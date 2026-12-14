# B3 liveness invariants review 2 — commit 7f856ab6

Subject: `test(outbound): wide-subspace randomized liveness driver catches
B3-D01 mutant` (`crates/teloxide-core/src/outbound/scheduler.rs`,
`docs/audit/batches/B3-liveness-review.md`,
`docs/audit/defects.md`). The commit adds the randomized wide driver
`randomized_liveness_no_lost_wakeup_wide_subspace`, adds a drain-time
stale-reservation assertion to `bounded_model_enumerates_depth6_traces`,
registers the previous review, and corrects the B3R-08 minimal trace to
`[E,E,E,C,C]`. Production code is unchanged.

## Verdict

**accept-with-notes**

Prior finding F1 is addressed: the new wide driver demonstrably kills the
B3-D01 mutant (restoring the `until > now` filter in `next_deadline` makes
it fail on seed 1 with a lost wakeup), while the bounded replay still
survives that mutant exactly as the first review established — so the
replay must still not be cited as the B3-D01 guard. The dedicated
surgical/natural `next_deadline` tests remain the primary deterministic
locks and both fail on the same mutant. The notes below are about comment
scope (bounded replay still cites B3-D01; "proves" overstates a 5-seed
randomized sweep; the time-drain legs still do not consult
`next_deadline`, prior F3) and about the new stale-cleanup assertion,
which passes the whole depth-6 enumeration but is a subspace artifact,
not a general production invariant: outside the pending≤2 subspace the
`reservations.is_empty()` half of it false-positives on a pinned existing
trace. None of this blocks a test-only commit whose enumerated subspace
passes and whose mutant control was verified.

## Findings

- **1. Wide driver: parameters as claimed, mutant killed on seed 1.**
  `randomized_liveness_no_lost_wakeup_wide_subspace` (scheduler.rs:5927-6019)
  matches its description: cap-2 global and chat windows
  (`WindowLimit::new(2, 10s)`, scheduler.rs:5937-5940), weights
  `1 + rand % 2` (scheduler.rs:5957), enqueue guard `pending_ids.len() < 4`
  (scheduler.rs:5955), xorshift PRNG seeded per seed, 400 steps, five seeds
  `[1, 7, 42, 0x5eed, 0xdead_beef]` (scheduler.rs:5953, 6016-6018), and an
  actor-shaped inner loop `grant_ready` → `next_deadline` with an
  `Immediate` tick cap of 32 and a settled re-grant probe
  (scheduler.rs:5978-6002), mirroring `actor.rs:1257-1262`. Negative
  control (this review, applied locally and reverted byte-for-byte,
  sha256 of scheduler.rs identical before/after): restoring
  `if reservation.until > now { consider(reservation.until) }` in
  `next_deadline` (scheduler.rs:2398-2400) makes the driver fail at
  scheduler.rs:5995 with `lost wakeup: grants [JobId(8)] pending while
  wakeup=ExternalEvent (seed 1)` — the exact failure and seed claimed in
  the commit message, on the first seed, so no other-seed fallback
  question arises. On the same mutant the bounded replay still PASSes
  (confirming prior F1 verbatim) and both dedicated tests FAIL
  (`next_deadline_wakes_immediately_for_expired_reservation_with_parked_jobs`,
  scheduler.rs:3622, and
  `expired_reservation_rearm_wakes_immediately_for_fitting_queued_job`,
  scheduler.rs:3676), so the mutant was live and the wide driver — not
  only the dedicated tests — now covers the trigger shape. Follow-up
  suggestion, non-blocking: the commit message credits the driver with
  "conservation" too, but the code asserts no explicit pending-count
  conservation (no `jobs.len()` vs tracked `pending_ids` comparison); the
  tracked-id eventual-empty check covers lost jobs implicitly only. The
  in-code comment (three properties) is the accurate list.

- **2. Comment honesty: wide driver essentially honest, bounded replay
  still over-cited.** The wide driver comment (scheduler.rs:5927-5932)
  does state the right hierarchy — "The exact B3-D01 trigger states are
  pinned by the dedicated natural/surgical tests; this driver sweeps
  neighboring states" — and the dedicated tests do carry those titles and
  fail on the mutant (above). Two qualifications the comment does not
  make: (a) "proves no-lost-wakeup / immediate-terminates /
  eventual-grant shape" overstates a deterministic-PRNG randomized sweep
  (5 seeds × 400 steps, NORMAL priority only, two chats, no
  lanes/classes/penalties/delayed jobs) — it is a mutant-verified
  regression sweep, not a proof; empirically it does reach a trigger
  shape on seed 1, which "sweeps neighboring states" understates rather
  than overstates. (b) Prior F3 is not addressed in either driver: both
  eventual-grant drains advance time manually and call `grant_ready`
  without consulting `next_deadline` (bounded scheduler.rs:5859-5877;
  wide scheduler.rs:6004-6013), so they prove `grant_ready`-over-time
  eventuality, not actor wakeup eventuality; the no-lost-wakeup property
  is carried by the actor-shaped main loops, not by the drains. The
  bounded replay comments were not re-scoped by this commit and still
  cite the guard incorrectly by omission: the header lists
  "no lost wakeup" among checked invariants (scheduler.rs:5736-5737) and
  the inner comment reads "Liveness invariants (maintainer properties,
  audit B3-D01)" (scheduler.rs:5790-5791) with no note that in the cap-1,
  pending≤2 subspace the trigger is unreachable (prior F1, re-confirmed
  by the mutant run above: bounded PASS). The header does state the cap-1
  subspace generally, but a reader of the replay alone would still take
  it as a B3-D01 lock. Non-blocking for this commit (the wide driver now
  provides the coverage), but the bounded comment should eventually gain
  the same "B3-D01 itself is locked by the dedicated tests" scoping the
  first review offered as the alternative follow-up.

- **3. Drain stale-cleanup assertion: holds on depth 6, but not via
  `compact_reservations` and not in general.** The added assertion
  (scheduler.rs:5881-5892) requires, after the drain loop breaks,
  `sum(queue.len()) == 0` and `reservations.is_empty()`. Baseline run:
  the full depth-6 enumeration passes (see Test runs), deterministically —
  this is exhaustive enumeration, not sampling, so there is no flake
  *within* this subspace. However: (a) `compact_reservations_if_needed`
  (scheduler.rs:1675-1685) never removes map entries — it only
  `retain`s live queue refs when `stale` dominates, and skips
  `stale == 0` entries entirely. Empty entries are removed lazily by
  `promote_reservations` when expired with an empty queue
  (scheduler.rs:1426-1433) or by `release_reservation`
  (scheduler.rs:885). (b) The drain breaks the moment no model job is
  Pending (scheduler.rs:5874-5876), without a further tick at/after the
  last reservation `until`, so an empty entry left by the final grant
  survives to the assertion. Temporary probe on the pinned
  reservation-succession trace (`bounded_model_reservation_succession_inverts_fifo`,
  scheduler.rs:5672-5721 — outside the pending≤2 subspace: queue of 2 at
  t0), removed afterwards: after the final grant at t+30
  (grants `[0,1,3,2]`, `jobs.len() == 0`) reservations are
  `[(queue 0, stale 0)]` — the second assertion would fail here — and
  after one extra tick at t+40 reservations are `[]`, via the
  expired-empty `promote_reservations` path (stale was 0 throughout, so
  compaction never ran). The assertion therefore passes depth 6 because
  the pending≤2 bound excludes exactly the owner-grants-leaving-queued
  shape that leaves an empty entry at drain-break; extending the replay
  (depth 7, pending≤3, queue≥2) would false-positive without any
  production leak. It is a subspace artifact presented without its
  qualifier (scheduler.rs:5881-5882), and traces truncated at the
  pending≥2 enqueue guard (scheduler.rs:5758-5760) skip the drain checks
  entirely, so coverage is a subset of enumerated prefixes. Prior F4
  asked for an explicit `stale_cleanup` invariant; this is explicit now
  but only its first half (no stale queue refs) is the honest general
  statement. Suggested follow-up, non-blocking: either run one extra
  `grant_ready` at/after the last `until` before asserting map emptiness,
  or assert only the queue-ref half and scope the comment to the
  pending≤2 subspace.

- **4. B3R-08 minimal trace correction verified.** `docs/audit/defects.md`
  now cites `[E,E,E,C,C]`, matching prior F5's probe result (`[E,E,E,C]`
  converges; 5 ops diverge). The classification (DESIGN, maintainer
  decision, interacts with B3-D02) is unchanged and correct. The included
  first-review file matches the findings referenced in the commit.

## Test runs

All runs at HEAD `7f856ab6` in `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp cargo test -p teloxide-core --lib …`. Mutant and
probe were applied locally to scheduler.rs only and reverted after each
run; sha256 of scheduler.rs after restoration
(`3c0e4950…ac76425`) is identical to the pre-mutant hash and
`git diff` on scheduler.rs is empty. Unrelated modifications under
`crates/teloxide-storage/src/` appeared in this shared worktree during
the review (not made by this review, not touched; they do not affect the
`teloxide-core` target) and the only intended new file is this review.

| Run | Result |
|---|---|
| Baseline: bounded replay + wide driver + both dedicated B3-D01 tests | PASS (4 tests) |
| Mutant `until > now` restored → wide driver | **FAIL as expected** — `lost wakeup: grants [JobId(8)] while wakeup=ExternalEvent (seed 1)` at scheduler.rs:5995 |
| Mutant → bounded replay | PASS (mutant survives bounded replay, as in prior F1) |
| Mutant → dedicated surgical test | FAIL as expected (`ExternalEvent`, mutant live) |
| Mutant → dedicated natural rearm test | FAIL as expected (`ExternalEvent`, mutant live) |
| Stale-cleanup probe (pinned succession trace, temporary, removed): reservations after final grant at t+30 / after extra tick t+40 | `[(0,0)]` one empty entry remains (map-empty assert would fail) / `[]` (removed by expired-empty promotion; stale was 0 throughout, compaction never ran) |
| Scheduler suite (`outbound::scheduler::tests`) | PASS — 111 passed, 2 ignored |
| `cargo clippy -p teloxide-core --lib --tests -- -D warnings` | PASS (no warnings) |
| `cargo fmt -p teloxide-core -- --check` (extra) | PASS |
