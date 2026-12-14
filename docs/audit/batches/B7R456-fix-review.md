# B7R-04/05/06 fix review — commit 2a00f9eb (legacy PG advisory lock, SQLite single-decode recovery, Turso non-BLOB errors)

Independent adversarial review of commit `2a00f9eb` in worktree
`/home/chechulin/Projects/teloxide-audit-wt`, against B7R-04/05/06 in
`docs/audit/batches/B7-review.md`. Method: full diff re-read (3 files,
55 insertions / 23 deletions, no lockfile or dependency change),
V2-pattern and sqlx 0.9.1 registry-source reading for the PG paths,
census of every `get_value` / `SELECT value` / `read_current` site in
`turso_v2.rs` and every `deserialize` / `expect` site in
`sqlite_storage.rs`, prescribed sqlite and Turso test runs, a
temporary Err-then-Ok stateful-serializer test plus the prescribed
double-decode `expect` mutant, and a temporary Turso TEXT-row probe —
all temporary changes reverted byte-identical (md5-verified, below).
Live PostgreSQL NOT RUN (no `CI_POSTGRES` env, no `pg_isready` in this
environment); the PG assessment is code- and sqlx-source-derived.

## Verdict

**accept-with-notes.** B7R-04 is sound by construction: the advisory
lock is taken inside the migration transaction before `CREATE TABLE`,
on the transaction's own connection, with the same keying discipline
as the already-reviewed V2 backend, and every error exit drops the
sqlx `Transaction`, which queues a rollback before the connection is
recycled. B7R-05 is sound and dynamically demonstrated: recovery now
decodes exactly once, returns the first decode error on version
mismatch without writing, keeps the identical conditional-UPDATE
repair path, and holds no serializer error across an await; the
reintroduced double-decode `expect` mutant panics on an Err-then-Ok
serializer exactly where the original defect did. B7R-06 is fixed at
two of its three sites: `read_current` and non-transactional `get`
now return `ConversionFailure` for non-BLOB/non-NULL values with
Blob/Null behaviour unchanged, transitively covering `observe` and
all conditional ops on both handles. The residual is that
`TursoTx::get` duplicates the value query instead of using
`read_current` and still maps any non-Blob value to `Ok(None)` —
demonstrated live with an out-of-band TEXT row (Low, same class and
precondition as B7R-06). Notes: the TursoTx miss, the absence of any
committed test pinning the three new branches, and PG live evidence
still outstanding (constructional only).

## Findings

### 1. (Verified sound, constructional) B7R-04 legacy PG `open`: lock inside the migration transaction, CREATE error cannot leave a hanging transaction, concurrent open serialises then no-ops

`crates/teloxide-storage/src/postgres_storage.rs:68-77` is now
`pool.begin()` → `SELECT pg_advisory_xact_lock(hashtext('teloxide-storage-legacy-schema-v1')::bigint)`
→ the `CREATE TABLE IF NOT EXISTS teloxide_dialogues` body
(`postgres_storage/queries/create_teloxide_dialogues.sql:1-4`) →
`migration.commit()`, with both statements executed on
`&mut *migration` (the transaction's own connection, not the pool).
This mirrors the V2 backend's reviewed pattern
(`postgres_v2.rs:37-77`) statement-for-statement; the lock key string
differs (`legacy-schema-v1` vs `v2-schema-v1` at `postgres_v2.rs:44`),
so legacy and V2 schema installation do not serialise against each
other — correct, since they install disjoint tables. A 32-bit
`hashtext` collision would cause at worst false sharing (extra
serialisation), never incorrectness, and lock ordering is consistent
(advisory first, table DDL second) in both backends.

Concurrent-open semantics: the second `open` blocks inside
`pg_advisory_xact_lock` holding only its just-`BEGIN` transaction —
`BEGIN` itself takes no table locks, and the advisory lock precedes
any DDL in both racers, so there is no lock-order inversion and no
deadlock. When the first migrator commits, the xact-scoped lock
releases; the second's `CREATE TABLE IF NOT EXISTS` then runs under
READ COMMITTED (sqlx issues a plain `BEGIN`) with a fresh statement
snapshot, observes the committed table, and no-ops. If the first
migrator instead rolls back, the second performs the CREATE itself.
Either way exactly one schema installation takes effect and no
`pg_type_typname_nsp_index` (23505) race remains reachable — the
precise race B7R-04 documented. Error exits leave nothing hanging:
the lock statement and the CREATE both propagate with `?`, dropping
`migration`; sqlx-core 0.9.1 `Transaction::drop` with `open == true`
calls `start_rollback`, and sqlx-postgres 0.9.1
`PgTransactionManager::start_rollback` (`transaction.rs:69`) queues
the `ROLLBACK` simple query on that connection and decrements its
depth before the connection returns to the pool — so the next
borrower never inherits the aborted transaction or its advisory
lock. (On the `open` error path the local `PgPool` is additionally
dropped with the function return.) A failed `migration.commit()`
takes the same exit: in sqlx-core, `commit()` propagates the error
via `?` before `open = false` is reached, so drop-still-queues-
rollback applies there too. A server-side `statement_timeout`
cancelling the lock wait surfaces as an ordinary `open` error plus
the queued rollback — acceptable, same as V2.

Evidence boundary: this environment has no PostgreSQL (`CI_POSTGRES`
unset, no `pg_isready`), so the concurrent-open and CREATE-failure
claims are **constructional** — code reading plus pinned sqlx 0.9.1
source plus the V2 precedent. No committed test exercises concurrent
legacy `open` (grep: no `PostgresStorage::open` caller in tests);
that remains a CI-gated follow-up, not a code defect.

### 2. (Verified sound) B7R-05 single-decode recovery: no panic path, Send boundary preserved by the block structure, repair semantics unchanged

The undecodable branch (`sqlite_storage.rs:337-356`) now captures the
single `deserialize(&current.dialogue)` result inside its own block
and reduces it to `Option<D>` (`decoded_existing`); the old second
decode + `.expect("current row was just observed undecodable")` is
gone, and a census confirms no `expect`/`unwrap` remains in
production code in this file (all hits are at line ≥460, inside
`#[cfg(test)]`).

Send boundary: decode_err's lifetime is confined to the block. On
the mismatch arm it is *moved* into the returned
`Err(SerdeError(decode_err))` (`:351`) which exits the async block
immediately — no await intervenes. On the version-match arm it is
dropped at the end of that match arm, before `decoded_existing` is
bound and long before the repair branch's first await (the UPDATE at
`:360-372`). What crosses that await is only `Option<D>` with
`D: Send` (`recover_dialogue` bound at `:253`). This is not merely
code-reading: the impl leaves the serializer error type unbounded by
`Send` (only `Debug + Display`), yet the generic code compiles into
the `Send` `BoxFuture` — if the error could be live across an await,
the generic impl itself would not compile. The all-features
compile/clippy runs below corroborate.

Semantics versus the parent code are preserved point-for-point.
`Ok` → `Existing(existing)` (unchanged). First-decode `Err` with
`current_version == expected` → the identical conditional UPDATE
(chat_id + rowid + exact dialogue bytes + generation guard, binds
and SQL byte-identical to the parent) → `Recovered(fresh)` on
`rows_affected != 0`, with the untouched lost-race re-read behind it
(`:377-388`, itself a single decode with `?`-propagated `SerdeError`,
no `expect`). First-decode `Err` with mismatch → `SerdeError` and
no write, exactly the old guard outcome, now carrying the **first**
error (for the pure built-in serializers the old second decode was
deterministic and produced the same error on the same bytes, so no
observable change there). The Err-then-Ok stateful case that
panicked before now resolves through whichever arm the first decode
selects — mismatch returns the first error without writing; match
repairs, which is also what the old `.ok()`-discriminant code did on
the match path (it never re-decoded there). Note the branching
authority is thus explicitly the first decode, as the old code's
discriminant already implied.

Dynamically demonstrated (temporary test, removed after use): a
serializer whose first armed `deserialize` returns
`Err("first-decode-error")` and whose second returns `Ok(...)`,
driven through the same delete-and-recreate-same-bytes setup as the
committed stale-token test. On the fixed code the call returns
`Err(SerdeError("first-decode-error"))`, the row is untouched, and
the armed-call counter asserts exactly **1** decode. With the mutant
(second decode + `expect` restored in the mismatch arm) the same
test panics at the `expect` — see Test runs. The fix is therefore
genuinely pinned by a killable test, even though that test is not
committed (Finding 5).

### 3. (Verified sound at two sites) B7R-06 Turso: non-BLOB is `ConversionFailure`, Blob/Null unchanged, all `read_current` callers propagate

`read_current` (`turso_v2.rs:148-159`) and non-transactional `get`
(`:198-204`) now match `Blob → Some(bytes)`, `Null → None/absent`
(unchanged, including the missing-row `Ok(None)` in `get`), and any
other value → `turso::Error::ConversionFailure("…value must be BLOB
or NULL, got {other:?}")`. Mapping is immediate and unretried:
`with_conn` only retries `Busy`/`BusySnapshot`/write-write-conflict
(`is_conflict`, `:53-56`), so a corrupt row fails in one attempt as
`StorageError::Backend` via `backend_err` (`:49-51`) instead of
burning the retry loop. Every `read_current` caller propagates with
`?`/`map_err(backend_err)?` — non-tx `observe` (`:273`),
`insert_if_absent` (`:317`), `replace_if_version` (`:377`),
`remove_if_version` (`:418`); tx `observe` (`:722`),
`insert_if_absent` (`:764`), `replace_if_version` (`:811`),
`remove_if_version` (`:848`) — so `observe` no longer reports a TEXT
row as `Absent`, conditional ops no longer report `Changed{None}`/
`VersionConflict` for one, and the `insert_if_absent` tombstone-retry
arm (`:330`, `_ => Ok(None)`) is *not* a silent site: on a TEXT row
`read_current` now errors before that match is reached; the arm only
sees genuine tombstone/absent states. Dynamically confirmed with a
temporary probe (removed after use): an out-of-band TEXT row
inserted through a raw `turso::Connection` into the BLOB-affinity
(no-affinity) column makes both non-tx `get` and `observe` return
`Err` on the fixed code. Minor nit, same sites: the error message
Debug-formats the whole corrupt value, so a large TEXT payload would
be echoed unbounded into the error string; a variant-only message
would be tidier. Behavioural impact nil.

### 4. (Low) B7R-06 residual: `TursoTx::get` is a third site and still silently returns `Ok(None)` for non-BLOB

The commit fixes the two sites it names, but `turso_v2.rs` has
exactly three `get_value` sites (census: `:148`, `:198`, `:656`).
`TursoTx::get` (`:656-659`) does **not** go through `read_current` —
it issues its own `SELECT value …` (`:650`) and still ends in
`_ => Ok(None)`, collapsing Text/Integer/Real (and legitimately
Null, the only arm that should collapse) to "absent". By contrast
`TursoTx::observe` (`:722`) does use `read_current` and is covered.
The consequence is an intra-backend inconsistency introduced by
this commit's partial coverage: the same TEXT row errors from
`TursoKvStorage::get`/`observe` but reads as absent from
`TursoTx::get`. Demonstrated live with the same temporary probe as
Finding 3: after the non-tx `get`/`observe` assertions passed, the
tx assertion failed with `TursoTx get on TEXT must err, got
Ok(None)`. Severity stays Low — same precondition as B7R-06
(out-of-band writes to a crate-owned table) and reachable only via
the transactional handle — but it is the same defect class surviving
in the same commit, and the commit message's blanket
"read_current/get" claim overstates coverage. One-line follow-up:
mirror the Null/other arms from `:200-203` at `:656-659` (or route
tx `get` through `read_current` and drop the version). No other
silently-None value sites exist in the file: the remaining typed
reads are `get::<i64>` for version/fencing (`:160`, `:457`, `:885`),
which propagate turso conversion errors via `?`.

### 5. (Low) Evidence gap: no committed test pins any of the three new branches

The commit adds no test. Its "Storage suite 59/59 PASS" claim is
accurate for the pre-existing suite (reproduced below: 59 passed,
4 ignored under `--all-features`), but those tests exercise none of
the new behaviour: no stateful-serializer recovery test (B7R-05),
no TEXT-row Turso test (B7R-06 — every Turso test writes BLOBs), and
no concurrent legacy-PG `open` test (B7R-04, live-gated in any case).
All three branches are currently constructional in-repo; the dynamic
evidence in this review (Findings 2–4) came from temporary probes
that were reverted per the review protocol. Recommended follow-ups,
in order of cost: commit the in-module stateful-serializer test
(plain `#[tokio::test]`, no service needed); commit a file-backed
Turso TEXT-row test asserting `Err` from `get`/`observe`/tx-`get`
(helpers already exist in the test module); gate a concurrent
`PostgresStorage::open` test on `CI_POSTGRES` like the other live PG
tests. Until then a future refactor can silently reintroduce all
three defects with the suite still green.

## Test runs

All in `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp`. Temporary test/mutant changes were
local-only, uncommitted, and restored byte-identical (md5-verified).

| Run | Result |
|---|---|
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib` (prescribed sqlite suite) | **PASS** 50/50, 0 failed |
| `cargo test -p teloxide-storage --features turso-storage --lib` (prescribed Turso suite) | **PASS** 29/29, 0 failed (incl. `turso_tx_*`, MVCC conflict/retry tests) |
| `cargo test -p teloxide-storage --all-features --lib` (commit's claimed suite) | **PASS** 59 passed, 0 failed, 4 ignored — matches the commit message's "59/59" |
| `cargo clippy -p teloxide-storage --all-features --lib` | **PASS**, exit 0, no warnings (also compile evidence for the generic Send bound in Finding 2) |
| Temporary stateful-serializer test on fixed code (`temp_stateful_serializer_err_then_ok_no_panic`, Err-then-Ok armed serializer, stale-token recreate setup) | **PASS**: `Err(SerdeError("first-decode-error"))`, row untouched, armed decode counter == 1 |
| Mutant (prescribed): double-decode + `.expect("current row was just observed undecodable")` restored in the mismatch arm → same temporary test | **FAILED as expected**: panicked at the restored `expect` (`sqlite_storage.rs:356` under mutant) — the single-decode fix is genuinely pinned |
| Temporary Turso TEXT-row probe (`temp_turso_text_row_is_error_not_absent`, out-of-band TEXT inserted via raw connection) | **Partial**: non-tx `get` → `Err` ✓, `observe` → `Err` ✓, then **FAILED as expected**: `TursoTx get on TEXT must err, got Ok(None)` — Finding 4 demonstrated live |
| Post-restore re-runs: sqlite suite / Turso suite | **PASS** 50/50 / 29/29, exit 0 |
| Restore verification | `sqlite_storage.rs` md5 identical pre/post (`ed62b946eb2287ef6ba69eb34c1d8c92`), `turso_v2.rs` md5 identical pre/post (`8863132632445bde3d02bcbfdcc0c75a`); `git diff HEAD` empty; `git status` shows only pre-existing untracked `docs/audit/batches/B6R01-fix-review2.md` and `scripts/audit_inventory.py`, plus this new review file |
| PostgreSQL live concurrent-open / CREATE-failure tests | **NOT RUN** — no `CI_POSTGRES`/`DATABASE_URL` env and no `pg_isready` binary in this environment; Finding 1 is constructional (code + sqlx 0.9.1 source + V2 pattern) |
| Lean formal gate | **NOT RUN** in this review; no proof claim made or assessed |

**Final: accept-with-notes** — B7R-04 (advisory lock inside the
migration transaction, drop-rollback on every error exit verified
against sqlx 0.9.1 source, second opener waits then no-ops; live PG
NOT RUN) and B7R-05 (single decode in its own block, first error
returned on mismatch, identical repair UPDATE, no serializer error
across an await, mutant killed dynamically) are sound; B7R-06 is
sound at `read_current` and non-tx `get` with Blob/Null semantics
unchanged and all `read_current` callers propagating, but
`TursoTx::get` still silently maps non-BLOB to `Ok(None)`
(Low, demonstrated live). Notes are that one-site TursoTx residual,
the unbounded `{other:?}` echo in the new error message (nit), and
the absence of committed tests for all three new branches.
