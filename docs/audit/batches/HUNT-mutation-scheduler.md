# Scheduler ownership mutation batch (hunt, 2026-12-15)

Baseline SHA256 (scheduler.rs): `8efff1b5182a069c...`
Oracle: `cargo test -p teloxide-core --lib outbound::scheduler`
(seeded wide-alphabet drivers + deterministic pins). Each mutant
applied by exact-anchor replacement, suite run, file restored
byte-identical (sha256 verified after every restore).

## Results

| Mutant | Invariant class | Status | Killed by (first failures) |
|---|---|---|---|
| M1-promote-clear | BACK-FWD | KILLED | expired_reservation_promotion_clears_lane_successor_backlink |
| M2-grant-guard | BACK-FWD | KILLED | grant_transfer_skips_successor_when_forward_reservation_gone |
| M3-carrier-restore | FWD-BACK | KILLED | lane_key_reuse_restores_reservation_carrier_backlink, randomized_ownership_invariants_wide_alphabet |
| M4-setlimits-wholesale-clear | BACK-FWD | KILLED | set_limits_clears_recompute_candidate_owner_backlink |
| M5-blocked-restore-backlink | FWD-BACK | KILLED (after white-box pin) | blocked_arm_restores_owner_backlink_on_equal_until |
| M6-displaced-owner-clear | BACK-FWD | KILLED | randomized_ownership_invariants_wide_alphabet |
| M7-parked-in-set | PARKED | KILLED | reserved_candidate_parks_in_blocking_window_not_its_own_reservation, randomized_ownership_invariants_wide_alphabet, bounded_safety_liveness_full_alphabet |
| M8-parked-in-clear-on-promote | PARKED | KILLED | randomized_ownership_invariants_wide_alphabet |
| M9-queue-dedup | DEDUP | KILLED | enqueue_to_parked_lane_does_not_duplicate_queue_entry, randomized_ownership_invariants_wide_alphabet |
| M10-lane-stale-increment | STALE | KILLED | cancelled_last_lane_job_counts_reservation_stale |
| M11-reference-weight-live-head | WEIGHT | KILLED | refund_recompute_wakes_live_lane_successor_behind_dead_head |
| M12-recompute-backlink | FWD-BACK | KILLED | refund_successor_owner_backlink_releases_on_cancel, set_limits_clears_recompute_candidate_owner_backlink |

**Mutation score: 12/12 killed (11/12 in the initial batch; M5 initially SURVIVED — the Blocked-arm restore branch is defense-in-depth unreachable via natural paths after H12 carrier-restore, now pinned white-box)**

M5 note: the restore branch fires only when a lane/team owner
re-blocks with an equal deadline while its backlink is missing;
all natural assignment paths (Blocked assignment, grant transfer,
recompute, H12 carrier-restore at push) set the backlink first, so
the seeded driver cannot reach it cold. The added white-box pin
simulates the lost backlink between push and Blocked evaluation
and kills the mutant; the branch is retained as documented
defense-in-depth.
Uncovered invariant classes (not mutated in this batch): fairness/
ordering policy (priority comparison mutants), liveness/deadline
computation (`next_deadline`, promotion thresholds), and budget
conservation (consume/refund exactly-once, `set_limits` carry-over
of window events). M6/M8 are killed only by the randomized driver
(no deterministic pin); M10 only by the white-box stale counter.

Baseline hash note: the batch ran against the pre-pin scheduler.rs
(prefix `8efff1b5`); the M5 pin was added afterwards and M5 was
re-verified against the post-pin file (see score line). Review:
HUNTMUT-fix-review.md.
