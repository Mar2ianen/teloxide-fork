# HUNTPGD6 fix review — commit 612788eb

Independent read-only review of `612788eb` ("test(storage): PG live twin of
D6 rollback fencing pin (CI-executed)") at HEAD
`612788eb616829f04b3916060b3bdf9144a82c49` in worktree
`/home/chechulin/Projects/teloxide-audit-wt`. The commit adds one test,
`postgres_tx_rollback_never_reissues_fencing`
(`crates/teloxide-storage/src/postgres_v2.rs:891-934`), and nothing else
(1 file, +45 lines). No production code was modified by this review.

## Verdict

**accept-with-notes**

The pin correctly mirrors the SQLite D6 pin
(`sqlite_tx_rollback_never_reissues_fencing`, `sqlite_v2.rs:1318-1361`):
in-transaction acquire → rollback → autocommit acquire, asserting fencing
strictly increases across rollback, the stale (rolled-back) lease neither
renews nor releases the new holder, and the current lease renews and
releases (the current-release assertion is one step stronger than the
SQLite twin, which stops at renew — a harmless strengthening). The CI
`test` job really executes it (service postgres, workflow-level
`--cfg CI_POSTGRES`, databases created before the test step, feature
`full` enabling `postgres-storage-nativetls`). Both required compile
configurations succeed locally. No local live pass was possible (no PG
server on this machine, port 5432 closed) — that is the declared gating
of this test family, not a defect of the commit; the first live run is
CI on push/PR. The in-tx draw mutant is killed by the pin's first
assert, as traced in Findings.

Notes (non-blocking):

- Live evidence is compile-only locally; CI execution is established by
  workflow inspection, not by an observed green run of this test.
- The pid-only scope (`v2-txrollback-{pid}`) follows the pre-existing
  sibling PG tests (`v2-tx-{pid}`, `v2-contract-{pid}`). Within one test
  process the three prefixes are distinct scope strings, and lease rows
  are keyed by `(scope, key)`, so parallel tests in the same process do
  not collide. Across processes sharing one database the pid is the only
  discriminator (same inherited pattern as the siblings); mitigated in
  practice by fresh CI service databases, the test ending with
  `release` (deadline set to 0), and a 30 s TTL bound.

## Findings

### 1. Pin mirrors the SQLite pin on the PgTx path — correct

`postgres_v2.rs:905-933` performs exactly the SQLite sequence:
`tx.acquire` (PgTx, `postgres_v2.rs:754-801`) → `tx.rollback()` →
autocommit `storage.acquire` → asserts, in order:
`current.fencing_token() > rolled.fencing_token()` (918-923),
`!renew(rolled)` (924-927), `!release(rolled)` (928-931),
`renew(current)` (932), `release(current)` (933).

Semantics line up with the storage code:

- PgTx acquire reads the in-tx row fencing (absent ⇒ 0, line 771-779)
  and draws via `draw_tx_fencing(&fencing_counter, row)` (line 780) —
  the shared per-instance counter declared at line 28 and cloned into
  every tx at `begin_tx` (line 446). `draw_tx_fencing` (`v2.rs:577-589`)
  CAS-advances the counter to `max(counter, row).saturating_add(1)` and
  returns it; the counter lives outside the transaction, so a rolled
  back draw is burned, never reissued by this instance.
- Autocommit acquire (`postgres_v2.rs:326-372`) draws the same way
  (line 351) against the post-rollback row.
- `renew`/`release` are fencing-guarded updates
  (`postgres_v2.rs:374-417`): a mismatched token affects 0 rows and
  returns `false`.

Scope uniqueness: the scope is `v2-txrollback-{pid}` (line 902). The
other two PG tests in the same module use `v2-tx-{pid}` (line 875) and
`v2-contract-{pid}` (line 940) — distinct strings, hence distinct
`(scope, key)` lease rows. Each test also opens its own
`PostgresKvStorage` (own pool, own counter `Arc`), so parallel tests in
one process share neither rows nor the counter. No collision.

### 2. Mutant trace: `row+1` only in PgTx::acquire is killed by the first assert

Counter start: `PostgresKvStorage::open` seeds the per-instance counter
at 0 (`postgres_v2.rs:81`: `AtomicU64::new(0)`). A fresh storage instance
is opened per test, so no other test in the same process can have
advanced this instance's counter beforehand.

Correct code (fresh database, no pre-existing lease row for the key):

| Step | Row fencing seen | Counter before | Draw | Counter after |
|---|---|---|---|---|
| tx acquire | 0 (absent) | 0 | `max(0,0)+1 = 1` | 1 |
| rollback | row insert undone (absent again) | 1 | — | 1 |
| autocommit acquire | 0 (absent) | 1 | `max(1,0)+1 = 2` | 2 |

`rolled = 1`, `current = 2`; `2 > 1` passes. Stale renew/release miss on
fencing (row holds 2, stale handle holds 1) ⇒ `false`; current
renew/release match ⇒ `true`.

Mutant (PgTx acquire replaced by `row + 1`, autocommit untouched):

| Step | Row fencing seen | Counter before | Draw | Counter after |
|---|---|---|---|---|
| tx acquire | 0 (absent) | 0 | `0+1 = 1` (counter untouched) | 0 |
| rollback | row insert undone (absent again) | 0 | — | 0 |
| autocommit acquire | 0 (absent) | 0 | `max(0,0)+1 = 1` | 1 |

`rolled = 1`, `current = 1`: the token is reissued to the next holder
exactly as D6 describes. The pin fails at its first assertion
(`current.fencing_token() > rolled.fencing_token()`, lines 918-923,
printing `1 vs 1`). The stale renew/release asserts behind it would
also fail under the mutant (the rolled handle's token 1 would match the
new row), but execution stops at the strictly-greater assert. The
conclusion is robust to a leftover row from a previous run: with a
pre-existing row fencing `r`, the mutant yields `rolled = current =
r+1` (autocommit `max(0, r)+1`), still failing the same assert, while
correct code yields `rolled = max(0,r)+1`, `current = rolled+1`.

### 3. CI really executes this test

Workflow `.github/workflows/ci.yml`:

- Line 19 (workflow-level `env`): `RUSTFLAGS: "--cfg CI_POSTGRES ..."`
  applies to every job, so `#[cfg_attr(not(CI_POSTGRES), ignore)]`
  (line 892) does not ignore the test in CI.
- Job `test` (lines 122-259) provisions the `postgres` service
  (lines 130-143, user `teloxide`, port 5432), creates
  `test_postgres_json` (line 215 — the exact database in the default
  `test_url()`, `postgres_v2.rs:864-868`), then runs the tests
  (line 222): `cargo test --locked --tests --verbose ${matrix.features}`
  with `full` (stable/beta/msrv) or `full nightly` (nightly).
  `teloxide`'s `full` forwards `postgres-storage-nativetls`
  (`crates/teloxide/Cargo.toml:102-109`), which gates the `postgres_v2`
  module (`crates/teloxide-storage/src/lib.rs:63-64`); `--tests`
  includes lib unit tests, so `postgres_v2::tests::*` runs.
- On the stable leg, the "Native Storage V2 conformance" step
  (lines 224-230) additionally runs
  `cargo test -p teloxide-storage --lib --features full,turso-storage v2`;
  the `v2` filter matches the full test path
  `postgres_v2::tests::postgres_tx_rollback_never_reissues_fencing`.
- `ci-pass` gates on this job (lines 44-52). The pin is not orphaned.

### 4. No other findings

- The commit touches only the test module; gating idiom matches the two
  sibling PG tests exactly.
- Test terminates the lease (`release(current)`) and uses a 30 s TTL;
  the stale-handle probes happen before the current release, so
  assertion order cannot mask a stale-release bug.

## Test runs

Local machine state: no PostgreSQL server reachable (port 5432 closed),
so live execution with `CI_POSTGRES` was neither attempted nor expected
to connect; only `--no-run` builds were run, as required. HEAD verified:
`612788eb616829f04b3916060b3bdf9144a82c49` (only pre-existing untracked
`scripts/audit_inventory.py`, untouched).

| Command | Result |
|---|---|
| `cargo test -p teloxide-storage --lib --features postgres-storage-nativetls --no-run` | PASS — builds; 1 pre-existing `dead_code` warning for `inner_for_test` (`v2.rs:211`), unrelated to this commit (not `-Dwarnings`) |
| `RUSTFLAGS="--cfg CI_POSTGRES" cargo test -p teloxide-storage --lib --features postgres-storage-nativetls --no-run` | PASS — builds; same pre-existing warning |
| `strings` on the CI-cfg test binary | PASS — `postgres_v2::tests::postgres_tx_rollback_never_reissues_fencing` present in the compiled test harness |
| Live run of the pin against PG | NOT RUN (no local PG server; by design CI-executed) |

Mutant was traced by reading the draw code (read-only review; no mutant
was applied), per Finding 2.
