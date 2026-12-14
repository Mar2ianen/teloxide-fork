# B3R-08 fix review — commit 8ce1fb3f

Subject: `fix(outbound): B3R-08 refund recomputes reservation deadline without
breaking owner protection`. The commit adds the post-refund deadline recompute
to `rearm_reservation_owner`, the regression test
`refund_releases_reservation_for_queued_head_immediately`, and test-oracle
adjustments in the bounded randomized replay. Reviewed at worktree
`/home/chechulin/Projects/teloxide-audit-wt` HEAD (docs child 626d88c1 of
8ce1fb3f at review start); `crates/teloxide-core/src/outbound/scheduler.rs` is
byte-identical between 8ce1fb3f and HEAD throughout (`git diff 8ce1fb3f HEAD`
for that file is empty), so all line references are to the reviewed code.

Maintainer rules for B3R-08: a refund invalidates deadlines derived from the
refunded debit; if the reservation owner fits it proceeds; if it does not fit,
owner protection is preserved with the recomputed deadline; if the owner is
gone, the deadline is recomputed from the FIFO head. FIFO/priority policy
(B3-D02) must not change.

## Verdict

accept-with-notes

The canonical maintainer rules are satisfied: the live-owner fits case is left
to the pre-existing wake path, the live-owner still-blocked case shrinks (or
recomputes) the held window's deadline without promoting the queued head ahead
of the owner, and the gone-owner case (granted job owner, or lane removed at
completion) pulls the deadline to the recomputed earliest fit of the live FIFO
head. The dedicated regression test passes and is killed by disabling the
recompute locally (mutant below). Notes are non-blocking: one narrow residual
case (gone owner + cancelled queue front) keeps a bounded stale deadline
(F4, probe-confirmed), the `owner = None` early return is unreachable today
but fragile (F2), the code comment claims "never extend" without enforcing it
for a changed lane head (F5), and the live-owner still-not-fitting branch has
no dedicated pin (F6).

## Findings

- **F1 (core semantics verified).** In `rearm_reservation_owner`
  (scheduler.rs:1267-1360), called per refunded window from `complete`
  (scheduler.rs:2126-2131):
  - Live owner, fits now: `earliest_for` returns `Some(now)`
    (scheduler/window.rs:85-88; `WindowSet::earliest_for` folds from `now`,
    window.rs:202-207), so the `filter(|u| *u > now)` at scheduler.rs:1318
    drops it and `until` is untouched. Correct: the wake below
    (scheduler.rs:1328-1359) pushes the owner candidate, admission exempts the
    owner from the reservation gate (scheduler.rs:1868-1874), capacity passes,
    and `rearm_reservations` rearms the queued head after the owner's fresh
    debit (scheduler.rs:1528-1557). Pulling `until` to `now` here would
    promote the queued head ahead of the owner on the next tick, which the
    code correctly avoids; pinned by
    `no_request_refund_preserves_weighted_reservation_owner` (scheduler.rs:3153).
  - Live owner, still not fitting: `until` is set to the recomputed
    `earliest_for` for the owner's weight in the refunded window only
    (scheduler.rs:1299-1320). For a fixed-weight `Job` owner a refund only
    removes a debit, so the recomputed instant is monotonically no later than
    the pre-refund one. Protection is preserved: queued consumers stay parked
    behind the reservation until the (possibly earlier) deadline.
  - Gone owner (`owner_live == false`, scheduler.rs:1283-1297): weight comes
    from the queue front. Missing window set (idle-pruned in `complete`,
    scheduler.rs:2100-2124) sets `until = now` (full capacity);
    present set sets `until = max(earliest_for(head), now)`, correctly capping
    past instants from expired-but-unpruned history (window.rs:81-84). This is
    the branch the regression's second half pins: granted owner `b` is dead in
    `jobs`, its refund recomputes from queued head `c`, `next_deadline` is
    `Immediate`, and `c` grants on the same tick (scheduler.rs:3801-3806). If
    `earliest_for` is `None` (weight above capacity) the deadline is left
    stale; pending weights above global/chat capacity are rejected at
    enqueue/`set_limits` (scheduler.rs:2193-2199), so this is not reachable
    for a live head through the ordinary windows.
  - Scope is per-refunded-window: only windows whose debit the refund actually
    removed enter `refunded_windows` (scheduler.rs:2089-2124), and each call
    recomputes only that window's set. Other windows' deadlines remain valid
    because their debits are unchanged. A transient earlier-than-true
    `next_deadline` between `complete` and the next `grant_ready` is benign:
    the wake + admission re-evaluation re-blocks with the cross-window max or
    releases the old reservation (see F3).

- **F2 (`owner = None` early return: no reachable hole today, latent
  fragility).** The prompt's concern is real as code reading:
  scheduler.rs:1268-1271 returns before any recompute when
  `reservation.owner` is `None`, so the gone-owner branch never runs for an
  ownerless reservation. It is not reachable in production today: the only
  `Reservation` constructor is the transient `or_insert_with` at
  scheduler.rs:1686-1689, and the same `Blocked` arm immediately overwrites
  `owner = Some(reference)` because the guard includes
  `reservation.owner.is_none()` (scheduler.rs:1690-1696). No other code assigns
  `reservation.owner` (the only assignment is that `Some(...)`); release paths
  remove the whole entry (`release_reservation`, scheduler.rs:880-896;
  `promote_reservations`, scheduler.rs:1488-1490) and `set_limits` drops all
  reservations wholesale (scheduler.rs:2262-2267) rather than clearing owners.
  The early return also correctly absorbs "no reservation for this refunded
  window" (e.g. a Global refund with no Global hold). Hardening suggestion
  (non-blocking): if a future constructor ever creates a persistent ownerless
  reservation with a queue, treat `None` as gone-owner instead of returning,
  so the recompute cannot be silently skipped.

- **F3 (cross-window counterexample examined: correct, via pre-existing
  wake/reblock).** Scenario: the refund frees the global window, the live
  owner is still blocked by its chat window with a far deadline, and the
  global `until` was derived from the refunded debit. Recompute for Global:
  owner fits globally now, `earliest_for == now`, the `> now` filter leaves
  the stale global `until` untouched (scheduler.rs:1317-1320). This is
  correct, not a shortcut for the queued head, because parked consumers are not
  in the candidate heap and `promote_reservations` only fires at
  `until <= now`. The wake pushes the owner; admission exempts it
  (scheduler.rs:1869-1871), global now passes, chat still fails, so it
  re-blocks reserving `Chat`. `release_previous_reservation_if_changed`
  (scheduler.rs:1605-1624, invoked at scheduler.rs:1683) sees the owner moved
  Global→Chat, `release_reservation` deletes the global entry and pushes every
  parked reference in the same tick (scheduler.rs:885-895), and the parked
  other-chat consumer then passes its own windows and grants. The owner does
  not proceed (its chat is still closed), so no priority inversion occurs.
  Pinned by `no_request_refund_releases_cross_window_reservation_on_reblock`
  (scheduler.rs:3197), which passes. Under the recompute-disabled mutant this
  test still passes (see Test runs): the pin covers the pre-existing
  wake/reblock mechanism, as expected — the recompute is not load-bearing for
  the fits-now case by design (F1).

- **F4 (residual, low — gone owner + cancelled queue front keeps a bounded
  stale deadline; probe-confirmed).** The gone-owner weight is taken from
  `reservation.queue.front()` only (scheduler.rs:1290-1296). If that front
  reference is dead (parked job cancelled via `remove_waiting`, which marks
  `stale` but leaves the queue entry, scheduler.rs:920-924),
  `reference_weight` returns `None` (scheduler.rs:2497-2510) and the whole
  recompute is skipped, even when a live job sits behind the dead front.
  Temporary probe (run locally, then restored; not committed): regression
  trace extended — after `b` (granted owner) and queued `[c]`, enqueue `d`
  (parks behind `c`), cancel `c`, refund `b`. Result on this commit:
  `next_deadline(t0)` is `At(t0+10s)`, not `Immediate`, and
  `grant_ready(t0)` is empty, although chat capacity is fully refunded and
  live head `d` fits. At `t0+10s` `promote_reservations` drops the dead front
  and `d` grants. So the effect is a bounded latency delay (until the stale
  expiry), never a lost wakeup, incorrect grant, or FIFO inversion. The same
  front-only pattern pre-exists in `rearm_reservations`
  (scheduler.rs:1531-1535). Suggested follow-up (non-blocking for this
  commit): when choosing the recompute head, scan for the first alive
  reference (mirroring the dead-front drop loop in `promote_reservations`,
  scheduler.rs:1466-1472) instead of only `.front()`.

- **F5 (Lane owner: correct in the reachable traces; "never extend" comment
  is stronger than the code).** `owner_live` for `CandidateRef::Lane` is
  `lanes.contains_key` (scheduler.rs:1285) and the weight is the current lane
  head's via `reference_weight` (scheduler.rs:2504-2509) — including the
  successor head after the previous head was granted. Two reachable shapes
  were traced and probe-verified: (a) lane empty at completion — `complete`
  removes the idle lane before the refund loop (scheduler.rs:2073-2085), so
  the owner takes the gone-owner branch from the FIFO head, symmetric to a
  granted `Job` owner; (b) successor pending — the lane-released successor is
  pushed before the refund loop (scheduler.rs:2074-2077), the live-owner
  fits-now filter leaves `until` untouched, and the successor bypasses the
  reservation gate as owner and grants before the queued head, after which
  `rearm_reservations` repaces the queue. Temporary probe `b → b2 → c` over
  two refunds passed with exactly that order and an `Immediate` deadline for
  `c` after the second refund. Caveat: the comment at scheduler.rs:1274-1276
  claims "never extend", but scheduler.rs:1318-1319 assigns any future
  recomputed instant unconditionally. For a fixed-weight `Job` owner this
  cannot extend (F1); for a lane whose head changed to a heavier successor
  it can extend the queued head's wait to the successor's earliest fit. That
  extension is semantically defensible (protection follows the actual current
  head; the successor itself is unaffected via the owner exception), so this
  is a comment-accuracy note for the maintainer, not a behavior defect.

- **F6 (coverage note: live-owner still-not-fitting branch unpinned).** No
  committed test exercises a partial refund where the live owner still does
  not fit the refunded window and its deadline must move earlier to the
  recomputed value. The mutant run confirms the two older refund tests pass
  with the recompute disabled (F3); only the new regression's gone-owner
  `Immediate` assertion kills the mutant. The branch is verified by code
  reading (F1) and the full suite is green, so this is a non-blocking
  suggestion: add a partial-refund scenario (owner weight above the remaining
  capacity after one of two staggered debits is refunded) asserting the
  shrunken `until`/`next_deadline`.

- **F7 (bundled test-oracle weakening, low).** The commit also drops the
  `reservations.is_empty()` drain assertion in the bounded replay, keeping
  only the queued-refs sum (scheduler.rs:5975-5984), with a comment that empty
  entries may linger until the next promotion tick. That is plausible (an
  expired entry is removed by the next `promote_reservations`), and ref-leak
  detection via queue lengths is retained. Stricter alternative for a
  follow-up: assert every remaining entry is expired (`until <= now`) rather
  than asserting nothing about the map, since a future-dated empty entry
  would park new arrivals until its deadline.

- **F8 (scope).** The diff touches only `scheduler.rs`: no admission ordering,
  candidate-heap priority, or queue-succession changes, so B3-D02
  priority/FIFO succession is untouched, as required. `complete` stays out of
  the bounded alphabet with the divergence class documented in-code
  (scheduler.rs:5828-5834) and in the commit message — consistent with the
  maintainer rule. No Lean files are in the commit; the wakeup/deadline
  computation sits outside the OutboundScheduler spec model per the corrected
  B3-D01 disposition, and no proof boundary is claimed here.

## Test runs

All cargo runs used
`TMPDIR=/home/chechulin/Projects/teloxide-audit-wt/target/tmp`, package
`teloxide-core`, worktree `/home/chechulin/Projects/teloxide-audit-wt`.

- PASS — `refund_releases_reservation_for_queued_head_immediately`
  (`cargo test -p teloxide-core --lib <name>`): ok, including the
  second-refund `Immediate` assertion for the queued head.
- PASS — `no_request_refund_preserves_weighted_reservation_owner`: ok
  (owner protection preserved; parked HIGHEST light job does not overtake).
- PASS — `no_request_refund_releases_cross_window_reservation_on_reblock`:
  ok (global reservation released on reblock, parked chat3 job grants).
- PASS — scheduler suite `cargo test -p teloxide-core --lib outbound::scheduler::`:
  112 passed, 0 failed, 2 ignored (matches the commit claim).
- PASS — clippy `cargo clippy -p teloxide-core --all-targets -- -D warnings`:
  exit 0, no warnings. (Package-scoped as requested; workspace clippy NOT RUN
  in this review due to unrelated concurrent work in the worktree.)
- FAIL as expected (mutant killed) — recompute disabled locally by shadowing
  `weight` to `None` in `rearm_reservation_owner` (scheduler.rs:1298 area;
  the recompute block's only assignments become unreachable). Dedicated
  regression FAILED: panicked "expected Immediate after refund releases
  queued head, got At(…)" at the second-refund assertion
  (scheduler.rs:3805 pre-restore numbering). The weighted-owner and
  cross-window tests still passed under the mutant (expected per F1/F3 —
  they pin the wake path, not the recompute). Mutant fully restored with
  `git checkout`; `git status` for scheduler.rs clean, no marker remains.
- Probe (temporary, restored, not committed) — dead queue front (F4):
  with queue `[cancelled c, d]` and granted owner `b` refunded,
  `next_deadline(t0)` was `At(t0+10s)` and `grant_ready(t0)` empty, while
  `grant_ready(t0+10s) == [d]`: bounded delay confirmed.
- Probe (temporary, restored, not committed) — Lane owner with pending
  successor (F5): refunds walked `b → b2 → c` with `c` granted on an
  `Immediate` deadline after the second refund: PASS.
- NOT RUN — Lean formal gate (no Lean change in the commit; boundary per F8),
  `cargo fmt --check`, workspace-wide clippy/tests (out of the requested
  scope; unrelated concurrent storage changes were present in the worktree
  during review and were not touched).

**Final: accept-with-notes**
