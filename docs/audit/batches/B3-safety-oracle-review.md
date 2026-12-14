# B3 safety oracle independence (e72c9f42) — independent review

Scope: commit `e72c9f42` only (single file, `crates/teloxide-core/src/outbound/scheduler.rs`,
test-only: +227/−71, one new dedicated test, safety-oracle rewrite). Owner-release
perf (`e19d49a7`) is untouched by this commit and out of scope.
Environment note: the audited worktree (`teloxide-audit-wt`) is shared with a
concurrent parent session that edits `scheduler.rs`/multipart files without
committing. Baseline and mutant evidence below was produced first in the audited
worktree while it was pristine at `e72c9f42` (file md5
`468c1d6f459a901d26116370eb94b078` verified before/after every mutant restore),
and the remaining runs in an isolated detached worktree at exactly `e72c9f42`
(same md5, removed afterwards). Concurrent uncommitted edits in the shared
worktree are not part of this review and were not modified.

## Verdict

**accept-with-notes**

All four maintainer items are substantively delivered inside the safety replay:
(1) drain continues the replay clock (no `base()` reset); (2) the safety replay
no longer instantiates or consults the reference model at all — cancel targets
the oldest journal-pending seq, complete targets the oldest observed prod
grant, capacity is accounted on a test-owned debit ledger fed by observed prod
grants, conservation is by job identity; (3) completions rotate
`NoRequest`/`Success`/`Failed`/`RetryAfter(Global|scope)` with penalty-window
grant assertions. Notes are coverage asymmetries, not correctness defects in
prod code (this commit changes no prod code): rotation branches 3–4
(`RetryAfter`) are *unreachable* at depth 6, so the oracle's penalty coverage
rests entirely on the dedicated tests (which do kill the penalty-drop mutant);
the penalty assert is missing at the Immediate-tick grant site; and the drain
phase still abandons ledger/penalty checking (inherited, low risk at these
bounds). Ledger semantics, expiry boundary, refund-only-`NoRequest`, and the
Global-penalty scope check all match prod exactly (verified against
`complete()`/`admission()`/`RollingWindow::prune`).

## Findings

### F1 (minor, coverage): `RetryAfter` rotation branches are dead at depth 6 — penalty coverage rests on dedicated tests

The rotation `complete_count % 5` (scheduler.rs:6331) has five arms, but arms
3 (`RetryAfter/Global`, :6342) and 4 (`RetryAfter/scope`, :6355) can never
execute in this enumeration. Proof by counting: each *counted* completion
consumes a distinct granted job (`granted_uncompleted.remove(0)`, :6375) and
each such job required a distinct Enqueue op, and each counted completion is
itself a Complete op — so k counted completions need ≥ 2k ops (grants are
automatic at end-of-step). Arm 3 fires on the 4th completion (≥ 8 ops) and arm
4 on the 5th (≥ 10 ops); the enumeration is depth 6 (`enumerate(..., 6)`,
:6523, all prefixes ≤ 6 replayed). Arms 0–2 (`NoRequest`/`Success`/`Failed`)
are reachable (e.g. `E C E C E C`).

Consequences, verified by mutant (see Test runs): dropping `self.penalize(...)`
from prod `complete()` (:2152–2156) leaves `bounded_safety_liveness_full_alphabet`
**passing** — so the commit message's "replay rotation reaches it too rarely"
understates it: it reaches it *never*. The mutant is killed by
`retry_after_penalty_blocks_scope_until_expiry` (:3895, new) — and, not
uniquely, by the two pre-existing pins
`retry_after_completion_penalizes_the_reported_scope` (:3273, chat scope) and
`global_retry_after_from_a_chat_request` (:3302, chat job reporting Global).
Net coverage is sound (all three fail under the mutant), but the safety replay
itself contributes zero penalty coverage, and its `penalized_until` machinery
(:6389–6396) is currently exercised only with an always-empty map. Either
deepen the trace for the rotation (≥ 10 ops for arm 4, ≥ 8 for arm 3) or
document in the test that arms 3–4 are future-proofing for a deeper alphabet.
The doc comment at :3896–3899 already gestures at this; "too rarely" → "never
at depth 6" would be accurate.

### F2 (minor, oracle asymmetry): penalty assert missing at Immediate-tick grants; drain grants unchecked

Grant observation exists at four sites with inconsistent checking:

- main post-op site (:6380–6403): penalty check ✓, debit registration ✓,
  capacity check ✓, unknown-job `Err` ✓.
- Immediate-tick site (:6429–6446): debit registration ✓, capacity check ✓,
  **penalty check ✗**, unknown-job `unwrap()` (panic).
- settled "extra" site (:6460–6468): no registration; any grant is reported as
  lost-wakeup `Err` (so a penalized extra grant still fails, mislabelled).
  The comment "Register observed grants before reporting" (:6462) describes
  registration the code does not do — harmless, but wrong.
- drain site (:6477–6483): `pending.remove` only; no penalty, no capacity, no
  debit registration; unknown job silently ignored (`if let Some`).

The tick-site gap is narrow (main grant pass at the same `now` already ran;
tick grants arise after `next_deadline` pruning, and a penalized candidate
would normally have been blocked in the main pass), but it is a real asymmetry:
a grant that becomes possible only on a tick into a penalized scope would pass
the penalty assert. The drain gaps are benign at current bounds by arithmetic,
not by checking: first drain tick is `now + 10s` > any 5s penalty, and ticks
are a full window apart so at most the global cap-1 debit is live per tick.
This drain blind spot is inherited from `c79d0533` (previous review F4), not
introduced here. Suggested cleanup: one closure/helper
`register_grants(grants, now, check_penalty)` used by main/tick/drain sites
(and an explicit capacity+penalty pass in drain). Not blocking.

### F3 (verified sound): independence from the policy model is complete in the safety replay

No residual model coupling exists in `bounded_safety_liveness_full_alphabet`
(:6238–6530): `ModelCompare`/model types are not referenced, instantiated, or
synchronised anywhere in the function (the pre-e72 `d.model.grant_ready(now)`
sync calls are gone). Hence policy desync cannot affect any safety assert —
there is no second oracle to desync from. Targets come from observed prod
state only:

- Cancel: `pending.iter().min()` (:6320) — minimum seq of the test journal's
  pending set (HashSet iteration order irrelevant to `min`), resolved to the
  prod `JobId` via the journal, `prod.cancel(job, now)`, journal updated.
  If prod `cancel` silently no-ops, the identity check (:6408–6418) catches it.
- Complete: `granted_uncompleted.first()` (:6328) — oldest observed prod grant
  not yet completed through the test (FIFO `Vec`, push on observed grant,
  `remove(0)` on completion). Job/scope come from the journal entry recorded
  at enqueue (:6295/:6312).
- Enqueue bound: `pending.len() >= 3` on the journal set (:6283/:6300),
  replacing the old model count. (Traces hitting the bound return `Ok` and
  truncate — pre-existing bounded-enumeration semantics; every shorter prefix
  is replayed separately by `enumerate`.)

Job identity is sound for the journal's linear scans: prod `JobId`s are a
monotonic counter (`next_job_id`, :697–698), never reused within a scheduler
lifetime, so `find` by `JobId` cannot alias a completed entry.

Two theoretical residues, both unreachable in this harness, noted for
completeness: (a) the identity projection at :6408–6412 uses `filter_map`, so
a hypothetical prod pending job with an unknown id would be silently dropped
from `prod_pending` (main grant site *does* error on unknown ids; prod cannot
fabricate ids without going through the journaled `fifo` enqueue — a
`prod.jobs.len() == prod_pending.len()` conjunct would close it formally);
(b) `granted_uncompleted.remove(0)` runs unconditionally after `prod.complete`
(:6375) with no assert that `prod.in_flight` keys equal the journal's granted
set — a prod `complete()` no-op (job absent from `in_flight`) would be
invisible. In this subspace completion targets are always in-flight (granted
through the test, cancelled only while pending), so neither can fire today.

### F4 (verified sound): ledger, refund, capacity boundary, penalty semantics match prod

- **Debit sources are prod grants only.** Debits are pushed exclusively from
  `prod.grant_ready` outputs at the main (:6399–6402) and tick (:6439–6442)
  sites, each resolving `Grant.job` → journal seq (unknown → `Err`). No model
  events enter the ledger. Weight is uniformly 1 (`meta()` :2555), so a debit
  *count* per scope is exact accounting for the cap-1 subspace
  (`WindowLimit::new(1, win)` global + chat, :6251–6252).
- **Expiry boundary matches prod.** Test counts a debit iff `ts + win > now`
  (:6272). Prod `RollingWindow::prune` (window.rs:26–36) drops events with
  `at <= now - window` ⇔ keeps `at + win > now`. Identical. `can_consume`
  (window.rs:43–46) then gates on `used + weight <= capacity`.
- **Refund only on `NoRequest`.** Test removes the seq's debits only in arm 0
  (:6332–6334, `debits.retain(|(_,_,s)| *s != seq)` — note the third tuple
  field is the seq, despite the stale "(grant instant, ScopeKey, weight, seq)"
  comment at :6262; likewise the journal comment :6258 mentions a weight that
  isn't stored). `Success`/`Failed`/`RetryAfter` keep debits, mirroring prod
  `refund = matches!(completion, NoRequest)` (:2075). Refund-before-grant
  ordering within a step mirrors prod (complete, then `grant_ready`).
  Expired-debit refund is a no-op on both sides.
- **Penalty scope semantics match prod admission.** Test flags a grant iff
  `now < until && (pscope == Global || pscope == scope)` (:6390), where `scope`
  is the granted job's chat. Prod `admission()` checks the Global penalty
  unconditionally for every candidate (:1888–1890) and the Chat penalty only
  for the candidate's own chat (:1916–1919). Global-covers-all ✓, other-chat
  unaffected ✓. (Resource penalties don't exist in this subspace — no
  resource-scoped jobs are enqueued.)
- **`penalized_until.insert` vs prod max.** Prod `penalize` keeps
  `max(old, new)` (:2396–2399); the test overwrites (:6344/:6357). Equivalent
  here: durations are a constant 5s and `now` is monotone non-decreasing, so a
  later insert for the same key always carries a later-or-equal `until`.
  Additionally the test records state nothing between insert and
  `prod.complete` observes, so insert-before-call ordering is immaterial.
- **Tick grants are capacity-checked** (:6444–6446) — same ledger, so a
  double grant surfacing on a tick still fails capacity (only the penalty
  assert is absent there, F2).

Mutant evidence that the ledger is load-bearing and the assert reachable is in
Test runs (mutants B/B2): with prod global-consume dropped, the intact test
ledger fails the replay ("window capacity exceeded (independent ledger)",
7260 traces); removing test-side registration makes the *same* prod mutant
pass. Note on the literal tasked mutant: removing debit registration in the
test *alone* cannot make any assert fail on correct prod — it only weakens the
oracle (and no two-grants-one-window trace exists under correct prod, by
construction of `can_consume`). The compound experiment is the meaningful
form, and it confirms both reachability (depth ≤ 6, shortest reported trace
length 6) and that registration is the load-bearing piece.

### F5 (verified sound): drain clock and tick budget

No `base()` reset remains in the safety replay: `now` is the single
`let mut now = base()` (:6257) carried through ops and drain (:6476
`now += win`); the shadowing reset of the old code is gone. (The *policy*
oracle `bounded_model_enumerates_depth6_traces` still resets `let mut now =
base()` in its drain at :6067 — pre-existing, deliberately unchanged by this
commit per its message "exact-order policy replay unchanged"; both sides there
are reset synchronously. Mentioned only so item (1) is not over-read as
covering that test.) 12 ticks are more than sufficient: journal pending ≤ 3
(:6283/:6300), global cap 1/10s means ≤ 1 grant per drain tick once the
pre-drain debit expires exactly at the first tick boundary (`ts + win == now`
no longer counts), penalties (5s) expire within the first tick, and chat caps
are dominated by the global cap — worst case 3 ticks, budget 12. Terminal
asserts (journal pending empty, `prod.jobs` empty, zero stale reservation
refs, :6485–6496) are unaffected by the clock fix.

### F6 (minor, docs): stale comments in the new test code

- :6258 journal type comment lists a `weight` field that doesn't exist;
  :6262 debit tuple comment lists four fields for a three-tuple and calls the
  seq field "weight". Harmless (weights are uniformly 1 by construction), but
  misleading for the next reader of the refund `retain`.
- :6462 "Register observed grants before reporting" — no registration happens
  before the `Err` return at :6464.
- Commit message "rotation reaches it too rarely" → never at depth 6 (F1).

## Test runs

All runs `TMPDIR=$PWD/target/tmp cargo test -p teloxide-core --lib …` at
pristine `e72c9f42` (md5-verified; first three rows also reproduced in the
audited worktree while pristine). Mutants applied locally, never committed,
and reverted after each run; after every restore the scheduler.rs md5 returned
to `468c1d6f459a901d26116370eb94b078` and `git diff` was empty for that file.

| Run | Result |
|---|---|
| Baseline targeted: `bounded_safety_liveness_full_alphabet`, `bounded_model_enumerates_depth6_traces`, `retry_after_penalty_blocks_scope_until_expiry` | PASS (3/3) |
| Baseline scheduler suite (`outbound::scheduler::tests`) | PASS — 117 passed, 0 failed, 2 ignored (matches commit claim) |
| Baseline penalty pins: `retry_after_completion_penalizes_the_reported_scope`, `global_retry_after_from_a_chat_request` | PASS |
| Mutant A: drop `self.penalize(...)` in prod `complete()` (`RetryAfter` arm) → safety replay | **PASS (survives)** — confirms F1: rotation arms 3–4 unreachable at depth 6 |
| Mutant A → `retry_after_penalty_blocks_scope_until_expiry` (new dedicated) | **FAIL** as required ("penalized scope must not grant before expiry", :3914) |
| Mutant A → the two pre-existing penalty pins | **FAIL** (both) — mutant killed by dedicated coverage, not uniquely by the new test |
| Mutant B (literal): remove test-side `debits.push` at both grant sites → safety replay on correct prod | PASS (survives, necessarily: weakening the oracle cannot falsify it; no double-grant trace exists under correct prod) |
| Mutant B2: drop prod `global_windows.consume` in `grant()` → safety replay, ledger intact | **FAIL** — 7260 safety traces; first/shortest reported: `op#5 EnqueueCriticalChat2 in [EnqueueNormalChat1 ×4, Tick10, EnqueueCriticalChat2]: window capacity exceeded (independent ledger)` — capacity assert is reachable and fires on observed prod grants |
| Mutant B + B2 compound: prod consume dropped **and** test debit registration removed → safety replay | **PASS** — proves test-side registration is load-bearing for the capacity assert |
| Clippy `-p teloxide-core --all-targets -- -D warnings` | PASS (clean) |
| Post-restore targeted suite | PASS (3/3), md5 back to pristine `468c1d6f…`, diff empty |

Final: **accept-with-notes**
