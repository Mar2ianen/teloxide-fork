# Reconciliation with current `next` (`5b7553e2`) — audit branch divergence

Date: 2026-12-14. Branch base: `4216c424`. Current `origin/next`:
`5b7553e22fbf10ab34180d515d4255afb465efab`. Branch is 16 commits behind
and 89+ ahead; PR #778 reports **CONFLICTING** mergeability. No
rebase/force-push and no merge-of-`next` has been performed: resolving
the scheduler divergence is a maintainer decision (see below), not a
silent agent edit.

## What landed on `next` since the branch base

16 commits, 13 files (verified with `git diff 4216c424 origin/next`):

- #777 (`b34fa519`): reply-keyboard malformed/duplicate actions and
  storage V2 bench workloads (`keyboard_button.rs`, storage benches).
  No overlap with branch changes.
- #779 (`e027eb90`): drafter cleanup + **Outbound candidate-heap
  compaction** (`e6e1262f`): stale-counter machinery, `exact_stale_count`
  and compaction tests in `scheduler.rs`.
- #780 (`870767e3`): **preserves priority/FIFO during pass-local
  reservation promotion** (`5499adaf`, `8621d768`, `71be2e5`) — this is
  the B3-D02 design decision, taken on `next`.
- #781 (`5b7553e2`): "Wake Outbound for an expired reservation
  promotion" (`07f266db`), unified Outbound window applicability
  (`f8fba858`), dispatcher cancellation (`ac939902`: Drop guard ending
  cancelled Dispatcher cycles + shutdown waiter release, port of #667)
  and shutdown-token hardening.

## Scheduler overlap (the conflict)

Both sides evolved `crates/teloxide-core/src/outbound/scheduler.rs`
from `4216c424` in different directions (~6.8k lines each):

- Branch: B3-D01 expired-reservation wakeup fix, B3R-08 refund
  recompute of ownerless reservations + owner-release generalization,
  plus oracle tests (bounded replay, policy-independent safety replay,
  wide randomized liveness driver).
- `next`: compaction/stale-counter (`first_unfittable_capacity`,
  `candidate_key_is_current`, `promote_reservations` returning the
  promoted list, different `rearm_reservations` signature), FIFO
  preservation in promotion (B3-D02), expired-promotion wakeup.

`git diff origin/next..HEAD` over `scheduler.rs` shows both the
production divergences and test-helper collisions (e.g. next's
`bounded_model_reservation_succession_preserves_fifo` vs branch's
`..._inverts_fifo` ordering expectations). The branch's B3 production
fixes are therefore **presumed superseded by the maintainer-integrated
evolution until re-verified on `5b7553e2`**; the branch's oracle tests
may still add coverage, but they target internal APIs that changed
(`promote_reservations`, rearm signatures, stale-counter helpers), so
they cannot be carried over mechanically.

### Recommended path (maintainer decision required)

1. Maintainer confirms the `next` scheduler is canonical (it contains
   the B3-D02 decision).
2. Re-verify each branch B3 fix unit on `5b7553e2` per the triage
   protocol (reproducer on current SHA → reproduced?). Those already
   fixed on `next` are closed as fixed-by-integration with the
   integration commit cited; residual divergences found by the branch
   oracles become new fix units on the new base.
3. Port only the oracle tests that still compile and still add
   coverage on the new internal APIs; drop superseded production
   commits via rebase (requires explicit force-push approval) or
   merge `next` resolving `scheduler.rs` to the `next` version plus
   ported tests (history-preserving alternative).

Until then, B3-D01/B3R-08/B3-D02 entries are marked
**reverify-on-next** in `defects.md`; their branch-local fixes remain
on this branch as evidence, not as merge-ready changes.

## Post-merge addendum (2026-12-14, maintainer reconciliation plan)

Executed per maintainer decision on PR #778:

- `origin/next` (`1908a62c`, incl. #782) merged into this branch
  without history rewrite (merge `f323b794`). `scheduler.rs`
  production taken from `next` wholesale (verified byte-identical
  by independent review); dispatcher auto-merged (next's
  cancelled-cycle guard + branch B5-D05/D06/D10/D12 fixes coexist;
  dialogue readback preserved).
- Branch-only oracles ported onto the canonical scheduler
  (commit `a4e18d05`): safety/liveness full-alphabet replay, wide
  randomized liveness, retry-after pin, refund priority trace —
  all pass unchanged. The three B3R-08 refund reproducers
  **failed on next** (dead/absent-owner reservations stranded the
  parked queue after refund); fixed on the new base via
  `recompute_ownerless_reservation_after_refund` (live-head
  `earliest_for`, absent idle-removed set = now). Scheduler suite
  127/127 + 2 ignored; disable-mutant fails exactly those 3.
  B3-D01 verified-on-next, B3-D02 closed by #780 in the registry.
- Lean boundary for the recompute: the pinned formal gate covers
  the extracted UTF-16/config-limits policies; scheduler
  refund/liveness transitions are effectful state-machine
  behavior outside that extraction boundary — evidence is the
  executable safety/liveness oracles + regression pins above, no
  Lean proof claimed for this transition (reviewer note).
- Integrated-tree verification on `a4e18d05`+: `cargo fmt --check`
  PASS; workspace clippy `--all-features -D warnings` PASS;
  `cargo test --workspace --lib --bins` PASS (exit 0);
  `cargo test --workspace --features "full nightly" --tests`
  PASS (exit 0, incl. all-features polling compile — plan item 9
  was already fixed in `c359ca9d`); full pinned formal gate
  sequence PASS locally (extract/check 45 obligations proved,
  axioms standard only, config-limits, oracle build +
  differential, package preflight, gate-restore, negative
  scenarios; extraction left the tree clean).
- Tracked follow-ups from the maintainer re-review (not fixed
  here): B8-D23 downstream (Anatase) store reconciliation
  verification; B5-D10 atomic `get_or_insert` Storage V2 design;
  OAuth rotation fault-injection at every persistence boundary +
  concurrent refresh; schema-level `sensitive` annotations in
  the new codegen plan for credential fields. Exact-head GitHub
  CI still reports no checks (NOT RUN) — unaffected by the merge.

## Dispatcher overlap (Batch D prerequisite)

`ac939902` (in #781) already implements a Drop-guard ending cancelled
Dispatcher cycles and releasing shutdown waiters — adjacent to
B5-D04/B5R-01. Remaining Batch D dispatcher candidates
(B5-D02/D04-remainder/D06/D10/D11/D12) must be re-verified against
`5b7553e2` before any fix unit starts (triage protocol step 1). The
`dispatcher.rs` diff base→next is +36 lines (the Drop guard + test);
worker-channel/drop-path/dialogue code is otherwise unchanged.

## Unaffected areas (verified)

`git diff 4216c424 origin/next` is **empty** for
`crates/teloxide-moderation/` — B8-D22/B8-D23 were re-verified and
fixed on this branch against code identical to current `next`
(excepting this branch's own earlier commits, which did not touch
moderation). Multipart/codegen/storage/polling production files are
likewise untouched by the 16 commits (storage touched only in
benches).

## CI state

`gh pr checks 778` reports **no checks** on the current branch head.
Exact-head CI for the latest commits is therefore NOT RUN / unknown
(not a pass). Local per-batch gates are recorded in commit messages
and batch reviews. This needs maintainer/CI attention independent of
the reconciliation decision.

## Addendum 2026-12-15 (third reconciliation, PR #785)

Ordinary merge of `origin/next` (`f978b653`, PR #785: outbound
timer/retry-deadline overflow bounds, outbox lease/retry deadline
rejection, drafter terminal deadlines) into this branch at merge
commit `5ca49fe0`. Textual conflicts in exactly two files, both
tail-of-tests regions where both sides appended tests:

- `scheduler.rs`: kept this branch's ported oracles + hunt pins
  (H1-H12) and `next`'s new tests (`unrepresentable_window_duration`,
  `saturating_add_matches_exhaustive_maximum`,
  `absurd_retry_after_penalizes_without_panic_or_early_admission`)
  alongside the pre-existing `retry_after_penalty_blocks_scope_until_expiry`.
- `outbox.rs`: kept `store_error_source_is_preserved` (B3-D12) and
  `next`'s lease/deadline rejection tests; semantic overlap resolved
  by adding `InvalidRetryDelay => None` to the `Error::source` match
  (`next` added the variant after B3-D12 landed).

Post-merge verification on `5ca49fe0`: outbound suite 242/242,
teloxide-core lib 845/845, moderation 33/33, teloxide lib 97/97,
clippy `-D warnings` clean, `cargo fmt --check` clean. Local Lean
tooling (`lake`/`lean`) is unavailable in this environment; the
pinned formal gate is NOT RUN locally and must be observed on the
exact SHA in GitHub CI (`formal-and-executable-oracle`).
