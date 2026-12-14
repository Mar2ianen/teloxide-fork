# B7 fix review — B7-D01/B7R-01 (tx pool guard) + B7-D02 (checked TTL)

Independent adversarial review of commits `08a37a21` (fix, 5 files) and
`9cd5e851` (cfg-gate for `checked_instant_deadline` in `v2.rs`) on top of
`667a076d` (base `4216c424` is an ancestor). Storage sources reviewed are
byte-identical from `9cd5e851` through current HEAD `49ef5daf` (the delta is
docs-only, landed by a concurrent session during this review). Context:
`B7-teloxide-storage.md`, `B7-review.md`, `docs/audit/triage-2026-12-14.md`.

Method: full re-read of the guard/TTL diff and every acquire/renew path;
sqlx 0.9.1 registry sources (pool return, SQLite worker command queue);
prescribed test/clippy runs; two temporary probe tests and two mutants run
locally against uncommitted copies and restored byte-identical afterwards
(md5-verified; `git status` clean for `crates/teloxide-storage/`). No live
PostgreSQL/Redis (no services) — PG guard/TTL behaviour below is code-read
plus compile evidence only.

## Verdict

**accept-with-notes.**

The core of the fix is correct: an unfinished `SqliteTx`/`PgTx` no longer
returns its connection to the pool mid-transaction (the `Arc` clone held by
the spawned rollback task keeps the `PoolConnection` out of the pool until
`ROLLBACK` has run, and the `tokio::Mutex` FIFO order puts the rollback ahead
of any later lock waiter), `finished` is set only after a successful
`COMMIT`/`ROLLBACK` execute, and absurd TTLs are rejected with
`StorageError::Unsupported` before any SQL/Lua write on every DB backend
path. B7-D02 is closed as scoped. B7-D01's drop / failed-commit /
cancelled-commit paths are closed.

Two qualifications keep this from a clean accept, both inside the reviewed
scope rather than regressions (both holes pre-date the fix and are narrowed,
not widened, by it):

1. **B7R-01 is only 3/4 closed**: the cancelled-`begin()` path is still
   unguarded and was reproduced (F1). It needs a follow-up before B7R-01 can
   be marked fully fixed.
2. **The cancelled-commit regression test does not catch the guard mutant**
   on this machine class (F3) — it passes 3/3 with the guard disabled. The
   code path it names is sound by construction, but the test as written
   provides no local evidence.

Follow-ups required (see Findings): F1 (cancelled begin), F3 (deterministic
cancelled-commit test + PG variants, F4), F5 (redis-only `dead_code`).
F2/F6/F7/F8 are accepted residuals to record, not blockers for this unit.

## Findings

### F1 (Medium) — Cancelled `begin()` still poisons the pool; B7R-01's fourth path is unguarded

`sqlite_v2.rs:456-480` (`begin_tx`) and `postgres_v2.rs:440-448` execute
`BEGIN IMMEDIATE`/`BEGIN` on a bare local `PoolConnection` and only wrap it
in the guarded `SqliteTx`/`PgTx` *after* the execute returns. If the
`begin()` future is dropped while the execute is in flight (the idiomatic
`tokio::time::timeout(d, storage.begin())`), the local connection is dropped
straight back into the pool with no guard ever constructed. In sqlx-sqlite
0.9.1 the statement is queued on the per-connection worker
(`connection/worker.rs`: commands execute in channel order, reply-send
failure is ignored via `.ok()`), so a `BEGIN IMMEDIATE` whose waiter was
cancelled still applies when the lock frees up — on a connection already
back in the idle pool. PG is the same shape (queued `BEGIN`, release ping
answers inside a transaction, per B7-review §D01).

Reproduced locally with a temporary probe test (removed after the run):
`tx1` holds `BEGIN IMMEDIATE`; a second `begin()` is timed out at 50 ms
while blocked behind tx1; `tx1` commits; the next `begin()` then stalled
past a 3 s timeout ("begin 0 stalled") — the pool is wedged exactly as in
pre-fix B7-D01. B7R-01 explicitly required this path in the fix.

Smallest correct follow-up: construct the guarded handle around the
connection *before* executing `BEGIN` (execute through its locked conn,
drop `finished` handling as-is — a spawned `ROLLBACK` on a never-begun
connection is a harmless ignored error on SQLite and a WARNING on PG), or
wrap the pre-`BEGIN` connection in a dedicated drop-guard type. Add the
probe above as a permanent regression test (SQLite; PG when a service is
available).

### F2 (Low) — No-runtime drop leaks the connection and wedges writers for the process lifetime

`sqlite_v2.rs:450`, `postgres_v2.rs:434`: without a current tokio runtime,
`std::mem::forget(conn)` leaks the `Arc<Mutex<PoolConnection>>` clone. The
connection (and, for SQLite, its worker thread) stays alive holding the
transaction's `BEGIN IMMEDIATE` RESERVED lock, and the pool permanently
loses the slot — repeated occurrences shrink the pool toward exhaustion
(hangs on `acquire`), not just one lock.

Reproduced locally with a temporary probe test (removed after the run): a
tx moved to a plain `std::thread` and dropped there leaves a subsequent
autocommit `put` blocked past 3 s (busy-timeout path). "Forgotten rather
than poisoned" is the safe direction for pool *correctness*, and there is no
synchronous close available on `PoolConnection`, but the comment/contract
should state the trade-off honestly: off-runtime drop = leaked connection +
writers blocked until process exit. Trigger requires crossing a tx to a
non-runtime thread or dropping it after runtime teardown while the pool
object lives on — hence Low. No change requested beyond documenting it (and
F1's guard-before-`BEGIN` shape must not make this path more reachable).

### F3 (Medium, test quality) — `sqlite_cancelled_commit_future_does_not_poison_pool` does not catch the guard mutant

`sqlite_v2.rs:988-1014`: the test cancels `commit()` via a 1 ms timeout and
accepts either `base` or `maybe` as the final value. Mutant experiment
(guard disabled by early-return in `SqliteTx::drop`, all else identical):
this test **passed 3/3** (0.07–0.10 s each), while
`sqlite_dropped_tx_rolls_back_before_pool_reuse` failed as expected
(5 s stall, "begin after dropped tx must not stall"). On a fast local
SQLite the `COMMIT` completes well within 1 ms, so the cancellation the
test names never actually happens — the `finished=true` clean-commit path
and the mutant are indistinguishable. Whether it exercises cancellation at
all is machine-speed-dependent, i.e. the regression test is decorative
exactly where it runs fastest, and the either/or assertion also cannot
detect a partial commit.

The underlying code is sound here (see "Verified sound"), so this is a
test-efficacy defect, not a code defect. Deterministic replacement:
cancel the commit while it is *provably* in flight — e.g. hold the tx
connection mutex with a gated op future so `commit()` blocks on
`lock().await`, then time out, release the gate, and assert rollback
completed and the pool is reusable. The F1 probe (blocked `BEGIN
IMMEDIATE`) is a template for forcing the in-flight window.

### F4 (Low) — No PG guard/TTL regression tests; PG behaviour is compile-checked only

`postgres_v2.rs:813-882` still contains only the two pre-existing
service-gated tests (`CI_POSTGRES` cfg). The PG halves of the dropped-tx,
cancelled-commit and absurd-TTL tests were not added, and no live PG was
available here: pg guard behaviour (rollback of an aborted tx, spawned
rollback ordering, `ROLLBACK`-on-clean-connection warning) is verified by
symmetry with SQLite and by `--all-features` compilation, **not run**.
Given B7-D01 rated the PG half High on sqlx-source evidence, the fix unit
should add the PG variants behind the existing `CI_POSTGRES` gate so CI
exercises them.

### F5 (Low) — `cargo check --features redis-storage` warns: `checked_instant_deadline` is dead code in redis-only builds

`9cd5e851` cfg-gates `checked_instant_deadline` (`v2.rs:71-81`) with the same
feature list as `deadline_unix_ms`, including `redis-storage` — but Redis
never calls it (it uses saturating `add_duration` for the local `Lease`
instant, `redis_v2.rs:349`). Verified: `cargo check -p teloxide-storage
--features redis-storage` emits `dead_code` warning on `v2.rs:81`; a
`-D warnings` feature-matrix job would fail. Default-features and
all-features builds are clean. Fix: drop `redis-storage` from this fn's cfg
list (keep it on `deadline_unix_ms`), or switch redis acquire to
`checked_instant_deadline` for cross-backend uniformity (see F7).

### F6 (Low) — Spawned rollback result is silently discarded

`sqlite_v2.rs:447`, `postgres_v2.rs:431`: `let _ = guard.execute("ROLLBACK")`.
If that rollback fails on a still-live connection, the connection returns
to the pool mid-transaction with no signal anywhere. Mitigating facts: the
exotic alive-but-rollback-fails modes are hard to reach (SQLite rollback
inside a held tx; PG `ROLLBACK` is legal in clean and aborted tx), and a
*boken* connection is discarded/replaced by sqlx's release/acquire ping, so
the pool self-heals the common failure. Recorded as a silent-failure
residual; a `tracing::warn!` (or at minimum a comment acknowledging the
discard) is all that is warranted.

### F7 (Low) — "Uniformly for every backend" overstates TTL semantics: InMem saturates, Redis saturates its local instant

Commit message and `v2.rs:60-61` claim uniform pre-write rejection. Actual
matrix: SQLite/PG/Turso (autocommit + Tx) reject absurd TTLs before writing
(error verified below); Redis rejects before the Lua write on the stored
deadline (`redis_v2.rs:339,363`) but builds the local `Lease` instant with
saturating `add_duration` after the eval (`redis_v2.rs:349`); InMem accepts
any TTL (`v2.rs:602,611` `add_duration` saturates ≈ forever) with no error.
No panic/wrap/partial-write hazard exists in InMem (deadline computed
before insert under the single lock) or Redis (ms-check precedes eval), and
on 64-bit the ms-representability check is strictly tighter than the
`Instant` bound, so the Redis/InMem divergence is unreachable-by-overflow
for ms-valid TTLs on the DB backends' platforms. Severity is therefore
documentation/semantics only: either correct the "every backend" wording or
align InMem/Redis to reject. A cheap alignment: redis acquire uses
`checked_instant_deadline` (also fixes F5).

### F8 (Low) — Runtime-shutdown window for the spawned rollback

If the runtime is shut down while a rollback task is still queued, tokio
drops the task without running it; dropping the closure drops its `Arc`
clone and can return the connection to a pool that outlives the runtime
mid-transaction. For PG the connection worker is runtime-bound, so the
connection dies and sqlx replaces it (ping); for SQLite the worker is an OS
thread + channel, so a cross-runtime-reused pool could resurrect the
poisoned connection. Requires pool reuse across runtime lifetimes plus a
tx abandoned exactly during shutdown — exotic, pre-existing shape (sqlx's
own `Transaction` drop has the same shutdown exposure). Noted for the
record; no change requested in this unit.

### Verified sound (adversarial checks that did not find a defect)

- **Pool-reuse race vs spawned rollback**: impossible while the rollback
  task or any op future holds an `Arc` clone — the `PoolConnection` reaches
  the pool only when the `Arc<Mutex<_>>` count hits zero
  (`sqlite_v2.rs:442-448`, `postgres_v2.rs:426-432`). A pre-created op
  future can still execute after rollback/drop/commit, but it then runs on
  a connection it alone holds, in autocommit — that is the pre-existing
  B7-D03 escape, unchanged by this unit and tracked separately in triage
  A. It cannot re-poison the pool through the guard window.
- **Commit cancelled after `execute` returns but before `store(true)`**
  (`sqlite_v2.rs:502-503`, `postgres_v2.rs:469-470`): there is no await
  point between the two statements, so a future cannot be dropped in the
  gap (polls run to the next await). Even if it could, the resulting
  spawned `ROLLBACK` on a clean connection is safe on both engines
  (SQLite: ignored error; PG: WARNING, successful `execute`).
- **Failed commit / failed explicit rollback**: `?` propagates before
  `store(true)`, the consuming future drops `self`, and the guard spawns a
  rollback (for a failed explicit `rollback()` this is a second, beneficial
  attempt). PG `COMMIT` of an aborted tx returns success and correctly
  marks `finished`.
- **TTL checked before any write — all 8 DB paths**: SQLite autocommit
  acquire `sqlite_v2.rs:353-354` (pre-query `:356`), renew `:387`
  (pre-UPDATE); SQLite Tx acquire `:772-773`, renew `:806`; PG autocommit
  `postgres_v2.rs:337-338`, renew `:371`; PG Tx acquire `:742-743`
  (after lock, pre-query `:745`), renew `:776`; Redis acquire
  `redis_v2.rs:339` (pre-eval), renew `:363`; Turso autocommit
  `turso_v2.rs:422-423` (pre-`with_conn`), renew `:464`; Turso Tx acquire
  `:789-790`, renew `:822`. Renew with `Duration::MAX` returns `Err`
  before its `UPDATE`/eval on every path (the SQLite case is test-covered;
  the rest by identical code shape). No `Instant::now() + ttl` remains in
  the four DB backends; remaining `add_duration` uses are only Redis-local
  and InMem (F7), both saturating and panic-free.
- **`deadline_unix_ms` arithmetic** (`v2.rs:63-69`): `i64::try_from(u128 ms)`
  plus `checked_add(now)` rejects both truncation-wrap and
  `now + i64::MAX` overflow before any bind. `checked_instant_deadline`
  additionally validates the ms bound before `Instant::checked_add`
  (`v2.rs:81-89`), so the SQLite/PG pre-fix panic sites cannot recur.
- **Instant vs stored deadline skew**: both are derived from the same `ttl`
  within the same poll (sub-ms apart; stored-deadline `now` is recomputed
  inside `deadline_unix_ms`). The DB-side expiry guard always uses the
  stored ms deadline, so the skew cannot extend a lease in the store; the
  dual-clock design itself is B7-D09, unchanged and out of scope.
- **Guard state encapsulation**: `finished` is a private field, never
  cloned into op futures; `commit(self)`/`rollback(self)` consume the
  handle, so no API path can reset or forge it. `SeqCst` ordering is
  heavier than needed but correct.

### Out of scope for this unit (unchanged, not counted against the verdict)

- B7-D03 (post-commit op futures execute in autocommit) — triage A, separate
  unit; see Verified sound above.
- B7R-02 (TursoTx has no drop guard; doc claim unsubstantiated) — triage
  DEBT bucket; `turso_v2.rs:530-532` untouched by design here. B7-review's
  probe found simple Turso drop benign in WAL mode.
- B7-D09 (client-clock lease expiry) — design question, unchanged.

## Test runs

All runs in worktree `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp`. "Mutant"/"probe" rows are local-only experiments
on copies, restored byte-identical (md5) afterwards; nothing was committed.

| Run | Result |
|---|---|
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib` (prescribed) | **PASS** 45/45 (includes the 3 new tests) |
| `cargo clippy -p teloxide-storage --all-features --all-targets` (prescribed command plus `--all-targets`) | **PASS**, no warnings |
| `cargo check -p teloxide-storage` (default features; validates `9cd5e851` cfg fix) | **PASS** |
| `cargo check -p teloxide-storage --features turso-storage` | **PASS** |
| `cargo check -p teloxide-storage --features redis-storage` | **PASS with warning** — `dead_code` on `checked_instant_deadline` (F5) |
| Mutant G (SqliteTx guard disabled) → `sqlite_dropped_tx_rolls_back_before_pool_reuse` | **FAILED as expected** (caught): 5 s stall, panics at the begin-timeout expect |
| Mutant G → `sqlite_cancelled_commit_future_does_not_poison_pool` ×3 | **PASSED 3/3 (not caught)** — see F3 |
| Mutant T (`deadline_unix_ms` + `checked_instant_deadline` saturate instead of reject) → `sqlite_absurd_lease_ttl_rejected_before_write` | **FAILED as expected** (caught): "Duration::MAX lease must be rejected pre-write" |
| Probe A (temporary test, removed): cancelled `begin()` behind held `BEGIN IMMEDIATE` | **FAILED on fixed code** — subsequent `begin()` stalled >3 s (F1) |
| Probe B (temporary test, removed): tx dropped on a bare `std::thread` | **FAILED on fixed code** — subsequent writer blocked >3 s (F2) |
| Post-restore re-run (`--lib sqlite_`, 21 tests) after mutant/probe cleanup | **PASS**; storage tree `git status`-clean, md5s identical to pre-experiment |
| PostgreSQL live tests (dropped-tx / cancelled-commit / TTL, new or existing) | **NOT RUN** — no PG service; tests are `CI_POSTGRES`-gated (F4) |
| Redis live tests | **NOT RUN** — no Redis service; TTL paths verified by code-read only |
| Turso live tests | **NOT RUN** in this review (TTL paths code-read only; clippy/check compile them) |
| Lean formal gate on this head | **NOT RUN** — outside this review's scope; the commit's disposition (new pure helpers, no modelled obligation changed) was not independently assessed here |

Net assessment of the three shipped tests: dropped-tx — effective mutant
killer; absurd-TTL — effective (catches both saturate-semantics and, by
construction, the pre-fix panic-after-write / wrap-on-renew behaviours via
the `is_err` + fencing-token assertions); cancelled-commit — ineffective
locally (F3) despite the code path being sound.
