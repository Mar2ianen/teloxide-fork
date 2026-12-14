# B3 liveness invariants review — commit 60cf81d0

Subject: `test(outbound): liveness invariants in bounded model replay +
register B3R-08 refund divergence` (`crates/teloxide-core/src/outbound/scheduler.rs`,
`docs/audit/defects.md`). The commit adds per-op checks to
`bounded_model_enumerates_depth6_traces` (scheduler.rs:5790-5855): pending-count
conservation, an Immediate-progress loop, a settled no-lost-wakeup probe, and a
12-tick eventual-grant drain (scheduler.rs:5857-5880), and registers B3R-08
(refund/reservation divergence) as DESIGN. Production code is unchanged.

## Verdict

accept-with-notes

The added checks are sound probes and pass on this base; the Immediate-progress
check demonstrably kills a spin mutant, and pending conservation plus the drain
add real (if narrow) coverage. However, the no-lost-wakeup check does **not**
lock in the B3-D01 regression in this subspace: restoring the pre-fix
`until > now` filter, and even making `next_deadline` always return
`ExternalEvent`, both survive the depth-6 replay (F1). The commit must not be
cited as the B3-D01 liveness lock — the dedicated `next_deadline` tests remain
that lock. B3R-08's DESIGN classification is correct (F5), but the 6-op trace
in the tasking is not minimal: an equivalent 5-op trace diverges (F5).

## Findings

- **F1 (main — `no_lost_wakeup` is unreachable-trigger in this subspace).**
  Mutant evidence (bounded test only; see Test runs):
  - M1: restore `if reservation.until > now` in `next_deadline`
    (scheduler.rs:2398-2400, i.e. revert the B3-D01 fix) → bounded replay
    **PASS**; the dedicated
    `next_deadline_wakes_immediately_for_expired_reservation_with_parked_jobs`
    FAILs on the same mutant (`ExternalEvent`), so the mutant is live.
  - M2: `next_deadline` ≡ `ExternalEvent` → bounded replay **PASS**.
  The probe itself is correctly actor-ordered (actor: `grant_ready` then
  `next_deadline`, actor.rs:1257-1262; replay mirrors this, and the settled
  second `grant_ready` would expose a stranded grantable job). The trigger
  state is simply unreachable here: (a) the pending≤2 bound
  (scheduler.rs:5754-5760) truncates traces needing owner + 2 parked jobs —
  the rearm-stranding shape needs a queue of ≥2 after a grant; (b) cap-1 /
  weight-1 makes `rearm_reservations`' `earliest_for` always land on the next
  debit expiry `> now` (the granting tick consumes the only slot), so the
  `until <= now` + queued shape never arises post-grant; (c) with queue
  length ≤1, one promotion pass per `grant_ready` is complete, so the settled
  re-grant is always empty. The replay therefore guards second-pass shapes
  that this subspace cannot produce. Follow-up (non-blocking for this
  test-only commit, blocking for any claim that replay enforces the property):
  either widen a variant subspace (weights < cap, queue ≥2) accepting the
  pinned reservation-succession divergence exclusion, or scope the
  scheduler.rs:5790 comment ("maintainer properties, audit B3-D01") to state
  that B3-D01 itself is locked by the dedicated tests, not by this replay.

- **F2 (`immediate_terminates` progress metric — sound in subspace, one
  latent false-positive outside it).** Positive control M3 (`next_deadline`
  returns `Immediate` whenever any reservation exists) is killed: 4004
  diverging traces, shortest `[EnqueueNormalChat1, EnqueueNormalChat1]` →
  "Immediate tick made no progress (queued 0 -> 0)". Analysis of the metric
  (queued_before measured after `next_deadline`'s own stale-head cleanup,
  queued_after after `grant_ready`): grant-credited progress is sound
  (grants strictly decrease `jobs.len()`, bounded by enqueues, plus the
  32-tick cap); queue-shrink credit matches promotion-to-blocked and
  dead-ref drops, both terminating. No counterexample exists in the
  enumerated set (baseline passes). Latent issue outside the subspace: a
  tick that transfers a parked job between two windows' queues
  (net queue-sum change 0, no grant, real state progress) would false-positive
  as "no progress". Unreachable here — the probe (F5) shows only the Global
  reservation forms (first failing window wins the `reserve` slot), and
  Global/Chat windows share debit times at cap-1. Note also that in this
  subspace the loop body is nearly dead code (the per-op `grant_ready` at
  scheduler.rs:5778 already performs every promotion at `now`); it functions
  as a guard that only a persistent-`Immediate` code change can trip — which
  is exactly what M3 demonstrates.

- **F3 (`eventual_grant` drain — sufficient, but wakeup-independent and
  aging-blind).** (i) Sufficiency: non-truncated traces end with ≤2 pending
  (bound at scheduler.rs:5758); worst case is a live debit expiring at
  trace_now+10 ≤ t0+70, then ≤2 further window cycles (grant + rearm) →
  drained by ≈t0+90, well inside the 12-tick horizon (t0+120 absolute). The
  drain clock resets to a fresh `base()` (scheduler.rs:5859) rather than
  continuing the trace clock — deadlines are absolute instants and the ε
  offset is ≪ the 10s window, so this works, but it is implicit/fragile
  style. (ii) The drain never consults `next_deadline`: it manually advances
  time and calls `grant_ready`. It therefore proves grant_ready-over-time
  eventuality, not actor eventuality — M2 (≡`ExternalEvent`) passes the drain
  too. (iii) Aging: quantum is 3600s (scheduler.rs:5504) against a ≤180s
  total horizon, so the prod boost is identically 0 and no aging event ever
  becomes due; the drain cannot hang on aging (fixed 12 iterations;
  `promote_aging` pops only due events). Contrary to the tasking assumption,
  the oracle does **not** model aging (sorts by base priority,
  scheduler.rs:5386-5392); the subspace is consistent only because boost ≡ 0
  — any horizon ≥ quantum would diverge spuriously. Aging coverage remains
  with the dedicated aging tests, not this replay. The model-pending-only
  final check is sound by induction from the last op's conservation check
  plus per-tick grant equality.

- **F4 (property mapping vs the demanded list).**
  `no_lost_wakeup`: coded but trigger-unreachable (F1).
  `immediate_terminates`: coded and mutant-killed (F2).
  `no_premature_grant`: no dedicated check; covered only indirectly by
  prod==model grant equality each tick (the oracle shares the reservation
  design, cf. F5). `reservation_conservation`: actually *pending-count*
  conservation (`prod.jobs.len()` vs model Pending count) — the reservations
  map (owner/queue/until) is never compared against the model's, so a leaked
  or mis-owned reservation with correct job counts passes; in-subspace this
  is partially backstopped by F2's loop. `stale_cleanup`: no explicit
  invariant (no assertion that settled state holds no expired reservations /
  bounded stale counters); only incidental. `eventual_grant`: coded as
  F3(ii). The commit message lists four properties; the mapping above should
  be the record of what is and is not locked.

- **F5 (B3R-08 — DESIGN classification correct; claimed trace not minimal).**
  Temporary probe (ModelCompare, cap-1 global+chat, all ops at t0,
  `Complete` = complete oldest InFlight with `NoRequest` refund, removed
  afterwards):
  - `[E,E,C]`: refund wakes the blocked owner (`rearm_reservation_owner`,
    scheduler.rs:1267-1304) → prod=[1] model=[1]. No divergence.
  - `[E,E,E,C]`: job2 parked in the Global queue; refund of job0 grants
    owner job1 on both sides; reservation persists (`until+10s`, qlen=1,
    `owner_in_jobs=false`). No divergence.
  - `[E,E,E,C,C]` (5 ops): second refund (job1) → **prod=[] model=[2]** —
    the B3R-08 signature. At t0+10 prod grants [2] (bounded ≤1-window delay,
    wakeup correctly `At(until)`).
  - `[E,E,E,C,E,C]` (6 ops, the tasked trace): same signature at op#5, the
    extra enqueue merely parks job3. Not minimal under this op semantics.
  Lower bound is 3 enqueues (debit holder, reservation owner, parked job) +
  2 refunds (first transfers the slot to the owner and rearms the hold;
  second frees capacity while the successor is parked) = 5 ops, achieved
  above. If the coordinator's expansion alphabet targeted `Complete`
  differently, its 6-op trace may be shortest in that encoding — but the
  commit/defect entry does not define the encoding, so minimality is
  unsupported as stated; `docs/audit/defects.md` itself makes no minimality
  claim, which is fine. Semantics: refund handling explicitly keeps the
  reservation and parked FIFO intact and wakes only the owner
  (scheduler.rs:2070-2074, 1264-1266); `release_previous_reservation_if_changed`
  (scheduler.rs:1549-1568) releases only on owner re-evaluation under a
  different window, and the cancel path (`remove_waiting` →
  `release_reservation`) is the one that wakes the queue. The oracle instead
  deletes a reservation when its owner grants (scheduler.rs:5447) and creates
  a fresh one for the successor — an oracle simplification, not ground truth.
  Prod behavior is the documented pacing design (bounded delay, correct
  wakeup, no safety/liveness breach); whether a refund should promote the
  parked head trades utilization against overtaking the parked FIFO
  (B3-D02 interaction) — a maintainer decision, correctly registered, not an
  obvious bug. Minor hygiene note for that decision: after the owner grants,
  the reservation's owner pointer is stale (probe: `owner_in_jobs=false`),
  so `rearm_reservation_owner` silently no-ops in exactly the parked-head
  case; making the successor-owner explicit would document the intent
  either way.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt` at HEAD 60cf81d0,
`TMPDIR=$PWD/target/tmp cargo test -p teloxide-core --lib …`. Mutants were
applied locally and reverted with `git checkout` after each run;
`git status` is clean apart from the pre-existing untracked
`scripts/audit_inventory.py` (present before this review, untouched) and
this review file.

| Run | Result |
|---|---|
| Baseline `bounded_model_enumerates_depth6_traces` | PASS (1 test) |
| Baseline scheduler suite (`outbound::scheduler::tests`) | PASS — 110 passed, 2 ignored |
| M1: `until > now` filter in `next_deadline` → bounded replay | **PASS (mutant survives)** |
| M1 → dedicated B3-D01 reproducer | FAIL as expected (`ExternalEvent`) — mutant is live |
| M2: `next_deadline` ≡ `ExternalEvent` → bounded replay | **PASS (mutant survives)** |
| M3: `Immediate` whenever reservations non-empty → bounded replay | FAIL — 4004 traces, shortest `[E, E]` "no progress (queued 0 -> 0)" |
| B3R-08 probe (temporary test, removed) | `[E,E,C]`/`[E,E,E,C]` converge; `[E,E,E,C,C]` diverges prod=[] model=[2]; prod grants [2] at t+10s |
