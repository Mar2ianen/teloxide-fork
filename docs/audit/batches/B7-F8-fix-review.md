# B7 F8 fix review — commit b00a39f3 (TxState owner-lifecycle closure + deterministic cancellation tests)

Independent adversarial review of commit `b00a39f3` in worktree
`/home/chechulin/Projects/teloxide-audit-wt` (HEAD `79a36c41`, which only
registers the defect). Maintainer context: F8 — `TxState` clones held by
escaped operation futures keep the transaction alive after owner `Drop`;
`lock_active` admission must close on owner drop. Method: full diff
re-read, construction/census re-checks in current sources, the named
storage/polling/clippy runs, and two prescribed local mutants
(uncommitted, restored byte-identical, md5-verified).

## Verdict

**reject** — narrowly. The F8 storage production fix is sound and is
accepted on its merits (Finding 1–3): on all four backends an escaped
unpolled op now fails typed after owner drop, an in-flight op completes
inside the transaction, and no autocommit/detached-snapshot execution
path survives. The rejection is solely for the polling half of the
commit: the rewritten gate-based M2 test
`drop_after_buffering_before_first_yield_does_not_acknowledge` does not
reach its stated drop point — it deterministically drops the stream
while the first request is still in flight, before any buffering poll —
so the prescribed premature-ack mutant survives 10/10 runs
(instrumented proof, Finding 4), contradicting the commit message's
negative-control claim ("M2 premature-ack mutant detected by gate-based
test"). Production polling code is untouched by this commit and is
correct by reading (Finding 4); the defect is in the test/evidence, but
that test's mutant-killing property was an explicit deliverable of this
commit, so the commit as-is is not acceptable. Fix the test so the
buffering poll demonstrably executes before the drop (the premature-ack
mutant must fail), and the F8 storage part can be accepted unchanged.

**Final: reject** (F8 storage fix itself: accept-worthy; polling test as
rewritten: fails its prescribed negative control).

## Findings

### 1. (Verified sound) F8 closed constructively on SQLite/PG (TxState)

`TxState` gains `closed: Arc<AtomicBool>` (`v2.rs:108-119`),
constructed only in `TxState::new` (`v2.rs:140-145`; census: exactly two
construction sites, `sqlite_v2.rs:451` and `postgres_v2.rs:427`, both via
`new()`), and `Clone` shares the same `closed` Arc (`v2.rs:127-131`), so
every escaped clone observes the owner's close. The admission check is
inside `lock_active` **after** acquiring the inner mutex
(`v2.rs:153-162`: lock at :157, `guard.is_none() || closed.load(SeqCst)`
at :158) — this placement is load-bearing and correct: an op queued on
the mutex checks `closed` at acquisition time, not at future-creation
time, so an owner drop (or commit's close) that lands while the op waits
makes it fail typed. Census: all 10 SQLite ops and all 10 PG ops go
through `lock_active` (10 `state.lock_active()` sites each in
`sqlite_v2.rs`/`postgres_v2.rs`, zero direct `.inner` uses outside
`take()`/`inner_for_test`); commit/rollback go through `take()`
(`sqlite_v2.rs:484-498`, `postgres_v2.rs:447-461`). Owner `Drop` impls
exist and only call `state.close()` (`sqlite_v2.rs:436-440`,
`postgres_v2.rs:414-418`); neither owner type is `Clone`, so `Drop` is a
unique close trigger besides `take()`.

Scenario analysis (SQLite/PG):

- **drop(tx) with unpolled pending** → `Drop` sets `closed`; pending op
  acquires the mutex, sees `closed`, returns
  `Unsupported("transaction already finished")` without touching the
  connection. ✓ (pinned by `sqlite_dropped_owner_fails_retained_unpolled_op`)
- **drop(tx) with in-flight op holding the mutex** → the op already
  passed the check under the guard and holds it across its awaits;
  owner `Drop` (synchronous atomic store, needs no lock) cannot commit
  or take the transaction; the op completes inside the transaction,
  then the sqlx `Transaction` drops with the last `TxState` clone and
  rollback is queued before pool reuse. This is the defined semantics
  in the task/commit message; no autocommit execution is possible
  because COMMIT requires the same mutex via `take()`. (Info note: the
  in-flight caller receives `Ok` for work that is then rolled back —
  misleading but explicitly accepted semantics, unchanged from before.)
- **cancelled commit before `take()` completes** → `take()` calls
  `close()` as its first statement, before the lock await
  (`v2.rs:175-182`), so close executes on the commit future's first
  poll even if cancellation lands while it waits on the mutex; if the
  future is cancelled before its first poll, dropping it drops the
  owner `SqliteTx`/`PgTx` inside it, whose `Drop` closes instead. Both
  cancellation windows converge on closed admission. ✓ (pinned by
  `sqlite_cancelled_commit_fails_retained_unpolled_op`)
- **successful commit, escaped op polled after** → `take()` closed
  admission and removed the transaction; double-guarded (`closed` +
  `guard.is_none()`). ✓ (pre-existing behaviour, preserved)

No path was found where a SQLite/PG escaped op executes after owner
drop: there is no detached/autocommit fallback — every op requires the
guarded `Option<Transaction>` under the mutex.

### 2. (Verified sound) F8 closed constructively on InMem/Turso; finished-check timing vs locks

**Turso.** `TursoTx::drop` stores `finished=true` (`turso_v2.rs:549-553`).
All 10 ops acquire the conn mutex first and check `finished`
immediately under the guard (census: 10 `finished.load` sites, e.g.
`turso_v2.rs:634-637` get, `:659-662` put) and hold the guard across all
awaits, so whoever acquires the mutex first linearises: an op that wins
executes inside the transaction; an op queued behind commit/rollback/
owner-drop observes `finished` and fails without touching the
connection (`:597-602` commit stores after locking; owner `Drop` stores
without the lock but the check is after lock acquisition in the op, so
ordering is still sound). Cancelled commit/rollback: the finish future
owns `self`, so dropping it while it waits on the conn lock drops
`TursoTx` and sets `finished` via `Drop` — the pre-b00a39f3
cancel-before-lock residual for Turso is thereby closed too. If COMMIT
errors, `finished` stays set (fail-closed) and the connection rolls
back when the last conn clone drops. ✓ The new interleave test
(`turso_op_started_before_commit_cannot_interleave_after_commit`)
covers after-commit and owner-drop escaped puts; its determinism rests
on `#[tokio::test]`'s default current-thread flavour plus tokio
Mutex FIFO and one `yield_now` letting the commit task enqueue before
the pending task is spawned — sound today, brittle if the flavour is
ever changed to multi-thread (Low, test-robustness only).

**InMem.** `InMemTx::drop` stores `finished=true` (`v2.rs:969-973`).
All 10 ops (Kv 3 + Versioned 4 + Lease 3) lock the snapshot std mutex
first and check `finished` under it before any mutation (census: 10
`finished.load` sites; e.g. get `v2.rs:1034-1037`, lease acquire
`:1159-1162` inside the `spawn_blocking` closure, so even a delayed
blocking task checks at execution time). Commit stores `finished`
before locking the snapshot (`v2.rs:1001-1002`); std-mutex unfairness
cannot leak: a queued op that wins the snapshot lock after the store
sees `finished` and fails, and commit's `mem::take` leaves nothing for
a later op to mutate (check-then-mutate is atomic under the same lock).
Cancelled commit: dropped before first poll → owner `Drop` closes;
after first poll the body is synchronous (no await points), so it
cannot be cancelled mid-body. The only path to live state is commit
with its generation check; escaped ops can only touch the detached
snapshot and now fail before doing so. ✓ Owner-drop variant pinned in
`tx_op_created_before_rollback_fails_after_rollback` (extended in this
commit).

### 3. (Low/Info) Semantics notes on the F8 fix — fail-closed deviations, no leaks

(a) `take()`'s close-before-lock means ops *enqueued ahead of commit*
on the tokio mutex fail typed instead of completing inside the
transaction (close executes when the commit future is first polled,
before `take()` enqueues). Fail-closed and safe — never autocommit —
but it is a linearisation deviation from pure FIFO worth recording.
(b) A leaked (never-dropped) escaped future still pins the sqlx
`Transaction`/Turso conn/InMem snapshot via its Arc clones, so the
connection is not reclaimed until the future drops; F8 required
admission closure, not reclamation, so this is unchanged pre-existing
ownership semantics (Info). (c) The cancelled-commit SQLite test uses a
50 ms `timeout`, but is robust regardless of the wall clock: either
`take()`'s close ran on first poll, or cancellation dropped the future
and owner `Drop` closed — both paths are asserted by the same
expectations. No changes requested for (a)–(c).

### 4. (High — test/evidence defect, not production) Gate-based M2 polling test never reaches buffering; premature-ack mutant survives 10/10

Production polling in HEAD is correct by reading: the watermark
advances only when an item is yielded from the buffer
(`polling.rs:516-519`), and a completed response is buffered only, then
`Pending` with no prefetch (`polling.rs:564-578`). This commit does not
touch `polling.rs`; it rewrites the test
`drop_after_buffering_before_first_yield_does_not_acknowledge`
(`crates/teloxide/tests/polling_prefetch_offset.rs:317-460`).

The rewrite's gate does not establish its stated drop point. The server
sets `response_written` after its socket `write!` returns
(test `:391-393`); phase 2 samples that flag *before* each poll and
breaks on the first `Pending` poll that started after the flag was
observed (`:424-437`). But server-write completion ≠ client buffering:
the first poll after the flag can still return `Pending` because the
in-flight reqwest/hyper future has not completed (it needs a driver
turn at a yield point), and the test breaks on exactly that `Pending`
and drops the stream with the batch still in flight. Instrumented
proof (mutant (b) below, plus temporary `eprintln!` in the buffer
branch and at request creation): in 10/10 runs the buffer branch
executed exactly once — for the *recreated* stream — never for the
first stream; both requests carried offset 0. So the scenario actually
exercised is drop-before-buffering (in-flight drop), not
drop-after-buffering-before-first-yield as named and documented
(`:306-316`, `:419-422`). Consequences:

- The premature-ack mutant (advance `last_issued_offset` at buffer
  time) deterministically **survives**: the test passes with the mutant
  applied (see Test runs). The commit message's claim that the
  gate-based test detects this mutant is false on this machine (it may
  have fired once under different timing, i.e. the break poll happened
  to be the buffering poll — that is precisely the race).
- The stale-prefetch mutant is likewise unexercised before the drop
  (buffering never happens, so no prefetch can be issued; the
  `requests_seen == 1` assertion at `:440-444` is vacuous for its
  stated purpose).
- A secondary narrow flake exists in the opposite direction: if the
  server thread is descheduled between `write!` and the flag store,
  the client can buffer and yield 10 before the flag is observed,
  tripping the "test drive drifted" panic. The gate therefore neither
  guarantees the buffering poll nor excludes having passed it.

The test still pins drop-while-in-flight acknowledgement (already
covered in kind by `polling_generations`), but it does not pin the
buffered-but-unyielded window, which is the defect class it exists to
negative-control. Required fix: make the buffering poll demonstrably
execute before the drop (e.g. gate on a client-side signal that the
response was consumed into the buffer, not on the server write), and
re-demonstrate that the premature-ack mutant fails. Severity High for
evidence integrity of a prescribed control; no production polling code
change is implicated.

### 5. (Low) Redis residuals in the same commit — narrowed further; live NOT RUN

Out of F8 scope but carried by this commit: `outcome_int` now rejects
negative counters, `observe` rejects present-value-with-garbage /
negative version and distinguishes `Boolean(false)` absence from other
types, and `put`/`remove` validate replies (`redis_v2.rs` diff) — this
closes the negative-clamp and unchecked-`put`/`remove` notes from the
prior review by reading. Residual (Low, unchanged): in
`changed_outcome`, a non-bulk, non-`false` current still collapses via
`lua_bytes` to `Changed{None}` rather than a malformed error. No Redis
unit test feeds crafted replies; Redis live NOT RUN (below).

## Test runs + mutants

All in `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp`. Mutants were local-only, uncommitted, and
restored byte-identical (md5-verified below); `git diff` empty after
restore, `git status` shows only the pre-existing untracked
`scripts/audit_inventory.py` (present before this review) plus this
report.

| Run | Result |
|---|---|
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,turso-storage,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib` (baseline) | **PASS** 59/59, 0 failed (matches the commit's "59/59" claim; includes `sqlite_dropped_owner_*`, `sqlite_cancelled_commit_fails_retained_*`, turso interleave/owner-drop, InMem owner-drop, turso file tests) |
| `cargo test -p teloxide --test polling_prefetch_offset --test polling_generations --test polling_allowed_updates --test polling_timeout_location` (baseline) | **PASS** 19/19 (3 + 10 + 5 + 1), incl. `drop_after_buffering_before_first_yield_does_not_acknowledge` |
| `cargo clippy -p teloxide-storage -p teloxide --all-targets --all-features -- -D warnings` | **PASS**, exit 0, no warnings |
| Mutant (a) prescribed: `close()` removed from `Drop for SqliteTx` (`sqlite_v2.rs:436-440` body emptied) → `sqlite_dropped_owner_fails_retained_unpolled_op` + `sqlite_cancelled_commit_fails_retained_unpolled_op` | **FAILED as expected (discriminating)**: dropped-owner test panicked on "retained op after owner drop must fail typed" (escaped op executed `Ok` inside the tx); cancelled-commit test still passed, proving its pass comes from `take()`'s independent close — exactly the two-path design |
| Mutant (b) prescribed: premature-ack in `polling.rs` (set `last_issued_offset` from last buffered update at buffer time, `polling.rs:564-567` else-branch) → `drop_after_buffering_before_first_yield_does_not_acknowledge` | **SURVIVED — test PASSED under mutant** (exit 0). Instrumented rerun (temporary `eprintln!` at buffer branch + request offset): buffer branch fired exactly **once in 10/10 runs** (recreated stream only), both requests offset 0 → first stream dropped before buffering; see Finding 4 |
| Post-restore re-runs: storage F8-targeted (`sqlite_dropped_owner`, `sqlite_cancelled_commit_fails_retained`, `turso_op_started_before_commit`, `tx_op_created_before_rollback`) | **PASS** 4/4 |
| Post-restore re-run: polling `drop_after_buffering` (baseline) | **PASS** 1/1 (vacuously w.r.t. the premature-ack mutant, Finding 4) |
| Restore verification | `sqlite_v2.rs` md5 `712972590178f8008b4cb266716465cf` and `polling.rs` md5 `a585f28e4d47ddf5ec46d50fab59f5be` identical pre/post mutants; `git diff` empty |
| Census checks | SQLite `lock_active` 10/10 ops, PG 10/10, Turso `finished.load` 10/10 under conn lock, InMem `finished.load` 10/10 under snapshot lock; `TxState::new` only at `sqlite_v2.rs:451`/`postgres_v2.rs:427` |
| PostgreSQL live tests | **NOT RUN** — no PG service; `PgTx` Drop/`lock_active` path compile-verified via clippy all-features only |
| Redis live tests | **NOT RUN** — no Redis service; malformed-reply paths have no unit test |
| Lean formal gate | **NOT RUN** in this review; no proof claim made or assessed |

**Final: reject** — accept the F8 storage fix (Findings 1–3, mutant (a)
killed, suites/clippy green); reject b00a39f3 as-is until the M2
gate test is fixed to actually drop after buffering and re-demonstrated
to kill the premature-ack mutant (Finding 4, mutant (b) survived 10/10
instrumented runs). PG/Redis live NOT RUN.
