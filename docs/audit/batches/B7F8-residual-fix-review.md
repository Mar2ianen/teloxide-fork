# B7F8 residual fix review — commit c6150905

Subject: `fix(storage+scheduler): F8 suspended-op coverage + B3R-08
ownerless/stale-head recompute`. Independent review of the two
accept-with-notes residuals from `B3R08-fix-review.md` (8ce1fb3f:
`owner = None` early return; gone owner + cancelled queue front) and
the suspended-op edge from the F8 storage reviews. Reviewed at HEAD
`c6150905ed71fa7cec0ba84f01d319f301dd177e` in worktree
`/home/chechulin/Projects/teloxide-audit-wt`. Method: full diff
re-read, production-path census in current sources, the named suites
and clippy, the prescribed local `lock_active` mutant, and one extra
local front-only mutant for the new scheduler test (both mutants
uncommitted and restored byte-identical, md5-verified).

## Verdict

accept-with-notes

Both residuals are closed for the demonstrated cases. On the
scheduler side, `rearm_reservation_owner` no longer early-returns on
`owner = None`, the gone-owner weight comes from the first queued ref
with a live weight (`find_map`, so a cancelled `Job` front is
skipped), and the new regression test fails under a front-only mutant
while the pre-existing regression still passes. On the storage side,
`sqlite_suspended_op_fails_typed_after_owner_drop` deterministically
isolates the `closed` check in `lock_active`: the op upgrades its
`Weak` handle and suspends on the held state mutex, the owner drops,
and the op fails typed on lock acquisition; removing the `closed`
check locally makes the test fail exactly as prescribed (op executes
`Ok`). Suites and clippy match the commit claims (scheduler 113/113,
storage 61/61, clippy clean). Notes are non-blocking: a persistent
ownerless reservation is unreachable in production today, so the new
scheduler test is necessarily surgical hardening rather than a
production reproducer (Finding 2); for `Lane` refs,
`find_map(reference_weight)` can still skip a lane whose pending head
is stale while a successor is live (Finding 3, Low); and the new test
pins the `set_missing` branch, not the present-set branch (Finding 4,
Low coverage).

## Findings

- **F1 (core fix verified, `Job` refs).** `rearm_reservation_owner`
  (scheduler.rs:1267-1364):
  - The `owner = None` early return is gone. `owner` is now
    `Option` throughout: `owner_live = false` for `None`
    (scheduler.rs:1283-1287), and the wake step is a no-op for `None`
    (scheduler.rs:1331-1332). The conflation with "no reservation for
    this window at all" is safe: if the reservation is absent, the
    weight lookup `self.reservations.get(window)` is `None`
    (scheduler.rs:1293-1299), so no deadline is touched and nothing
    panics. A Global refund with no Global hold (exercised by the new
    test, F2) takes exactly this path.
  - Gone/absent owner weight is now
    `queue.iter().copied().find_map(reference_weight)` instead of
    `queue.front().and_then(reference_weight)` (scheduler.rs:1293-1299).
    For `CandidateRef::Job`, `reference_weight` is `Some` iff
    `jobs.contains_key` (scheduler.rs:2507), i.e. precisely "live",
    so the first live queued `Job` wins and cancelled/granted fronts
    are skipped. Promotion still owns dropping the dead fronts
    (scheduler.rs:1470-1476); the recompute only reads weights, so
    FIFO order is unchanged. (For `Lane` refs there is a narrower
    divergence — F3.)
  - `until` assignment branches (scheduler.rs:1319-1329) are correct
    by reading: live owner keeps the pre-existing
    shrink-only-to-a-future-instant rule; ownerless/gone owner with a
    missing (idle-pruned) window set sets `until = now` (full
    capacity, scheduler.rs:1324-1325); present set sets
    `until = max(earliest_for(weight), now)` (scheduler.rs:1326-1327),
    capping past instants from expired-but-unpruned history. The
    `earliest_for == None` (weight above some window's capacity)
    sub-case leaves `until` stale, but live queued weights above
    capacity are rejected at enqueue/`set_limits`, so this is not
    reachable for a live head — unchanged from the 8ce1fb3f review.
    Global always takes the present-set route (`set_missing = false`,
    scheduler.rs:1303), which is correct because `global_windows`
    always exists.

- **F2 (new scheduler test: honestly surgical, discriminating).**
  `refund_recomputes_ownerless_reservation_from_live_queue_head`
  (scheduler.rs:3814-3847) builds almost all state through the real
  API: `a` grants, `b` reserves as owner, `c`+`d` park in the Chat
  reservation queue (asserted via the empty `grant_ready`), and
  `c` is cancelled through the real `cancel()`/`remove_waiting`,
  which increments `reservation.stale` and removes `c` from `jobs`
  while leaving its queue entry in place (scheduler.rs:920-924,
  :936) — so the `[cancelled c, d]` queue front is a
  production-reachable shape, not a hand-built queue. The
  `until > t0` precondition is asserted before the refund
  (scheduler.rs:3837), so the test cannot pass vacuously on an
  already-due deadline.
  - The one surgical step is `owner = None`
    (scheduler.rs:3836), and it is unavoidable as a production
    reproducer: the census confirms the B3R-08 review's F2 — the
    only `Reservation` construction is the transient
    `or_insert_with(Reservation { owner: None, .. })`
    (scheduler.rs:1692), immediately overwritten with
    `Some(reference)` because the guard includes
    `reservation.owner.is_none()` (scheduler.rs:1694-1696); the only
    other `owner =` assignment in the file is the test itself. So a
    persistent ownerless reservation is unreachable today; the test
    pins the hardened branch against a future constructor that
    creates one, using a single field assignment on otherwise
    production-shaped state. The commit message ("crafts ownerless +
    stale-front state") describes this accurately and does not claim
    a production-reachable trace. Info-level honesty note, not a
    defect.
  - The refund path exercised is `complete(a, NoRequest, ..)`:
    the Chat window set is refunded and idle-pruned inside
    `complete` (scheduler.rs:2104-2114) *before* the per-window
    `rearm_reservation_owner` calls (scheduler.rs:2130-2134), so the
    Chat recompute takes the `set_missing` branch and sets
    `until = t0` exactly; the assertions pin both `until == t0` and
    `next_deadline == Immediate` (scheduler.rs:3841-3845). The
    Global rearm in the same `complete` (no Global reservation)
    simultaneously covers the absent-reservation `owner = None`
    no-op from F1. The test deliberately does not assert a grant
    outcome under the surgically ownerless state (where `b`'s
    blocked-heap node and the broken owner protection would make
    grant order a murky contract); `until`/deadline is the recompute
    contract, and that is what is pinned.
  - Discriminating power was verified locally: reverting the
    weight lookup to the pre-fix front-only form makes this test
    FAIL (`until` stays at `t0 + 10s`) while
    `refund_releases_reservation_for_queued_head_immediately` still
    passes (Test runs). The test kills exactly the mutant class it
    was written for.

- **F3 (Low, by reading — `Lane` stale pending-head sub-case of
  "first LIVE").** `find_map(reference_weight)` is "first live" for
  `Job` refs, but not quite for `Lane` refs: `reference_weight(Lane)`
  takes `pending.first()` only (scheduler.rs:2508-2512), whereas
  liveness elsewhere is `pending.iter().any(live)`
  (`reference_alive`, scheduler.rs:2493-2495; promotion relies on
  the any-live rule, scheduler.rs:1467-1469). A lane parked in a
  reservation queue (`Reserved` arm pushes the `Lane` ref,
  scheduler.rs:1710-1712) whose head job is then cancelled keeps the
  stale entry at `pending.first()` — `remove_waiting` does not drain
  lane pending for a non-blocked-heap lane (scheduler.rs:939-977) —
  and `reference_weight` returns `None` despite a live successor, so
  `find_map` skips the lane and computes `until` from the *next*
  queued ref. Effects are bounded and safe: admission rechecks all
  windows before granting, so a too-early `until` produces only a
  spurious wake/re-block and a too-late `until` a bounded delay
  until the next ref's earliest fit — never a wrong grant, lost
  wakeup, or FIFO inversion. The pre-existing front-only pattern in
  `rearm_reservations` (scheduler.rs:1536-1539) has the same
  `pending.first()` behaviour and is untouched by this commit.
  Suggested follow-up (non-blocking): when selecting the recompute
  head, filter by `reference_alive` first and take the lane weight
  from the first *live* pending job (mirroring the stale-head drain
  in `push_lane_head_candidate`, scheduler.rs:1143-1149). Not probed
  with a runtime scenario in this review; stated from the two
  functions' definitions.

- **F4 (Low, coverage — present-set branch not pinned by the new
  test).** As traced in F2, the new test's Chat set is idle-pruned
  before rearm, so it pins the `set_missing` branch
  (scheduler.rs:1324-1325). The present-set branch
  (`until = max(earliest_for, now)`, scheduler.rs:1326-1327) —
  reached when other debits keep the refunded window's set alive —
  is logically unchanged from 8ce1fb3f except for the weight source,
  and is verified by reading (F1); the same is true of the
  pre-existing regression, which also ends in an idle-pruned set.
  A partial-refund scenario asserting a shrunken future `until`
  (the still-not-fitting live-owner case noted in the prior review,
  or a gone-owner case with a surviving co-chat debit) would close
  this. Non-blocking: full scheduler suite is green and the branch
  arithmetic is three lines that were already reviewed.

- **F5 (suspended-op test verified sound; upgrade-before-block is
  genuinely isolated).** `sqlite_suspended_op_fails_typed_after_owner_drop`
  (sqlite_v2.rs:1169-1205):
  - Upgrade happens before the block, by construction:
    `SqliteTx::put` downgrades at future creation and upgrades at
    first poll, then calls `lock_active`
    (sqlite_v2.rs:528-533). The test holds the `TxState` mutex
    externally via `inner_for_test` (sqlite_v2.rs:1182-1183),
    manually polls the op once and asserts `Poll::Pending`
    (sqlite_v2.rs:1187-1190). `Pending` proves the upgrade succeeded
    (a failed upgrade is `Ready(Err)`) and that the future suspended
    inside `lock_active`'s lock await with the upgraded strong
    `TxState` retained in its frame — so after `drop(tx)`
    (sqlite_v2.rs:1191) the op can fail *only* via the `closed`
    check under the mutex (v2.rs:197-200): the inner `Arc` is still
    alive (future frame + the test's own clone) and the guarded
    transaction is still `Some`. This is exactly the pre-admission
    suspension edge the prior reviews left open, and the earlier
    unpolled-future tests cannot cover it because there the upgrade
    itself fails first.
  - Ordering is deterministic: manual poll with a noop waker on the
    current-thread runtime, no sleeps; `drop(tx)` runs
    `SqliteTx::drop` → `state.close()` (sqlite_v2.rs:436-440 →
    v2.rs:180-182, SeqCst store, no lock needed) while the op is
    queued on the mutex; only then are the holder guard and test
    clone dropped (sqlite_v2.rs:1192-1193), so the resumed
    `lock_active` acquires the mutex and observes `closed`.
  - Pool recovery is honestly sequenced: the pool is
    `max_connections(1)` (`open_pool1`, sqlite_v2.rs:1067-1069).
    Unlike the sibling unpolled-future test
    (`sqlite_dropped_owner_releases_connection_despite_retained_op`),
    this test does *not* assert `begin` before the suspended future
    resolves — correctly, since the already-upgraded future holds a
    strong handle. Awaiting consumes the future, releasing its
    handle; the sqlx transaction then drops with the last clone and
    queues rollback before pool reuse. `begin` within 2 s and the
    original `base` value afterwards (sqlite_v2.rs:1196-1202)
    confirm both connection release and that the escaped put never
    executed. The prescribed mutant (below) confirms the test's
    pass depends solely on the `closed` check.

- **F6 (scope).** Production changes are confined to
  `rearm_reservation_owner` plus the new scheduler test
  (`scheduler.rs`) and the new storage test (`sqlite_v2.rs`); the
  third file is the registration of the prior `B3R08-fix-review.md`.
  No admission-ordering, candidate-heap priority, queue-succession,
  or `lock_active` changes, so B3-D02 FIFO/priority policy and the
  F8 admission design from 4763aabe are untouched, as required. No
  Lean files are in the commit and no proof claim is made; the
  scheduler deadline recompute remains outside the OutboundScheduler
  spec model per the corrected B3-D01 disposition, and the storage
  change is a test only.

## Test runs

All in `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp`. Mutants were local-only, uncommitted, and
restored byte-identical (md5-verified below); after restore
`git diff` is empty and `git status` shows only the pre-existing
untracked `scripts/audit_inventory.py` (present before this review)
plus this report.

| Run | Result |
|---|---|
| `cargo test -p teloxide-core --lib -- refund_recomputes_ownerless_reservation_from_live_queue_head refund_releases_reservation_for_queued_head_immediately` | **PASS** 2/2 |
| `cargo test -p teloxide-core --lib outbound::scheduler::` | **PASS** 113 passed, 0 failed, 2 ignored (matches the commit's "113/113"; 112 pre-existing + 1 new) |
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,turso-storage,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib -- sqlite_suspended_op_fails_typed_after_owner_drop sqlite_dropped_owner_releases_connection_despite_retained_op` | **PASS** 2/2 |
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,turso-storage,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib` | **PASS** 61/61, 0 failed (matches the commit's "61/61") |
| `cargo clippy -p teloxide-core -p teloxide-storage --all-targets --all-features -- -D warnings` | **PASS**, exit 0, no warnings |
| `cargo fmt --all -- --check` | **PASS**, exit 0 |
| Mutant (prescribed): `closed` check removed from `lock_active` (`v2.rs:198` → `if guard.is_none()`) → `sqlite_suspended_op_fails_typed_after_owner_drop` | **FAILED as expected (discriminating)**: panicked at sqlite_v2.rs:1196 "suspended op must fail typed after owner drop" — with admission open the suspended op acquires the still-`Some` transaction and executes `Ok`, exactly the escape F8 forbids |
| Mutant (extra): weight lookup reverted to pre-fix front-only (`queue.front().and_then(reference_weight)`) → ownerless test + pre-existing regression | **FAILED as expected (discriminating)**: new test panicked at scheduler.rs:3841, `until` left at `t0 + 10s` vs expected `t0`; pre-existing `refund_releases_reservation_for_queued_head_immediately` still passed (its front is live) |
| Post-restore re-runs: `refund_recomputes_ownerless_reservation_from_live_queue_head`, `sqlite_suspended_op_fails_typed_after_owner_drop` | **PASS** 1/1 each |
| Restore verification | `v2.rs` md5 `a059153442c305a9f0b7c0255f640a78` and `scheduler.rs` md5 `d58ff5842950d774f6a88ce4fb5d5001` identical pre/post mutants; `git diff` empty |
| Census checks | `Reservation.owner =` assignments: constructor `None` (scheduler.rs:1692), immediate `Some` overwrite (:1696), new test (:3836) — no other assignment; `lock_active` check placement unchanged (v2.rs:197-200, after lock acquisition) |
| PostgreSQL live tests | **NOT RUN** — no PG service; the shared `TxState::lock_active` path is compile-verified via clippy `--all-features` only. The suspended-op test is SQLite-only, matching the Weak-handle design it pins |
| Lean formal gate | **NOT RUN** in this review; no Lean change in the commit and no proof claim made or assessed (F6) |

**Final: accept-with-notes** — both residuals are closed for the
demonstrated `Job`-ref cases with discriminating tests and green
suites/clippy; non-blocking notes: ownerless state is unreachable in
production today (surgical hardening test, F2), the `Lane`
stale-pending-head sub-case of "first LIVE" remains by reading (F3),
and the present-set `until` branch has no dedicated pin (F4).
