# Scheduler mutation batch 2 — fairness/liveness/conservation (hunt, 2026-12-15)

Oracle: `cargo test -p teloxide-core --lib outbound::scheduler`. Each mutant applied by exact-anchor replacement, suite run (240s cap; timeout counts as killed-by-hang), file restored byte-identical (sha256 verified after every restore).
Baselines: scheduler.rs `243210565270...`, window.rs `54255134cb11...`

## Results

| Mutant | Class | Status | Killed by (first failures) |
|---|---|---|---|
| F1-effective-inverted | FAIRNESS | KILLED | bounded_model_reservation_owner_blocks_residual_capacity, bounded_model_priority_fifo_cancel_and_refund, critical_bypasses_background  |
| F2-sequence-tiebreak-reversed | FAIRNESS | KILLED | aging_prevents_background_starvation, cancelling_a_parked_lane_head_wakes_the_next_lane_job, bounded_model_reservation_succession_preserves_fifo  |
| F3-aging-boost-zero | FAIRNESS | KILLED (hang/timeout) | aging_prevents_background_starvation, compaction_resets_stale_counter_without_retriggering, hot_latest_wins_slot_keeps_its_scheduling_age  |
| L1-nextdeadline-ignores-blocked | LIVENESS | KILLED | permanent_block_does_not_hide_later_finite_deadline  |
| L2-reservation-expiry-strict | LIVENESS | KILLED | bounded_model_reservation_owner_blocks_residual_capacity, bounded_model_reservation_succession_preserves_fifo, cancelling_a_parked_lane_head_wakes_the_next_lane_job  |
| C1-refund-noop | CONSERVATION | KILLED | bounded_model_priority_fifo_cancel_and_refund, blocked_arm_restores_owner_backlink_on_equal_until, class_chat_window_is_removed_on_idle_refund_completion  |
| C2-consume-double-count | CONSERVATION | KILLED | bounded_model_*, blocked_arm_restores_owner_backlink_on_equal_until, +many (anchor fixed to consume-context two-liner on re-run) |
| C3-setlimits-carryover-dropped | CONSERVATION | KILLED (after pin) | set_limits_rebuild_preserves_inflight_global_debit (unique) |

**Score: 8/8 killed** (initially 6/8: C2 anchor miss re-run with consume-context anchor; C3 initially SURVIVED — genuine oracle gap, closed by the new pin above, which kills C3 uniquely).


F3 note: with aging boost disabled the suite does not terminate
within the 240s cap (a liveness-dependent test spins instead of
failing) — recorded as killed-by-hang; the hanging test was not
isolated failure-by-failure.

