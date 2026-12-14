# B7 native-fix review — commit 9d6c220e (sqlx::Transaction + TxState; maintainer REQUEST CHANGES F4–F7)

Independent adversarial review of commit `9d6c220e` ("refactor(storage): native
sqlx::Transaction + shared TxState") in worktree
`/home/chechulin/Projects/teloxide-audit-wt`, scoped to the maintainer's
REQUEST CHANGES findings on the previous Drop-guard design, with these
meanings (task numbering, not the older `B7-fix-review.md` F-numbers):

- **F4** — rollback errors silently ignored (`let _ = execute("ROLLBACK")`).
- **F5** — detached cleanup task cancellable (spawned rollback lost on
  future/runtime cancellation).
- **F6** — `mem::forget` leak in the guard itself (no-runtime drop leaks the
  connection / shrinks the pool).
- **F7** — operations executing after commit/rollback (escaped futures in
  autocommit / divergent contract, B7-D03).

Method: full re-read of the 5-file diff (`v2.rs`, `sqlite_v2.rs`,
`postgres_v2.rs`, polling test, prior review doc); sqlx 0.9.1 pinned-source
audit (`sqlx-core`/`sqlx-sqlite`/`sqlx-postgres` transaction implementations
in `~/.cargo/registry`); prescribed test + clippy runs; two prescribed local
mutants (lock_active bypass; polling premature-ack) with byte-identical
restore. No live PostgreSQL/Redis — PG closure is code + sqlx-source +
all-features compile evidence.

## Verdict

**accept-with-notes.** For SQLite and PostgreSQL the native design closes F4,
F5 and F6 constructively (no library `mem::forget`, no detached task, explicit
commit/rollback errors propagate, Drop-path rollback is queued in-band by
sqlx before pool reuse) and closes F7 for commit/rollback escaped futures
(typed `Unsupported` error, mutant-killed test). Notes are the non-blocking
residuals in Findings: drop-with-outstanding-futures semantics (Low), the
Turso half of F7 (Medium, pre-existing, tracked open in B7-D03), InMem
escaped ops (Low), sqlx-internal drop-rollback error swallowing (Low,
inherited), PG live behaviour not run (Low, carried), two timing-fragile
test setups (Low), and the disclosed Lean follow-up.

## Findings

### 1. (Verified sound) F4/F5/F6 closed constructively for SQLite/PG — sqlx Drop semantics match the design's premises

Pinned sqlx 0.9.1 source confirms every premise the commit relies on:

- `sqlx-core-0.9.1/src/transaction.rs:105-115`: `Transaction::begin`
  constructs the transaction with `open: true` **before** the manager
  `begin()` await, so a failed or cancelled BEGIN drops an open transaction.
- `transaction.rs:265-280`: `Drop` calls
  `DB::TransactionManager::start_rollback` while `open`, queueing a rollback
  "on the next asynchronous invocation of the underlying connection
  (including if the connection is returned to a pool)".
- SQLite (`sqlx-sqlite-0.9.1/src/transaction.rs:28-30`,
  `connection/worker.rs:441-445`): `start_rollback` sends
  `Command::Rollback { tx: None }` to the per-connection worker channel.
  The worker is single-threaded FIFO, so the queued rollback is processed
  after any in-flight BEGIN/execute completes, and before any command from
  the next borrower. The Rollback arm is a no-op `Ok(())` at depth 0 (failed
  BEGIN ⇒ no spurious error) and decrements depth after executing
  `ROLLBACK` at depth > 0.
- PostgreSQL (`sqlx-postgres-0.9.1/src/transaction.rs:17-43,69-79`): `begin`
  claims `transaction_depth += 1` **before** the round trip, guarded by a
  `Rollback` drop guard; `start_rollback` queues the ROLLBACK simple-query
  bytes on the connection and decrements depth. The queued bytes precede
  any subsequent ping/query flush, i.e. they execute before the next
  borrower observes the connection; a dead connection fails ping and is
  discarded by the pool.

Against the four findings:

- **F4 (was: rollback errors ignored).** Explicit paths now propagate:
  `sqlite_v2.rs:474-488` and `postgres_v2.rs:440-454` map commit/rollback
  errors through `backend_err` with `?`. Belt-and-braces: sqlx `commit()`
  (`transaction.rs:120-125`) only sets `open = false` after the COMMIT
  await succeeds, so a failed/cancelled commit leaves the local transaction
  open and its drop queues a rollback. Residual (Low, Finding 5): the
  *drop-path* rollback result is still ultimately swallowed inside sqlx
  (SQLite worker discards the `tx: None` result; PG surfaces it only on
  next use) — inherited sqlx behaviour, exotic reachability (rollback
  exec failing while SQLite still reports in-transaction), not this
  commit's code.
- **F5 (was: detached cleanup cancellable).** No spawn exists in any
  transaction path (grep: spawns remain only in unrelated legacy
  `sqlite_storage.rs:509,566` and in tests). The rollback is an in-band
  channel command (SQLite) / queued protocol bytes (PG), not a
  future/task, so cancelling user futures cannot cancel it; it runs when
  the connection is next polled, which includes pool ping on reuse.
- **F6 (was: guard `mem::forget` leak).** No `mem::forget`, no custom
  `Drop` impl in `v2.rs`/`sqlite_v2.rs`/`postgres_v2.rs` (grep clean). The
  library never forgets a connection. Residual is only the unavoidable
  Rust semantics that a *user* calling `mem::forget` on the tx handle or on
  an escaped op future leaks the `TxState` Arc and with it the pool slot —
  identical to forgetting a raw sqlx `Transaction`; not library-initiated
  behaviour as before.

### 2. (Verified sound) SQLite BEGIN retry loop does not accumulate transactions; non-retryable fails fast

`sqlite_v2.rs:433-454`: each attempt is `pool.begin_with("BEGIN IMMEDIATE")`.
On `Err`, the sqlx transaction has already been dropped *inside*
`Transaction::begin` (Finding 1) with its rollback queued in-band on that
connection, before control returns to the loop — so at most one queued
rollback exists at any time, it is consumed on the next use of that
connection, and it is a depth-0 no-op when BEGIN never took. The backoff
sleep (1<<attempt ms, ≤5 attempts) holds no connection, transaction or
lock. Non-retryable errors return immediately (`sqlite_v2.rs:446-448`);
retryability is a message match ("database is locked" / "database table is
locked"), whose failure mode under a future sqlx/sqlite3 message change is
fail-safe (immediate `Err`, no corruption) — at most a lost retry, recorded
here as Info. Cancellation during `begin_with` drops the open sqlx
transaction (rollback queued); cancellation during the sleep owns nothing.
PG `begin_tx` (`postgres_v2.rs:414-421`) is a single `pool.begin()` with the
same queue-on-drop property, verified by source, not live-run.

### 3. (Verified sound) F7 closed for commit/rollback escaped futures (SQLite/PG) — typed error, exactly-once take

`TxState` (`v2.rs:105-162`) holds `Arc<Mutex<Option<Transaction>>>`. Every
`SqliteTx`/`PgTx` operation (Kv, Versioned including the insert retry loops,
Lease — `sqlite_v2.rs:498-824`, `postgres_v2.rs:464-793`) acquires the guard
via `lock_active()` (`v2.rs:133-142`), which returns
`StorageError::Unsupported("transaction already finished")` on `None`.
`commit`/`rollback` take the transaction exactly once via `take()`
(`v2.rs:155-161`); ownership (`self` by value) already prevents a second
finish, and `take()` makes even a raced finish a typed error. No await
exists between the `is_none` check and the callers'
`guard.as_mut().expect("lock_active checked")` (e.g. `sqlite_v2.rs:520`),
and `take()` needs the same mutex, so the `expect` is unreachable on
production paths; the guard is held across each operation's awaits, so a
concurrent finish simply waits, then takes — no autocommit window. The
escaped-op test (`sqlite_v2.rs:1016-1032`) is real: future created before
`rollback()`, awaited after, asserts `is_err` **and** asserts the stored
value is still `base` (no autocommit write). Local mutant proof in Test
runs (removing the `None` check fails this test). Info note: under that
mutant the failure surfaces as the `expect` panic, not an autocommit-write
assertion — the test kills the mutant either way; production reachability
of the panic is nil per the invariant above.

### 4. (Low) Drop-with-outstanding-futures is not a typed error — escaped op still executes inside the still-open transaction

`SqliteTx`/`PgTx` have no `Drop` impl and no finished flag
(`sqlite_v2.rs:428-430`, `postgres_v2.rs:409-411`); dropping the handle
drops only its `TxState` clone. An op future created before the drop owns
another clone (`v2.rs:106`), keeps the `sqlx::Transaction` alive and
`Some`, so when polled after `drop(tx)` it **executes inside the
transaction and returns `Ok`**; its effect is rolled back only when the
last clone drops. This meets the trait contract ("dropping must leave no
partial effects", `v2.rs:510-512` — no autocommit, no partial commit) but
not the stricter "ops after drop → typed Err" criterion, and the pool
connection/write lock is held until outstanding futures die (a forgotten
future holds them indefinitely — see Finding 1/F6 residual). Commit and
rollback sub-cases (the ones F7 named and the test pins) are closed; this
drop sub-case is the deliberate shared-ownership trade-off of `'static`
op futures. Suggested follow-up if the maintainer wants parity: a
handle-`Drop`-set finished flag in `TxState` checked by `lock_active`.
Severity Low: observable misbehaviour is `Ok`-without-effect plus deferred
rollback, requiring an escaped future raced with handle drop.

### 5. (Medium, pre-existing, out of this commit's scope) TursoTx ops-after-finish still execute in autocommit

`TursoTx` (`turso_v2.rs:530-532`) is unchanged by this commit: op futures
clone the turso `Connection` at call time (`turso_v2.rs:598-599`), and
`commit`/`rollback` (`turso_v2.rs:567-588`) execute on the owned connection
— a future created before commit, polled after, runs on the same
connection in autocommit. This is precisely the F7 hazard, alive on the
Turso backend, and is already tracked as such (`docs/audit/defects.md:91`,
B7-D03 "TursoTx ops-after-finish remains", status open/partially fixed).
Not a regression of 9d6c220e and outside its SQLite/PG scope, but the
"native TxState" closure must not be read as covering all transactional
backends. No Turso escaped-op test exists.

### 6. (Low) InMemTx escaped ops after commit/rollback return Ok on a detached snapshot

`InMemTx` has no finished state: commit `mem::take`s the snapshot
(`v2.rs:967-979`), rollback is a no-op (`v2.rs:981-983`), and ops
(`v2.rs:986-1121`) keep mutating the snapshot. An op future polled after
finish returns `Ok` with no effect on storage (never an autocommit leak —
the snapshot is detached). Backend-contract divergence from SQLite/PG's
typed error; Low because InMem is the reference/test backend and no
corruption is reachable.

### 7. (Low) Test determinism — core tests sound; two setups remain timing-based

- `sqlite_cancelled_commit_future_does_not_poison_pool`
  (`sqlite_v2.rs:971-1013`) is deterministic in outcome: a holder task
  locks the `TxState` inner mutex under oneshot control (lines 986-998),
  so `commit()` provably cannot proceed; the 50 ms timeout cancels a
  provably-blocked future regardless of machine speed, and
  `assert!(cancelled.is_err())` (line 996) fails loudly if it ever
  completed instead. No sleeps.
- `sqlite_dropped_tx_rolls_back_before_pool_reuse` (pool=1, lines
  946-968) and the escaped-op test are fully sequential/deterministic.
- `sqlite_cancelled_begin_does_not_poison_pool` (lines 1045-1073) aborts
  the second begin after a 50 ms `sleep` (line 1059). The abort *point*
  is timing-chosen, but the asserted property (pool usable afterwards)
  must hold at every possible abort point, so the oracle does not depend
  on the timing — setup-timing only. It remains a pool-sanity test more
  than a mutant discriminator for the begin path (per prior review).
- `sqlite_tx_second_begin_waits_for_first_commit` (lines 924-943) is a
  negative assertion on an 80 ms timeout (line 932); it passes because
  sqlx's SQLite default `busy_timeout` is 5 s
  (`sqlx-sqlite-0.9.1/src/options/mod.rs:204`), so the second
  `BEGIN IMMEDIATE` cannot return within 80 ms. Fragile to a future
  busy_timeout change, and the dropped `JoinHandle` detaches the blocked
  begin task. Pre-existing test; Low.
- Test DBs use `std::env::temp_dir()` (`sqlite_v2.rs:839`); with the
  prescribed `TMPDIR=$PWD/target/tmp` they land in `target/tmp` as
  required on this machine (all runs below used it).

### 8. (Low, carried) PG live behaviour NOT RUN; no PG regression variants exist

PG halves are verified by identical construction (shared `TxState`, same
`lock_active`/`take` discipline), sqlx-postgres source reading (Finding 1),
and all-features compilation. The only PG tests
(`postgres_v2.rs:811,832`) are `CI_POSTGRES`-gated and there are no PG
dropped-tx / cancelled-commit / escaped-op variants. Redis is untouched by
this commit; live Redis tests NOT RUN.

### 9. (Info) Lean disposition

The commit message discloses that the transaction-lifecycle state machine
is new pure policy surface whose formal spec extension is a follow-up
(B9-D01 proof-impact declaration in PR). No Lean gate was run or claimed
by this review; executable tests pin the SQLite transitions (Finding 3).
Recorded as disclosed, not counted against the F4–F7 closure verdict.

### 10. (Verified sound) Polling M2 test really detects premature ack

The new `drop_after_buffering_before_first_yield_does_not_acknowledge`
(`crates/teloxide/tests/polling_prefetch_offset.rs`) drives the stream with
manual polls until a batch is buffered but unyielded, asserts no prefetch
request was issued, drops the stream, and asserts the recreated stream
re-requests offset 0. Production watermark discipline is at
`polling.rs:516-519` (advance on yield only) and `polling.rs:564-578`
(buffer-only + Pending, no prefetch). My local premature-ack mutant
(advance `last_issued_offset` at buffer time) made the test fail
immediately with the recreated stream requesting offset 12 instead of 0 —
see Test runs. The test is a genuine discriminator, not a tautology.

## Test runs

All in `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp`. Mutants were local-only, uncommitted, restored
byte-identical (md5-verified below).

| Run | Result |
|---|---|
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib sqlite_v2` (prescribed, baseline) | **PASS** 11/11, 0 failed (36 filtered out ⇒ 47 lib tests total with these features, matching the commit's "47/47" claim) |
| `cargo clippy -p teloxide-storage --all-features` (prescribed) | **PASS**, exit 0, no warnings emitted (also serves as PG/Redis compile evidence) |
| `cargo test -p teloxide --test polling_prefetch_offset drop_after_buffering_before_first_yield_does_not_acknowledge` (baseline) | **PASS** 1/1, 0.05 s |
| Mutant: `lock_active` `None`-check removed (`v2.rs:137-141`) → `sqlite_op_created_before_rollback_fails_after_rollback` | **FAILED as expected**: panicked `lock_active checked` at `sqlite_v2.rs:520` (future reached the `expect` instead of a typed Err; see Finding 3 note) |
| Mutant: premature-ack at buffer time (`polling.rs`, advance watermark in the `Ok(updates)` buffer branch) → `drop_after_buffering_before_first_yield_does_not_acknowledge` | **FAILED as expected** in 0.04 s: recreated stream issued request 2 with offset **12** instead of expected **0** (server assert at `polling_prefetch_offset.rs:347`, propagated via `spawn_blocking` unwrap) — M2 test discriminates |
| Post-restore re-runs: `sqlite_v2` subset; full `polling_prefetch_offset` file | **PASS** 11/11; **PASS** 3/3 |
| Restore verification | md5 identical pre/post mutant for both files (`v2.rs` `6b9b8ceb…`, `polling.rs` `a585f28e…`, `sqlite_v2.rs` untouched `94fa6c0c…`); `git diff` empty; `git status` shows only the pre-existing untracked `scripts/audit_inventory.py` (present before this review) plus this new review file |
| PostgreSQL live tests (dropped-tx / cancelled-commit / escaped-op / contract) | **NOT RUN** — no PG service; tests `CI_POSTGRES`-gated, PG variants of the new tests do not exist (Finding 8) |
| Redis live tests | **NOT RUN** — untouched by this commit; all-features compile only |
| Lean formal gate | **NOT RUN** in this review — disclosed follow-up per commit message (Finding 9) |

## Final verdict

**accept-with-notes** — F4, F5, F6 are constructively closed for SQLite/PG
(no detached task, no library `mem::forget`, explicit rollback/commit
errors propagate, sqlx Drop queues rollback in-band before pool reuse —
including across failed/cancelled BEGIN through the retry loop, which
accumulates nothing), and F7 is closed for commit/rollback escaped futures
on SQLite/PG with a mutant-killed test. Notes: drop-with-outstanding-
futures `Ok`-without-effect semantics (Finding 4, Low), Turso F7 residual
(Finding 5, Medium, pre-existing/tracked), InMem divergence (Finding 6,
Low), inherited sqlx drop-rollback error swallowing (Finding 1/F4
residual, Low), PG live NOT RUN (Finding 8, Low), timing-based test setups
(Finding 7, Low), Lean follow-up disclosed (Finding 9). The polling M2
test independently verified as a real premature-ack discriminator.
