# B7 follow-up fix review — commit 83976e57 (F1 guard-before-BEGIN, F3 deterministic cancelled-commit test, F5 redis dead_code)

Independent review of follow-up commit `83976e57` ("guard before BEGIN +
deterministic cancelled-commit test + redis `checked_instant_deadline`") in
worktree `/home/chechulin/Projects/teloxide-audit-wt`, against the previous
review `docs/audit/batches/B7-fix-review.md` (accept-with-notes: F1 cancelled
`begin()` poisons pool, F3 cancelled-commit test did not catch the mutant,
F5 redis-only `dead_code`). Current HEAD is `2a01036a` (docs-only on top);
`git diff 83976e57 HEAD -- crates/teloxide-storage/` is empty, so the reviewed
storage sources are byte-identical at HEAD.

Method: full re-read of the 3-file diff and every await point in both
`begin_tx` implementations; prescribed Redis check and full storage suite;
guard-disabled mutant run locally (uncommitted) with byte-identical restore
(md5-verified); fixed-code repeats of the new tests. No live
PostgreSQL/Redis — PG halves below are code-read plus compile evidence.

## Verdict on F1/F3/F5

**accept-with-notes.** All three scoped findings are substantively fixed.
The notes are non-blocking residuals recorded in Findings (cancelled-begin
test does not discriminate the guard mutant; PG live behaviour still not run;
the F2 documentation claim in the commit message is not in this diff).

- **F1 (cancelled `begin()` poisons pool) — RESOLVED (code).**
  `SqliteTx` (`sqlite_v2.rs:463-466`) and `PgTx` (`postgres_v2.rs:445-448`)
  are now constructed synchronously after `pool.acquire()` returns and
  *before* any `lock()`/`execute("BEGIN…")` await, so cancelling `begin()`
  at any later await point drops a guarded handle whose `Drop` spawns the
  rollback holding the `Arc` clone — the connection cannot reach the pool
  before `ROLLBACK` completes (SQLite verified by execution; PG identical
  construction, compile-verified, not live-run). Details and the retry-loop
  leak check are in Findings §1.
- **F3 (cancelled-commit test ineffective) — RESOLVED.** The rewritten
  `sqlite_cancelled_commit_future_does_not_poison_pool` (`sqlite_v2.rs:997-1035`)
  holds the tx connection mutex from a side task so `commit()` provably
  blocks, times out mid-flight (asserted), and strictly asserts rollback to
  `base` (no either/or). It is deterministic within wide timing margins and
  now catches the no-guard mutant: **FAILED under mutant** in my local run
  (5 s begin stall), passed 3/3 repeats on fixed code. See Findings §2 and
  Test runs.
- **F5 (redis `dead_code` on `checked_instant_deadline`) — RESOLVED.**
  Redis acquire now calls `checked_instant_deadline(ttl)?` pre-eval
  (`redis_v2.rs:338`) and uses it for the local `Lease` instant
  (`redis_v2.rs:347-348`), aligning Redis with the SQLite/PG pattern as the
  previous review suggested. Forced-recompile
  `cargo check -p teloxide-storage --features redis-storage` is clean (no
  warnings, exit 0); now-unused imports were removed in the same hunk.

## Findings

### 1. (Verified sound) Guard-before-BEGIN closes every await point; retry loop does not leak

SQLite `begin_tx` (`sqlite_v2.rs:455-490`) await points, PG mirror
(`postgres_v2.rs:439-462`):

- **`pool.acquire().await`** — before the guard exists, but also before any
  connection is owned by this future. Cancellation here owns nothing; and
  there is no await between acquire returning `Ready(conn)` and the
  synchronous `SqliteTx{…}`/`PgTx{…}` construction (lines 463/445), so no
  poll/drop window can strand a bare `PoolConnection`. Closed.
- **`tx.conn.lock().await`** (467-470 / 449-452) — the mutex is freshly
  created with this tx as sole owner (no other `Arc` clone can exist before
  `begin()` returns), so this is effectively uncontended; cancellation here
  drops the tx and spawns the rollback on a never-begun connection
  (harmless ignored error on SQLite, WARNING-success on PG per prior
  review). Closed.
- **`execute("BEGIN IMMEDIATE"/"BEGIN").await`** — the case F1 named.
  Cancellation drops the future owning `tx`; `Drop` spawns rollback holding
  an `Arc` clone, so pool return waits for rollback. On SQLite the rollback
  is queued behind the in-flight BEGIN on the same per-connection worker
  (channel order, prior review's sqlx-source reading), so BEGIN-then-
  ROLLBACK ordering holds. PG by identical shape (not live-run). Closed.
- **SQLite retry `sleep().await`** (483) — safe *because* ordering is
  synchronous: on a returned `Err`, `tx.finished.store(true)` (479) executes
  with no intervening await (only `err.to_string()` computations) before the
  retryable branch and the sleep. Cancellation during sleep therefore drops
  a finished tx whose BEGIN is known to have failed (below), returning the
  connection clean. PG has no retry/sleep; its `finished.store(true)` (457)
  likewise precedes the `Err(backend_err(err))` construction with no await
  between. Closed.

Retry-loop leak check: each iteration owns one `tx`; the mutex guard block
ends at line 470 before the match, so the lock is not held across the sleep.
On retry the finished tx drops at iteration end and its connection returns
to the pool — the backoff (1<<attempt ms, ≤16 ms, ≤5 attempts) holds one
pool slot briefly, it does not accumulate or leak connections/`Arc`s (no
spawn on the finished path, `last_err` retains only the error). Non-retryable
failure returns with `tx` dropping as the function returns; retry exhaustion
falls through with the last tx already dropped. No leak path found.

Definitive-failure premise: `finished=true` on BEGIN `Err` is sound for
every error a *clean* pooled connection can produce — SQLite BUSY errors
mean BEGIN IMMEDIATE acquired no RESERVED lock and opened no transaction;
a broken/dead connection is discarded by sqlx on release/acquire ping rather
than reused poisoned. The one premise worth recording (Low, below in §3) is
that this assumes the acquired connection was clean to begin with.

### 2. (Low, test efficacy) Cancelled-commit test is deterministic; cancelled-begin test does not kill the guard mutant

Cancelled-commit (`sqlite_v2.rs:1012-1032`): the holder task acquires the
tx mutex and sleeps 300 ms; the test sleeps 50 ms (holder is scheduled
immediately on the current-thread runtime while the test task sleeps),
then times `commit()` out at 50 ms. Margins: ~50 ms for the holder to take
the lock before `commit()` is polled, and ~200 ms between timeout expiry
(~100 ms mark) and holder release (300 ms). If the holder somehow had not
run, `commit()` would complete instead of cancelling and the
`assert!(cancelled.is_err())` at line 1019 fails loudly — the test cannot
silently pass in the wrong mode; it can only flake under a >50 ms thread
stall, with a diagnostic message. After cancellation the dropped tx's
guard spawns rollback behind the holder in mutex FIFO order; the 5 s begin
timeout and strict `base` assertion then discriminate rollback-vs-poison
exactly. Mutant evidence below confirms it now kills the no-guard mutant.

Cancelled-begin (`sqlite_v2.rs:1037-1066`): passed on fixed code (3/3
repeats together with cancelled-commit) but **also passed under the
guard-disabled mutant** in my run (see Test runs) — consistent with the
commit message's honest disclosure. Mechanistically the abort at 50 ms
plausibly lands after a definitive BUSY failure (during the retry sleep,
when `finished=true` is already set on both code versions) and/or the
poisoned connection is simply not the one re-acquired for the asserting
begin within a size-10 default pool. Either way this test is a pool-sanity
smoke test, not a mutant killer for guard-before-BEGIN; the F1 code path is
closed by construction (§1) and the prior review's probe did fail on the
pre-fix code. A discriminating variant would force re-acquisition of the
cancelled connection (e.g. pool of 1) — suggested follow-up, not a blocker.

### 3. (Low) `finished=true` on BEGIN error assumes a clean connection at acquire

If an acquired SQLite connection were *already* inside a transaction
(reachable only via a different pre-existing poison path — F2/F8/B7-D03
class, not via this `begin()`), `BEGIN IMMEDIATE` fails with "cannot start a
transaction within a transaction" (non-retryable), and line 479 marks the tx
finished, returning that connection to the pool unrepaired instead of
spawning a healing `ROLLBACK`. This fails to heal pre-existing poison; it
creates none in the scoped paths, and the caller still receives `Err`. PG's
equivalent acquire-in-transaction case returns Ok (WARNING) wrapping the
existing transaction. Recorded as a premise of the "definitively failed"
comment, not a defect in this follow-up's scope.

### 4. (Low) F2 documentation claim is not in this diff

The commit message states the F2 forget-without-runtime trade-off is
"documented in code", but `83976e57` changes no `Drop` comment; the existing
comments (`sqlite_v2.rs:431-436`, `postgres_v2.rs:415-420`) say the
connection is "forgotten rather than poisoned" without quantifying the
leaked connection / blocked writers / pool shrinkage the previous review's
F2 asked to state. Documentation residual carried over from B7-fix-review;
no behaviour change requested here. (The guard-before-BEGIN shape does not
widen F2 reachability: the forget path still requires an off-runtime drop.)

### 5. (Verified sound) Redis `checked_instant_deadline` integration

`redis_v2.rs:338` computes `instant_deadline` *before* the Lua eval, after
`deadline_unix_ms(ttl)?` (337) — absurd TTLs are rejected pre-write by the
same ms-representability check as before (the helper re-validates it
internally, `v2.rs:85`), so no new rejection case is introduced for the
`fencing <= 0` (lease held) outcome beyond what already existed. The local
`Lease` instant now comes from the checked value instead of saturating
`add_duration`, matching SQLite/PG — this also closes the F7 uniformity
sub-point for Redis. Forced-recompile check emitted no warnings (unused
`Instant`/`add_duration` imports removed in-diff).

### Out of scope (unchanged by this follow-up, not counted against the verdict)

- PG guard/TTL live behaviour (previous F4): PG variants of the new tests
  still do not exist and no PG service was available here; PG begin-guard
  verified by identical construction + compile check only.
- F2 forget-without-runtime leak, F6 silent rollback discard, F8
  runtime-shutdown window, B7-D03/B7R-02/B7-D09 — all unchanged residuals
  from B7-fix-review.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp`. Mutant rows are local-only, restored afterwards.

| Run | Result |
|---|---|
| `cargo check -p teloxide-storage --features redis-storage` (after `touch` of `redis_v2.rs`/`v2.rs` to force recompilation) | **PASS**, no warnings, exit 0 (F5) |
| `cargo check -p teloxide-storage --features postgres-storage-rustls` (extra compile evidence for the PG half; prescribed suite below is SQLite-featured) | **PASS**, no warnings, exit 0 |
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib` (prescribed, baseline) | **PASS** 46/46 (45 prior + new cancelled-begin), 0.39 s |
| Mutant: guard disabled (`AtomicBool::new(true)` at sole `SqliteTx` construction, `sqlite_v2.rs:465`) → `sqlite_dropped_tx_rolls_back_before_pool_reuse` | **FAILED as expected**: panicked at the 5 s begin-timeout expect (`Elapsed`, line 988) |
| Mutant → `sqlite_cancelled_commit_future_does_not_poison_pool` | **FAILED as expected**: panicked at the 5 s begin-timeout expect (`Elapsed`, line 1024) — F3 test now kills the mutant |
| Mutant → `sqlite_cancelled_begin_does_not_poison_pool` | **PASSED (not caught)** — see Findings §2; author-disclosed in the commit message |
| Fixed code repeats: cancelled-commit + cancelled-begin ×3 (`--test-threads=1`) | **PASS** 2/2 each run, 0.45 s each |
| Post-restore full prescribed suite re-run | **PASS** 46/46 |
| Restore verification | `sqlite_v2.rs` md5 identical pre/post mutant (`f17f67fc35e7b6b6ae4311e385498e20`); `git diff -- crates/teloxide-storage/` empty; `git status` shows only the pre-existing untracked `scripts/audit_inventory.py` (present before this review) |
| PostgreSQL / Redis live tests | **NOT RUN** — no services; PG by code symmetry + compile check, Redis TTL path by code-read + compile check |

## Final verdict

**accept-with-notes** — F1, F3 and F5 are resolved as scoped; notes are the
non-blocking residuals in Findings §2 (cancelled-begin test efficacy),
§3 (clean-acquire premise), §4 (F2 documentation wording), and the
not-live-run PG behaviour carried from F4.
