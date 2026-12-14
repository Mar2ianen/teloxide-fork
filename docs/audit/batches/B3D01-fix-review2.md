# B3-D01 fix review 2 — commit af86f32d

Subject: `test(outbound)+docs: natural-rearm regression for B3-D01 + Immediate
doc drift fixes` (follow-up to 3d3e0190, reviewed in
`docs/audit/batches/B3D01-fix-review.md`). Adds the permanent natural-transition
test `expired_reservation_rearm_wakes_immediately_for_fitting_queued_job`
(scheduler.rs:3673-3715), corrects `Immediate` wording in types.rs, actor.rs
and `docs/OUTBOUND_SCHEDULER.md`, and corrects the Lean disposition in the
commit message. This review was run at worktree HEAD b9270c11, a docs-only
child of af86f32d (defects registry line only); the reviewed code/doc files are
byte-identical between af86f32d and HEAD.

## Verdict

accept-with-notes

The permanent test is the same natural scenario as the reviewer's temporary
reproducer (filler 10 / heavy 6 / parked 2+2, expiry-tick rearm stranding the
second queued job): post-fix it passes, and with the pre-fix `until > now`
filter restored locally it fails with `ExternalEvent` and a stranded queue of
length 1. The doc fixes remove the old "Immediate never occurs / invariant
breach" claims and are accurate for the B3-D01 rearm path. Notes are
non-blocking: the word "only" in OUTBOUND_SCHEDULER.md:225 is overbroad
(retained-empty reservation case, F3), the surgical test's comment still
claims an actor-faceable drain state that review 1 disproved (F4), and the
natural test's membership assertions are looser than the reviewer's
intermediate asserts (F2). The Lean disposition correction is in place (F5).

## Findings

- **F1 (permanent test = reviewer's scenario, natural transitions only).**
  Parameter-for-parameter it matches the temporary reproducer from review 1:
  global capacity 10; filler weight 10 granted at `t0`; heavy weight 6 plus
  two parked jobs weight 2 enqueued at `t0` with `grant_ready(t0)` empty
  (heavy blocked/reserving, both light jobs parked behind it); at
  `t1 = t0 + window` one `grant_ready(t1)` grants the heavy head (and the
  first parked job) and rearms the reservation for the remaining queued job
  with `until == t1`; `next_deadline(t1)` must be `Immediate`; the next tick
  grants the stranded job (scheduler.rs:3692-3714). Setup uses only
  `fifo`/`grant_ready` — no direct manipulation of blocked/aging/reservation
  state (the sole direct read is `s.reservations` in the panic message).
  The only differences from the temporary version are immaterial or
  assertion-level: the window is 10s instead of 60s (same weights, same
  `t1 = t0 + window` relation), and the reviewer asserted intermediates
  (owner, queue contents, `until <= t1`, exact second job) where the
  permanent test asserts membership instead (F2). The mechanism is the
  documented one: `earliest_for` returns `Some(now)` for an already-fitting
  head (scheduler/window.rs:86-88), `rearm_reservations` clamps with
  `.max(now)` (scheduler.rs:1498), and `next_deadline` considers the deadline
  unconditionally so `earliest <= now` yields `Immediate`
  (scheduler.rs:2398-2402).

- **F2 (note — natural test assertions are loose but the B3-D01 pin is
  exact).** `grants.contains(&heavy)` (scheduler.rs:3701) and
  `rest.contains(&p1) || rest.contains(&p2)` (scheduler.rs:3711-3714) do not
  pin grant order, the identical stranded job, `until == t1`, or queue
  `[p2]` after the `t1` pass, so an order-inversion or
  wrong-job-granted regression on the immediate tick would pass. What matters
  for B3-D01 is pinned exactly, however: the `match` on `next_deadline`
  panics on anything but `Immediate`, and under the mutant (below) that panic
  prints `grants=[JobId(1), JobId(2)]` (heavy + first parked) and
  `reservations=[(Instant {…}, 1)]` — empirically confirming the stranded
  length-1 queue. Suggested tightening (non-blocking): assert the exact
  grant set at `t1`, `until == t1` and queue `[p2]` after the pass, and
  `rest == [p2]`.

- **F3 (doc drift fixed in substance; one residual overstatement).** The old
  claims ("after a `grant_ready` pass `Immediate` never occurs", "invariant
  breach") are gone from all three locations (no remaining matches in
  `crates/teloxide-core/src/outbound/` or `docs/OUTBOUND_SCHEDULER.md`):
  - types.rs:681-685 — fitting head ⇒ `earliest_for = Some(now)`
    (window.rs:86-88), rearm sets `until = max(…, now) = now`
    (scheduler.rs:1498); the doc's `until <= now` is true (it equals `now`)
    and the unconditional `consider` + `<= now → Immediate` mapping
    (scheduler.rs:2398-2402) is as described.
  - actor.rs:1267-1271 — for the rearmed case each `Immediate` tick strictly
    progresses: `promote_reservations` drops stale fronts and pops exactly
    one live head (scheduler.rs:1410-1424) or removes the reservation when
    the queue is empty (scheduler.rs:1426-1433). The timer mapping to
    `Instant::now()` (actor.rs:1272) and the grant-then-deadline ordering
    (actor.rs:1257-1262) are unchanged and correct.
  - OUTBOUND_SCHEDULER.md:225-227 and :348-353 — the rearm-path description
    and "one productive promotion per such tick, never a busy loop" match the
    code for the B3-D01 case.
  Residual note: ":225 `Immediate` occurs **only** when a reservation rearmed
  for an already-fitting queued job…" is overbroad. Review 1 F3 documented
  the retained-empty case: when `promote_reservations` pops the sole head,
  `remove` stays false and the now-empty reservation is kept
  (scheduler.rs:1432-1436) with `until <= now`, so the same post-grant
  `next_deadline` also returns `Immediate` for one cleanup tick (removed by
  the next promote, scheduler.rs:1426-1433) — no rearmed fitting job involved.
  The other three formulations are non-exclusive and do not contradict the
  code, they only omit this empty-queue tick. Suggest dropping "only" at
  :225 (or adding "or a just-drained reservation awaiting cleanup");
  wording-only, no behavioral risk.

- **F4 (surgical contract test retained, distinct purpose; stale comment).**
  `next_deadline_wakes_immediately_for_expired_reservation_with_parked_jobs`
  (scheduler.rs:3622-3671) is unchanged and passes (in the scheduler suite
  below). It is not a senseless duplicate of the natural test: it isolates
  the reservation as the only wakeup source, expires it by surgery, and
  queries `next_deadline` *before* any grant pass at `t1` on a chat window —
  pinning the `next_deadline` contract layer (unconditional `consider`,
  scheduler.rs:2399) independently of the rearm precondition, while the
  natural test pins the actor-observable production path. Residual note: its
  comment (scheduler.rs:3647-3650, "the state the actor can face after the
  owner drained through other paths") repeats the reachability claim review 1
  F2 disproved for that exact surgical state; now that the natural test
  covers the actor path, suggest rewording the comment to the
  contract-isolation rationale. Non-blocking.

- **F5 (Lean disposition correction — closed).** The af86f32d commit message
  explicitly withdraws the 3d3e0190 alignment claim: the OutboundScheduler
  Lean spec has no reservation/deadline/wakeup model, no alignment is claimed
  for the wakeup computation, and state-machine tests are the evidence. No
  Lean files are changed by af86f32d and no new Lean claim appears in the
  edited docs/code. (The child commit b9270c11 records the same disposition
  in the defects registry.)

- **F6 (scope hygiene, minor).** af86f32d also commits
  `docs/audit/batches/B6R01-fix-review2.md` (the previously untracked B6
  review noted in review 1) alongside the B3-D01 changes, plus review 1
  itself. Docs-only, no effect on this verdict, but the unrelated batch file
  rides in a B3-D01 commit.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt` at HEAD b9270c11
(code/doc files of af86f32d unchanged, see header),
`TMPDIR=/home/chechulin/Projects/project-thessa/target/tmp`.

| Check | Command | Result |
|---|---|---|
| Permanent natural test (post-fix) | `cargo test -p teloxide-core --lib outbound::scheduler::tests::expired_reservation_rearm_wakes_immediately_for_fitting_queued_job -- --exact` | PASS (1 passed) |
| Mutant control: pre-fix filter restored locally (`if reservation.until > now { consider(…) }` at scheduler.rs:2399, uncommitted) | same command | FAIL as required — panic at scheduler.rs:3706: `expected Immediate after rearm with fitting queued jobs, got ExternalEvent (grants=[JobId(1), JobId(2)], reservations=[(Instant {…}, 1)])` |
| Scheduler suite (includes surgical contract test + permanent natural test) | `cargo test -p teloxide-core --lib outbound::scheduler` | PASS (110 passed, 0 failed, 2 ignored) |
| Clippy | `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings` | PASS |
| Format | `cargo fmt -p teloxide-core -- --check` | PASS |

Restoration: the mutant was reverted with `git checkout --` on
`scheduler.rs`; sha256 `bb72ca84996dc75b5a9878a189405d2cc84d79c03b971a62def258ba40b8a328`
before and after, `git diff` empty for that file, and the scheduler suite was
run after restoration. The pre-existing untracked file
(`scripts/audit_inventory.py`) was present before this review and was not
touched. No commits made; the only file written by this review is this one.
