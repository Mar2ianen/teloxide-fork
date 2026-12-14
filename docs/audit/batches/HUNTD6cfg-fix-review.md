# HUNT-D6 cfg-gate fix review — commit 6eaa947d

- **Worktree / HEAD:** `teloxide-audit-wt` @ `6eaa947d` (verified:
  `git log --oneline -1` = `6eaa947d fix(storage): gate draw_tx_fencing to
  SQL-backend features (CI dead-code)`), full SHA
  `6eaa947d774075f6c0382ffe83bb44c91dca69df`.
- **Context:** statistics CI `test(all)` failed with dead-code
  (`-D warnings`) on `draw_tx_fencing` (`crates/teloxide-storage/src/v2.rs`,
  introduced by D6 commit `9ad80ddd`) in feature-less builds of
  `teloxide-storage`, because its only callers live in the feature-gated
  `sqlite_v2` / `postgres_v2` / `turso_v2` modules. The fix adds a
  five-feature `#[cfg(any(...))]` gate to the helper; the only other change
  appends a cfg-gate note to the HUNT-D6 row in `docs/audit/defects.md`
  (status unchanged, still "fixed (review pending)").
- **Method:** adversarial read of `git show 6eaa947d`, the D6 origin commit
  `9ad80ddd`, module gates in `lib.rs`, all six call sites, and the full
  feature graph in `crates/teloxide-storage/Cargo.toml`; clippy `-D warnings`
  across the required and extra feature combinations below (an mtime-only
  `touch` of `v2.rs` was used once to defeat the clippy cache; `git diff`
  for `crates/teloxide-storage/` is empty). `TMPDIR=$PWD/target/tmp`
  throughout. This review made no production edits and no commit.
  Unrelated concurrent modifications (`teloxide-auth` HUNT-O1 work) appeared
  in the shared worktree during the review; they were not touched and no
  run below depends on them (`teloxide-storage` does not depend on
  `teloxide-auth`).

## Verdict

accept

The gate is exact, not approximate: the helper's cfg union is set-equal to
the union of its caller modules' gates, so no feature combination can
compile the helper without a caller (the original dead-code failure) or a
caller without the helper (a hard compile break). Every required clippy
combination is clean under `-D warnings`, the feature-less
`--all-targets` build (library + tests + bench) is also clean, and the D6
regression pin is alive in the SQL-feature test run (50 passed, 2 ignored
Postgres-live tests).

## Findings

### 1. Cfg parity is exact — no orphan-helper or missing-helper combination (task 1)

The helper gate added at `v2.rs:556-562` is:

```rust
#[cfg(any(
    feature = "sqlite-storage-nativetls",
    feature = "sqlite-storage-rustls",
    feature = "postgres-storage-nativetls",
    feature = "postgres-storage-rustls",
    feature = "turso-storage"
))]
pub(crate) fn draw_tx_fencing(...)
```

Module gates in `crates/teloxide-storage/src/lib.rs`:

| Caller module | Gate (`lib.rs`) | Features |
|---|---|---|
| `sqlite_v2` | lines 39-40 | `sqlite-storage-nativetls`, `sqlite-storage-rustls` |
| `postgres_v2` | lines 63-64 | `postgres-storage-nativetls`, `postgres-storage-rustls` |
| `turso_v2` | lines 45-46 | `turso-storage` |

Helper-present ≡ (sqlite-nativetls ∨ sqlite-rustls ∨ postgres-nativetls ∨
postgres-rustls ∨ turso) ≡ (sqlite_v2 ∨ postgres_v2 ∨ turso_v2) present.
The two propositions are the same predicate over the same (possibly
workspace-unified) feature set, so parity holds under feature unification
as well as for every individual selection. Sub-cases checked:

- **No SQL feature** (`--no-default-features`, `redis-storage` only,
  `dialogue` only, serializers only): helper absent, no caller compiled —
  the original CI failure is gone (clippy PASS, §Test runs).
- **Exactly one SQL feature:** helper present with exactly that backend's
  module. Probed individually for `turso-storage`,
  `postgres-storage-rustls`, `sqlite-storage-rustls` (PASS); the
  nativetls twins enter through identical gate arms.
- **`full`:** enables `sqlite-storage-nativetls` +
  `postgres-storage-nativetls` (not turso/rustls); helper and both caller
  modules present together (clippy `--features full` PASS).

### 2. All six call sites are unconditional production code inside the gated modules

`crate::v2::draw_tx_fencing` has exactly six call sites (grep over the
crate): autocommit `LeaseStorage::acquire` and in-tx `LeaseStorage::acquire`
in each of `sqlite_v2.rs` (lines 370, 821), `postgres_v2.rs` (351, 780),
`turso_v2.rs` (471, 948). None sits under an inner `#[cfg]`, `#[cfg(test)]`,
or target gate — each module, when compiled at all, calls the helper from
non-test code. There is therefore no feature/target combination in which a
caller module compiles but its call sites are cfg'd away while the helper
would be dead, and none in which a call site exists without the helper.
No test in `v2.rs` references the helper (grep: definition only), so
feature-less `cfg(test)` builds do not need it either.

### 3. `dialogue`, `cloudflare-sqlite-storage`, and `sqlx` cannot smuggle in a caller (task 1)

From `crates/teloxide-storage/Cargo.toml` (lines 29-94) and `lib.rs`:

- **`dialogue`** (line 78) = `dep:teloxide-core`, `dep:tokio`,
  `tokio/sync`. It enables `in_mem_storage`/`trace_storage` (and
  `atomic-dialogue-storage` just re-enables `dialogue`, line 79). It does
  **not** imply any SQL-backend feature, so `sqlite_v2`/`postgres_v2`/
  `turso_v2` stay out, and the helper is correctly absent. The legacy
  `sqlite_storage`/`postgres_storage` modules require `dialogue` **and** a
  SQL feature (`lib.rs` lines 30-34, 57-61), but they never call
  `draw_tx_fencing` (grep: no hits outside the three `_v2` modules), so
  they create no dependency on the helper in either direction.
- **`cloudflare-sqlite-storage`** (line 31) = `dep:worker` only; the
  `worker` dependency itself exists only under
  `target_os = "emscripten"` (lines 117-118), and `cloudflare_sqlite_v2`
  is gated `cfg(all(feature = "cloudflare-sqlite-storage",
  target_os = "emscripten"))` (`lib.rs` lines 17-20). The feature implies
  none of the five gate features, and `cloudflare_sqlite_v2.rs` contains
  no reference to `draw_tx_fencing`, `sqlite_v2`, `postgres_v2`, or
  `turso_v2` (grep: no matches). On a host target the feature is inert for
  module inclusion; on emscripten it still cannot enable a caller or need
  the helper. Parity is a purely feature-level predicate (none of the
  three caller gates has a target component), so the target dimension
  cannot break it. The emscripten-target compile itself was NOT RUN
  locally (host-only runs below; emscripten remains the CI `workerd`
  gate, as before this commit).
- **`sqlx`** (line 38, compatibility alias) = `dep:sqlx`, `sqlx?/sqlite`,
  `sqlx?/postgres`. It enables the `sqlx` dependency but none of the
  `*-storage-*` features, so again no caller module and no helper —
  consistent on both sides.
- **`redis-storage`, `cbor-serializer`, `bincode-serializer`:** none
  implies a caller feature; `redis_v2` does not call the helper (grep).
  The required `--features redis-storage` clippy run PASSes, which also
  proves the helper is not needed by the Redis backend.

A combined host probe `--features dialogue,sqlx,cloudflare-sqlite-storage`
also PASSes clippy `-D warnings`.

### 4. No other ungated D6 helper has the same problem in feature-less builds (task 3)

D6 commit `9ad80ddd` touched `v2.rs` with exactly one new item,
`draw_tx_fencing` (27 added lines: helper + doc). Its other additions —
per-instance `fencing_counter` fields and their uses, plus the
`sqlite_tx_rollback_never_reissues_fencing` pin — live inside the already
feature-gated `sqlite_v2`/`postgres_v2`/`turso_v2` modules, so they vanish
with their modules in feature-less builds. Empirically,
`cargo clippy -p teloxide-storage --no-default-features --all-targets --
-D warnings` (library + unit tests + `v2_ops` bench) is clean: no other
dead-code helper surfaces without SQL features.

### 5. The `defects.md` hunk is accurate and non-semantic

It appends "cfg-gate follow-up: helper gated to SQL-backend features after
statistics CI dead-code failure on feature-less builds" to the HUNT-D6
row; status stays "fixed (review pending)". No baseline, gate, or claim
is weakened.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt` at HEAD
`6eaa947d`, with `TMPDIR=$PWD/target/tmp` (directory pre-created).
Commands as specified in the review task, plus the extra probes noted.

| Run | Outcome |
|---|---|
| `cargo clippy -p teloxide-storage --no-default-features -- -D warnings` | PASS (exit 0; re-run after cache-defeating `touch` of `v2.rs`) |
| `cargo clippy -p teloxide-storage --features redis-storage -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p teloxide-storage --all-features -- -D warnings` | PASS (exit 0) |
| `cargo test -p teloxide-storage --features sqlite-storage-nativetls,turso-storage,postgres-storage-nativetls --lib` | PASS — 50 passed, 0 failed, 2 ignored (Postgres-live); D6 pin `sqlite_v2::tests::sqlite_tx_rollback_never_reissues_fencing` ok |
| `cargo clippy -p teloxide-storage --no-default-features --features turso-storage -- -D warnings` (extra, single-caller probe) | PASS (exit 0) |
| `cargo clippy -p teloxide-storage --no-default-features --features postgres-storage-rustls -- -D warnings` (extra) | PASS (exit 0) |
| `cargo clippy -p teloxide-storage --no-default-features --features sqlite-storage-rustls -- -D warnings` (extra) | PASS (exit 0) |
| `cargo clippy -p teloxide-storage --no-default-features --features dialogue,sqlx,cloudflare-sqlite-storage -- -D warnings` (extra) | PASS (exit 0) |
| `cargo clippy -p teloxide-storage --no-default-features --features full -- -D warnings` (extra) | PASS (exit 0) |
| `cargo clippy -p teloxide-storage --no-default-features --all-targets -- -D warnings` (extra; tests + bench in feature-less build) | PASS (exit 0) |
| Emscripten-target compile of `cloudflare-sqlite-storage` | NOT RUN locally (no emscripten target run performed; parity argued statically in Finding 3 — the feature enables no caller and the module never references the helper) |
| Postgres-live tests (`postgres_tx_commit_and_rollback`, `postgres_v2_contract`) | IGNORED by the test harness (require live PG; CI-only, unchanged by this commit) |
