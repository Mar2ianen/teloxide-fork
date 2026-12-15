# Independent review: scheduler mutation batch (530123a7)

Reviewed commit: `530123a791099442c8210ab9816bc2ebcac2785c`
("test(outbound): mutation-score batch over scheduler ownership
invariants (12/12)", parent `aa5b1ce8`). Scope per task:
`docs/audit/batches/HUNT-mutation-scheduler.md` (12-mutant table),
`docs/audit/defects.md` HUNT-H10/H11/H12, and the M5 white-box pin
`blocked_arm_restores_owner_backlink_on_equal_until` in
`crates/teloxide-core/src/outbound/scheduler.rs`.

Pre-checks: HEAD is `530123a7`; `scheduler.rs` was clean before
review (sha256
`c1e1bc9df456d8e7104bc62a385511f011fc8056a7d05a3e7ff4efdcc8dfff8f`).
The commit diff touches only the added test (+59 lines in
`scheduler.rs`, test module only) and the batch doc — no production
semantics change in the committed diff itself. Parent file sha256
`8efff1b5182a069cdcefb27a39b813161a133b263520b6e796aafcc880b013b8`
matches the doc's truncated baseline prefix `8efff1b5182a069c...`.
Working tree has one pre-existing untracked file
(`scripts/audit_inventory.py`, not part of this commit, untouched).

## Verdict

accept-with-notes

The batch is honest and its central claims reproduce under
independent mutants (see Findings F1/F2). The notes are about
score presentation, reproducibility of the non-sampled mutants,
white-box pin fragility, and uncovered invariant classes — none
blocks acceptance of a test-only commit.

## Findings

### F1 (verified, no defect): independent mutants M1 / M9 / M11 reproduce exactly the claimed kills

I applied my own equivalent one-line mutants (not copies of any
recorded diff — the batch doc records none, see F4), ran the full
`outbound::scheduler` suite, and restored byte-identical after
each (sha256 `c1e1bc9d…8fff8f` before and after every restore):

| Mutant | My change (anchor) | Result |
|---|---|---|
| M1 promote-clear | `false &&` on the clear in `promote_reservations` empty-queue remove branch (`scheduler.rs:1684`) | 144 passed, **only** `expired_reservation_promotion_clears_lane_successor_backlink` FAILED (panic :7475) — exactly the claimed killer |
| M9 queue-dedup | `true \|\|` replacing `!reservation.queue.contains(&reference)` in the Reserved arm (`scheduler.rs:2024`) | 143 passed, exactly the two claimed killers FAILED: `enqueue_to_parked_lane_does_not_duplicate_queue_entry` (:7611) and `randomized_ownership_invariants_wide_alphabet` (:8030) |
| M11 live-head weight | `pending.first()` instead of first-live `find_map` in `reference_weight` Lane arm (`scheduler.rs:2875-2878`) | 144 passed, **only** `refund_recompute_wakes_live_lane_successor_behind_dead_head` FAILED (:7664) — exactly the claimed killer |

Each is a real production-state change (a cleared backlink stays
dangling; a duplicate Lane ref enters the queue; a dead head's
weight/absence drives the refund-recompute deadline), not a no-op
or compile-only edit, and each kill is by the specific test the
table names. Baseline after final restore: 145 passed.

### F2 (verified, no defect): M5 pin honestly isolates the Blocked-arm else-if restore — today

Trace re-verified against source. Pinned scenario
(`scheduler.rs:7275-7331`):

1. `complete(x, NoRequest)` + `grant_ready` grants P; grant-time
   transfer (`scheduler.rs:2309-2335`) sets succ's backlink
   (asserted :7307). **Note:** at the later `complete(p, Success)`,
   `push_lane_head_candidate` (`:2439` → `:1301`) calls
   `restore_lane_head_carrier`, but it is a no-op here — its guard
   (`:1247`, backlink already `Some`) returns early. The pin's
   comment "(carrier restore at push time repairs the backlink)"
   (:7309-7311) is therefore slightly inaccurate for this trace:
   the backlink present after push came from grant transfer, and
   the carrier would only have repaired a *missing* one. This does
   not weaken isolation (clear happens after the push), but the
   comment misattributes the mechanism.
2. White-box clear `reservation_owner = None` (:7313) followed by
   an explicit assert that it is `None` (:7314) — **yes, the
   guard assert exists**, so a refactor that stops the clear from
   taking effect (e.g. field rename breaks compilation loudly;
   a changed `complete` that re-pushes *after* the clear would
   trip this assert) fails loudly rather than silently passing.
3. `grant_ready`: succ is admitted as `Blocked { until, reserve }`
   with `until` equal to the existing reservation deadline
   (P's debit `earliest_for` = t0+60; rearm after P's grant left
   `until` unchanged because the queue front was empty). Hence
   the assignment guard `until > reservation.until ||
   owner.is_none()` (`:1941`) is false with owner =
   `Some(Lane(7))` (asserted :7321-7325), the
   `release_previous_…` call (`:1934`) is a no-op (previous
   backlink is `None`), and the
   `else if reservation.owner == Some(reference)` branch
   (`:1974-1984`) is the only remaining restorer.

My own M5 mutant (`false &&` on `:1974`) run against the full
suite: **only** `blocked_arm_restores_owner_backlink_on_equal_until`
FAILED (panic at final assert :7326), 144 passed — including
`lane_owner_backlink_survives_head_grant_and_reblock`, confirming
the else-if is indeed unreachable via natural paths (grant
transfer + carrier cover it) and that no alternative restore path
(carrier at push, pop-candidate re-key push at `:2141`,
promote-blocked push at `:1611`) fires inside this pin's
`grant_ready`. Isolation is real, not assumed.

Residual fragility (accept-with-notes): the pin's mutation
sensitivity depends on none of those alternative push paths
re-firing between the clear (:7313) and the Blocked evaluation.
If a future refactor re-pushes the lane head during
`grant_ready` (e.g. a stale-key re-key at `:2138-2142`), the
carrier restore would repair the backlink first: the pin would
keep passing on baseline while M5 silently survives again. The
:7314 assert guards the pre-`grant_ready` state only; it cannot
detect an in-pass carrier restore. Detection requires re-running
the M5 mutant after such refactors — worth one sentence in the
pin comment (currently the comment says "only the restore branch
can repair", which is time-dependent). Not a defect in 530123a7.

### F3 (note): the remaining 8 mutants are semantic, but two evidence tiers are weaker than the headline implies

Anchors inferred from H-fix comments in production code (the doc
records no mutant diffs/anchors — see F4); each inferred mutant
deletes/negates a live production statement, none is no-op or
compile-only:

- M2 grant-guard — `fwd_matches` gate in `grant`
  (`:2317-2332`); removal resurrects a dangling backlink. Pin is
  white-box (`reservations.remove` at `:7515` simulates a
  promotion drop), but asserts the exact guarded outcome.
- M3 carrier-restore — `restore_lane_head_carrier` body/call
  (`:1242-1258`, `:1301`); removal = FWD without BACK on lane-key
  reuse (H12).
- M4 setlimits-wholesale-clear — all-jobs clear loop
  (`:2615-2617`); not redundant with `rearm_reference` clears
  (`:2644/:2660`) because the refund-recompute successor-owner
  waits as a bare candidate visited by neither blocked nor
  queued rearm (`:2622-2633`); pin
  `set_limits_clears_recompute_candidate_owner_backlink` targets
  exactly that candidate.
- M6 displaced-owner-clear — H7 block (`:1948-1973`); **only**
  the randomized driver kills it per the table (no deterministic
  minimized pin named). Driver is seed-deterministic, so this is
  reproducible, but it is the weakest evidence tier in the batch
  (a driver change could silently lose the kill).
- M7 parked-in-set — `parked_in = Some(window)` (`:2031-2035`);
  multiple killers incl. deterministic pins.
- M8 parked-in-clear-on-promote — `parked_in = None` on pop
  (`:1651-1654`); **only** the randomized driver kills it — same
  weaker tier as M6.
- M10 lane-stale-increment — stale++ on last-live-lane cancel
  (`:1017-1023`). Semantic (feeds compaction trigger at
  `:2055`), but the kill is by a white-box counter assert
  (`stale >= 1`, `:7693`): it proves the accounting assignment,
  with production impact limited to compaction timing/memory
  growth, not grant correctness. Classed STALE honestly; scoring
  it equal to correctness mutants mildly inflates the headline.
- M12 recompute-backlink — owner assignment in
  `recompute_ownerless_reservation_after_refund` (`:1524`);
  pin asserts observable release-on-cancel, strong.

### F4 (note): score presentation and reproducibility gaps in the batch doc

1. **12/12 counts a defense-in-depth branch.** The doc does
   disclose this (table parenthetical, M5 note :28-35, commit
   message), but the unqualified headline "Mutation score: 12/12"
   (:26) mixes tiers: natural-path score is 11/12; the 12th kill
   exists only via deliberate white-box surgery on a branch no
   production path reaches with a missing backlink. Readers
   should take "11/12 natural + 1 white-box-pinned
   defense-in-depth" as the claim.
2. **Stale raw data.** The JSON block (:37-142) still records
   M5 as `SURVIVED` and lists 4 killers for M7 vs 3 in the table
   (:19 omits `hot_latest_wins_under_reservation_keeps_parked_queue_bounded`).
   It is the *initial*-batch data; the reconciliation is only the
   prose at :26. As written, "Raw data" contradicts the final
   table.
3. **No mutant definitions.** No diffs, anchors, or exact
   replacements per mutant, and the baseline sha256 is truncated
   (:3). I verified the truncated prefix matches the parent file
   and independently reproduced 4/12 kills, but the other 8 kills
   cannot be re-derived from the artifact alone — F3's anchors
   had to be inferred from H1–H12 fix comments. Recording
   anchor+replacement per mutant (and a full baseline/final hash)
   would make the batch self-auditable.
4. **Baseline mixing is benign but unstated.** The 11 initial
   kills were run on the parent file (144 tests); the final
   145-test suite adds only the M5 pin, production code identical,
   so kills carry over. One sentence saying so would close the
   gap. (Minor: trailing blank line at doc EOF flagged by
   `git diff --check`.)

### F5 (note): residual risks — invariant classes with no mutants, not acknowledged as uncovered

All 12 mutants target ownership/backlink/accounting classes
(BACK-FWD, FWD-BACK, PARKED, DEDUP, STALE, WEIGHT). The batch
title scopes it to "ownership invariants", which implicitly
bounds the claim, but there is no explicit residual-coverage
statement. Classes with zero mutant coverage in this batch:

- **Fairness / order / policy:** priority & aging
  (`effective_priority`, `schedule_aging`, candidate-key
  ordering/re-keying in `pop_candidate`), promoted-head
  reinsertion position (`:1999-2023`), lane pending FIFO order,
  reserve-window precedence in `admission` (`:2194-2275`),
  reservation succession order. No mutant flips a comparison,
  tie-break, or insertion index.
- **Liveness / deadlines:** `next_deadline` inputs incl.
  expired-reservation wakeup (`:2822-2828`, the B3-D01 class),
  promotion thresholds (`until <= now` at `:1632`,
  `until > now` at `:2191/:1558`), `earliest_for` window math,
  blocked-forever handling, saturating deadline arithmetic.
  M11 touches wake timing only indirectly via weight choice.
- **Conservation / rate accounting:** `WindowSet`
  consume/refund/can_consume, refund-exactly-once on
  `NoRequest` (`:2417` in-flight removal guard, `:2449-2496`),
  grant debit, `set_limits` history carry-over
  (`collect_events`/`insert_at`), bounded-lane
  `in_flight_count` capacity, coalesce supersede (H4 remains an
  open disposition in defects.md, untouched here).
- **Bounded-growth accounting beyond M10:** delayed/blocked/
  candidate stale counters and compaction thresholds for the
  other heaps; blocked-generation wrap handling.

A scheduler-wide "12/12" reading would overclaim; the doc should
state the uncovered classes explicitly (one short section).

## Test runs

All runs: `TMPDIR=$PWD/target/tmp cargo test -p teloxide-core
--lib outbound::scheduler` in the worktree at 530123a7.
Note: the sha256 tee to `/tmp` hit the known /tmp quota; hashes
were captured from stdout and backups kept under gitignored
`target/tmp/` instead.

| Run | Outcome |
|---|---|
| Baseline (pre-review, HEAD 530123a7) | PASS — 145 passed, 0 failed, 2 ignored |
| My M1 mutant (promote-clear `false &&` :1684) | FAIL as expected — 144 passed, 1 failed (`expired_reservation_promotion_clears_lane_successor_backlink` :7475 only); restored, sha256 identical |
| My M9 mutant (dedup `true \|\|` :2024) | FAIL as expected — 143 passed, 2 failed (`enqueue_to_parked_lane_does_not_duplicate_queue_entry` :7611, `randomized_ownership_invariants_wide_alphabet` :8030); restored, sha256 identical |
| My M11 mutant (`pending.first()` in `reference_weight` :2877) | FAIL as expected — 144 passed, 1 failed (`refund_recompute_wakes_live_lane_successor_behind_dead_head` :7664 only); restored, sha256 identical |
| My M5 mutant (else-if `false &&` :1974) | FAIL as expected — 144 passed, 1 failed (`blocked_arm_restores_owner_backlink_on_equal_until` :7326 only); restored, sha256 identical |
| Final baseline (post-restore) | PASS — 145 passed, 0 failed, 2 ignored; `git status` clean for `scheduler.rs` (only pre-existing untracked `scripts/audit_inventory.py`) |
| Hash checks | parent `8efff1b5…013b8` (doc baseline prefix matches), HEAD file `c1e1bc9d…8fff8f` before/after every mutant restore |
| `git diff --check 530123a7^ 530123a7` | trailing blank line at `HUNT-mutation-scheduler.md:143` (cosmetic) |

Not run: mutants M2–M4, M6–M8, M10, M12 (assessed by anchor
inspection per F3, not re-executed); clippy/fmt gates (test-only
commit; out of tasked scope).

**Final: accept-with-notes.** Production code untouched by the
commit and by this review (all mutants restored byte-identical);
notes F3–F5 are documentation/evidence-tier improvements for the
batch record, not blockers.
