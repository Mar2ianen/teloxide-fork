# Batch D dispatcher candidates — re-verification against `origin/next` `5b7553e2`

Protocol step 1 (triage-2026-12-14): invariant + reproducer on current
`next` SHA before any fix unit. Method: code-identical check
(`git diff 4216c424 origin/next` empty ⇒ base reproducer/mechanism
carries over unchanged) plus direct reading of the `next` versions of
the two changed files (`dispatcher.rs` +36, `shutdown_token.rs`).

Changed on `next` in dispatching/upstream area: `dispatcher.rs`
(cancelled-cycle Drop guard + test, `ac939902` in #781),
`shutdown_token.rs` (new `Phase::Cancelled`). Unchanged (empty diff):
`dialogue.rs`, `distribution.rs`, `workers_owner.rs`, all of
`teloxide-storage/src/`, moderation crate entirely.

## Per-candidate verdicts

| ID | Verdict on `5b7553e2` | Evidence |
| --- | --- | --- |
| B5-D02 | **Still open (residual)**. Dead-worker respawn + single retry exists (pre-base, `dead_worker_is_respawned_and_dispatch_is_retried` on next), but updates buffered in the dead worker's channel at kill time are still lost and later updates can overtake. Trigger narrow (contained-panic path almost unreachable externally) per B5 review. | `workers_owner.rs`/`distribution.rs` empty diff; next test kills worker only with empty buffer. |
| B5-D04 | **Partially fixed on next**. Cancelled cycle now: releases admitted shutdown waiters (Drop guard `EndCancelledCycle`), transitions token to terminal `Phase::Cancelled` (no lock poisoning, `shutdown()` returns `Err` instead of hanging), restart explicitly panics with "dispatcher cannot be restarted" log — fail-cleanly contract, tested (`cancelled_cycle_cannot_restart_or_poison_the_token`, `dropping_dispatch_cycle_releases_admitted_shutdown`). **Residual open**: worker task ownership on cancel-drop — guard marks token only; workers in `Dispatcher.workers` are not aborted/joined by the guard, their fate on cycle drop is untested. | `ac939902`; next `shutdown_token.rs:145-158,520+`. |
| B5-D06 | **Still open**. Drop paths (malformed quarantine, dialogue storage errors, distribution panic) unchanged. | `dispatcher.rs` diff limited to cycle guard; error-policy paths untouched. |
| B5-D10 | **Still open** (low). `dialogue.rs` byte-identical; generic-`D` postcondition gap stands. | Empty diff. |
| B5-D11 | **Still open**. Backend matrix unchanged (SQLite-only conditional recovery; Redis/Postgres never classify decode errors; InMem legacy). Storage src untouched by the 16 commits (benches only). | Empty diff for `teloxide-storage/src/`. |
| B5-D12 | **Still open** (low). Panic classification regions unchanged. | `dispatcher.rs` diff limited to cycle guard. |
| B5R-01 | **Still open (residual)**. Cycle-cancellation semantics unified by `ac939902` (one Drop-guard policy), but worker abort path-dependence (idle-cleanup abort vs shutdown-drain detach vs Emscripten) unchanged in `workers_owner.rs`. | Empty diff for `workers_owner.rs`. |

## Disposition

- **B5-D04**: registry updated to partial — waiter-bricking and lock
  poisoning fixed on `next` by maintainer integration; residual worker
  ownership needs a live reproducer on `5b7553e2` (drop dispatch future
  with running workers, assert worker tasks ended) before a fix unit.
- **B5-D02/D06/D10/D11/D12/B5R-01**: still open, code-identical to the
  audited base. Fix units start with a permanent reproducer test; where
  the mechanism is unchanged they can be developed on this branch, but
  lands/rebase ordering is subject to the scheduler reconciliation
  decision (`reconciliation-next-5b7553e2.md`) — dispatcher fixes would
  conflict-rebase trivially (next touched only the cycle-guard area),
  unlike scheduler.
- No Batch D dispatcher code changes made in this pass (verification
  only, per protocol).
