# B3-D01 fix review — commit 3d3e0190

Subject: `fix(outbound): B3-D01 next_deadline wakes immediately for expired
reservations` (1 file, `crates/teloxide-core/src/outbound/scheduler.rs`):
`next_deadline` now considers every reservation deadline unconditionally
(`consider(reservation.until)`, scheduler.rs:2398-2400) instead of filtering
`until > now`, so an expired reservation yields `SchedulerWakeup::Immediate`.
New test: `next_deadline_wakes_immediately_for_expired_reservation_with_parked_jobs`
(scheduler.rs:3622-3671).

## Verdict

accept-with-notes

The fix is correct and the defect is live in production (not only a contract
hardening): an expired reservation with a still-queued job and no other
wakeup source is reachable after a normal `grant_ready` pass, and pre-fix
`next_deadline` returned `ExternalEvent` for it, parking the actor timer
~365 days (actor.rs:1275-1277). No unbounded busy-loop is introduced (see
Findings F3). Notes are non-blocking: the committed test's surgically
prepared state is not itself actor-observable (F2), two doc comments now
describe the old invariant incorrectly (F4), and the commit's Lean
disposition is not substantiated by the spec contents (F5).

## Reachability analysis

### The actor-loop invariant

`run_admission` (actor.rs:1257-1262) always calls
`grant_ready(now)`, then `deliver_grants`, then `next_deadline(now)` with the
same `now` snapshot and no `.await` in between. Every loop iteration runs
admission before sleeping (actor.rs:1335-1336), including after every
`handle_command` batch. `next_deadline` has exactly one production caller
(actor.rs:1261). Therefore a reservation that merely *expired while the
actor slept* can never be observed by `next_deadline` before a granting
pass: the timer wakeup leads to `grant_ready`, whose
`promote_reservations` (scheduler.rs:1607, 1396-1438) already handles
`until <= now`. The committed test's snapshot — expired reservation queried
directly at `t1` with `next_deadline` called before any grant pass at `t1` —
is not an actor-observable state.

Nor do the owner-drain paths produce the surgical state (blocked node
removed, job still flagged blocked, aging events cleared, reservation
intact):

- owner granted early: the job leaves `jobs`, but at the expiry tick
  `promote_*` runs first and pops the queue head into the candidate heap
  in the same pass;
- owner cancelled/superseded: `release_reservation` removes the whole
  reservation and wakes every parked reference (scheduler.rs:880-896,
  925-934);
- `set_limits`/`set_class_limits`: `rearm_blocked_and_parked` drains all
  reservations and re-arms every queued reference as a candidate
  (scheduler.rs:2199-2211);
- owner re-blocked on a different window:
  `release_previous_reservation_if_changed` releases the old hold
  (scheduler.rs:1549-1568).

### The live path: rearm to `now` with ≥2 queued jobs

`grant_ready` can *leave behind* an expired reservation during its own main
loop. `promote_reservations` pops exactly one queued head per expired
reservation per tick (scheduler.rs:1410-1436). When the reservation owner
(and/or the promoted head) is then granted, `rearm_reservations`
(scheduler.rs:1472-1500) recomputes `until` for the next queued head via
`earliest_for`, which returns `Some(now)` when that head already fits the
window (scheduler/window.rs:85-88, 202-207), and `rearm` clamps with
`.max(now)`. The reservation is left with `until <= now`, a non-empty
queue, and that head is *not* in the candidate heap — while the owner is
granted (no blocked node), nothing is delayed, and aging events of
parked/granted jobs are inactive and pruned by `next_deadline`
(scheduler.rs:2361-2374). Pre-fix, the reservation was filtered out and
the result was `ExternalEvent`.

Verified empirically with a temporary natural-transition reproducer
(enqueue/`grant_ready` only, no surgery; removed after the run, file
restored byte-for-byte — see Test runs):

- Global window 10 per 60s. Filler weight 10 granted at `t0`.
- Heavy weight 6 at `t0`: blocked, reserves Global, `until = t0+60s`,
  owner = heavy.
- `l1`, `l2` weight 2 at `t0`: parked (`Reserved`), queue `[l1, l2]`.
- At `t1 = t0+60s`, `grant_ready(t1)`: promote_blocked pushes heavy;
  promote_reservations pops only `l1` (queue `[l2]`). Heavy granted
  (used 6), rearm sets `until = t1` because `l2` fits (6+2 ≤ 10);
  `l1` granted (used 8), rearm again sets `until = t1` (8+2 ≤ 10).
- End state: reservation `until == t1 <= now`, queue `[l2]`, no blocked,
  delayed, or active-aging wakeup source. Pre-fix (mutant): 
  `ExternalEvent` — actor parks ~365d with `l2` grantable. Post-fix:
  `Immediate`; the next tick's `grant_ready` promotes and grants `l2`.

Boundary notes: with a single queued job (the committed test's underlying
shape) the expiry tick self-heals pre-fix, because promote pops the sole
head into the candidate heap within the same pass — the stall needs at
least two queued heads (or an equivalent stranded-after-grant state). If
an unrelated active aging/delayed/blocked deadline exists, pre-fix
returned that `At(...)` instead of `ExternalEvent`: a bounded delay until
that tick's grant pass promotes the head, not a permanent stall. Post-fix
wakes immediately in both cases. The same mechanism applies per `WindowRef`
(global/class/chat/class-chat all share `Reservation`/`rearm_reservations`).

Conclusion: this is a live-bug fix, reachable through ordinary production
transitions; the committed test pins the `next_deadline` contract but does
not by itself demonstrate the production path (F2).

## Findings

- **F1 (fix correct, live defect).** Unconditional `consider(until)` makes
  `earliest <= now` yield `Immediate` (scheduler.rs:2401-2405), which is
  exactly the missing promotion tick for the rearm-stranded state above.
  Admission-created reservations cannot produce this state spuriously:
  `Blocked` requires `until > now` (scheduler.rs:1886-1890) and the
  Blocked branch only ever sets `until` to that future instant
  (scheduler.rs:1634-1636); the `until == now` residue comes solely from
  `rearm_reservations`, i.e. precisely where work is already due.

- **F2 (note — test fidelity).** The committed test removes the owner's
  blocked node, clears all aging events, and forces `until = t0`
  (scheduler.rs:3651-3655); its comment claims this is "the state the
  actor can face after the owner drained through other paths". As shown
  above, no production drain path leaves that exact state (owner keeps
  `in_blocked_heap`/job record, reservation intact). The test is a valid
  contract test for `next_deadline` in isolation and the mutant control
  below confirms it pins the fix, but it would not fail pre-fix in the
  actor loop at queue length 1. Recommend adding the natural-rearm
  regression (filler/heavy/two parked jobs above) as a follow-up so the
  production path stays covered; not a blocker for this commit.

- **F3 (busy-loop: no unbounded spin).** Progress argument per Immediate
  tick: the next `grant_ready` runs `promote_reservations` before anything
  sleeps (actor loop, actor.rs:1335-1336), and for each expired
  reservation it either (a) drops stale fronts and pops exactly one live
  head — the queue strictly shrinks — or (b) removes the reservation when
  the queue is empty at promote time (scheduler.rs:1426-1433). The popped
  head is then granted (job consumed), re-blocked with `until > now`
  (future deadline), parked on another *active* reservation (future
  deadline), or a lane ref whose job stays represented by delayed/blocked/
  in-flight state after the queue entry is gone (scheduler.rs:1130-1173).
  One imprecision in the commit message: when promote pops the *sole*
  head, the now-empty reservation is retained (`remove` stays false,
  scheduler.rs:1434-1436) and is only removed by the *next* tick's
  promote — so the fix costs at most one extra Immediate tick per drained
  reservation, and ≥2-head queues drain one productive grant per tick
  (bounded by queue length). `compact_reservations_if_needed`
  (scheduler.rs:1675-1685) only retains live refs when stale entries
  dominate; it cannot strand an expired reservation because promote (a/b)
  plus `release_reservation`/`set_limits` cover expiry, owner death, and
  reconfiguration. Optional tightening (not required): skip empty queues
  in `next_deadline` or drop the reservation when its last head is popped.

- **F4 (note — doc/comment drift).** Three statements now describe the old
  invariant ("after `grant_ready`, `Immediate` never occurs"):
  `crates/teloxide-core/src/outbound/types.rs:681-683`,
  `docs/OUTBOUND_SCHEDULER.md:225` and `:347-350`; the actor comment at
  actor.rs:1267-1272 likewise frames post-grant `Immediate` as a breach.
  Post-fix it is a legitimate, productive result in the rearm case.
  Recommend a follow-up doc/comment alignment; behavior is safe either way
  (actor maps `Immediate` to an immediate timer, actor.rs:1272).

- **F5 (note — Lean disposition unsupported).** The commit message states
  the existing `OutboundScheduler` Lean spec covers admission/promotion
  and needs no change. The spec under `crates/teloxide-core/lean/`
  (`Spec/OutboundScheduler.lean`, `Proofs/OutboundScheduler.lean`) contains
  no reservation/deadline/wakeup model at all (no matches for
  reservation/deadline/wakeup), so `next_deadline` is currently an
  unmodelled boundary rather than spec-covered behavior. Per repo policy
  the maintainer owns the formal gate; the commit record should be
  corrected or the boundary explicitly accepted. This does not affect the
  Rust-level correctness established above.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt` at HEAD
3d3e0190, `TMPDIR=/home/chechulin/Projects/project-thessa/target/tmp`.

| Check | Command | Result |
|---|---|---|
| Committed B3-D01 test (post-fix) | `cargo test -p teloxide-core --lib outbound::scheduler::tests::next_deadline_wakes_immediately_for_expired_reservation_with_parked_jobs -- --exact` | PASS (1 passed) |
| Natural rearm reproducer (temporary, post-fix) | same form, test `review_live_repro_rearm_expires_reservation_with_second_parked_job` (added locally, asserted owner/queue/`until<=t1` intermediates, `Immediate`, then `l2` granted) | PASS (1 passed) |
| Mutant control: `until > now` filter restored | committed test | FAIL as required — panic `expected Immediate ... got ExternalEvent; reservations=[(t0, 1)]` |
| Mutant control: same filter | natural reproducer | FAIL as required — `left: ExternalEvent, right: Immediate` |
| Scheduler suite | `cargo test -p teloxide-core --lib outbound::scheduler` | PASS (109 passed, 0 failed, 2 ignored) |
| Actor module (extra) | `cargo test -p teloxide-core --lib outbound::actor` | PASS (40 passed) |
| Clippy | `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings` | PASS |
| Format | `cargo fmt -p teloxide-core -- --check` | PASS |

Restoration: mutant reverted and the temporary reproducer removed;
`scheduler.rs` sha256 `0fd14448f5a0a308215a3ba1bd373a34aeb01a307ebeff4460b4d02d3be3c0b6`
before and after, `git diff` empty for that file. Pre-existing untracked
files (`docs/audit/batches/B6R01-fix-review2.md`, `scripts/audit_inventory.py`)
were present before this review and were not touched. No commits made.
