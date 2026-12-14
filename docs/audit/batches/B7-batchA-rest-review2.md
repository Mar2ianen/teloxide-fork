# B7 Batch A rest review 2 — commit d24f7498 (Redis observe malformed replies, TursoTx lock-through-await, InMem get escaped-op test)

Independent adversarial review of commit `d24f7498` in worktree
`/home/chechulin/Projects/teloxide-audit-wt`, against the four residuals
recorded in `docs/audit/batches/B7-batchA-rest-review.md`
(`accept-with-notes` on cb10f3c5). Method: full diff re-read, census of
every `outcome[`/`outcome.get`/`changed_outcome` site in `redis_v2.rs`
and every `lock().await`/`TursoTx` construction site in `turso_v2.rs`,
helper re-entrancy reading (`read_current`, lease/versioned bodies),
prescribed test/clippy/check runs (fresh-recompile forced by touch for
the warning-free checks), and the prescribed local `get` mutant on
InMemTx, restored byte-identical (md5-verified). Redis/Turso/PG live
backends NOT RUN.

## Verdict

**accept-with-notes.** All four prescribed residuals are substantively
fixed: Redis `observe` no longer synthesises version 0 for a value with
a missing/unparseable version, both `changed_outcome` callers now error
on short mismatch replies while a legitimate `false` current still maps
to `Changed{None}`, TursoTx holds a `tokio::sync::Mutex` across every
op's awaits with the finished check under the lock so an op started
before COMMIT either completes inside the transaction or fails typed
after it — the in-flight TOCTOU hole from cb10f3c5 is closed by
construction — and the InMem escaped-op test now pins the `get` path
(the prescribed `get` mutant, which survived cb10f3c5, is killed).
Notes are Low and narrowed: a negative stored version still clamps to
0 in `version_for`, a wrong-type (non-bytes, non-`false`) mismatch
current still collapses to `Changed{None}`, `(None, None)` in `observe`
conflates a legitimately absent key with a short/empty HMGET reply,
`put`/`remove` still discard the Lua reply (unchanged), the
cancel-before-lock-acquire TursoTx drop residual is unchanged, and
neither the TursoTx interleave fix nor the Redis malformed-reply paths
has any dynamic test (live Turso/Redis NOT RUN in this review).

## Findings

### 1. (Verified sound) Redis `observe`: present value + missing/unparseable ver → Err; absent+absent → version 0 legit

`crates/teloxide-storage/src/redis_v2.rs:245-255` replaces the
`unwrap_or(0)` parse with a three-arm match on
`(value field, ver field)`: `(_, Some(raw))` requires UTF-8 + `i64`
parse or returns `malformed_reply()` (`Backend(InvalidData)`,
`:249-252`) — this covers present-value-with-garbage-ver,
present-value-with-overflow-ver, and absent-value-with-garbage-ver
(corrupt tombstone) uniformly; `(Some(_), None)` returns
`malformed_reply()` (`:253`); `(None, None)` yields counter 0
(`:254`), which is the legitimately never-written key (`HMGET`
returns `[nil, nil]`), reported as `Observed::Absent{version 0}`.
Absent value with a parseable `ver` (tombstone left by `LUA_REMOVE`,
`redis_v2.rs:39-45`) correctly reports `Absent{that version}` via the
first arm + `:261-263`. The old silent-0 site at the previous
`:243-248` is gone; there is no remaining `unwrap_or(0)` in
`redis_v2.rs` (sole `unwrap_or_else` is the test URL default,
`:445`). Downstream benefit: the foreign-token branches of
`replace_if_version`/`remove_if_version` call `observe` with `?`
(`:301`, `:335`), so malformed stored state now propagates as `Err`
there too instead of a fabricated current-state reply.

### 2. (Verified sound) Redis `changed_outcome` callers: short mismatch reply → Err; `false` current → `Changed{None}` legit; outcome census complete

Both conditional callers now require elements 1 and 2 before calling
`changed_outcome`: `replace_if_version` (`redis_v2.rs:320-322`) and
`remove_if_version` (`:354-356`) do
`outcome.get(1).ok_or_else(malformed_reply)?` /
`outcome.get(2).ok_or_else(malformed_reply)?` on the mismatch branch
(index 0 already checked via `outcome_int`, `:315`/`:349`). Grep
census over `crates/teloxide-storage/src/`: `outcome[` returns **zero**
hits, and `changed_outcome` has exactly those two callers (both now
passing `Some(..), Some(..)`), so the `_ => None` fallback inside
`changed_outcome` (`:186-192`) is unreachable from any caller. The
legitimate absent case is preserved: the Lua scripts return
`{0, current or false, ver}` (`:54`, `:65`), and `false` arrives as
`redis::Value::Boolean(false)`, for which `lua_bytes` returns `None`
and `changed_outcome` correctly yields `Changed{current: None}`
(`:189-193`) after successfully parsing the version (unparseable
version still errors, `:188`). All other outcome sites were already
checked in cb10f3c5 and are unchanged: `insert_if_absent` checks
indices 0/1/2 via `outcome_int`/`outcome_bytes` (`:277-282`), lease
`acquire`/`renew`/`release` check index 0 (`:381`, `:408`, `:423`).
`insert_if_absent` does not use `changed_outcome` (it builds
`InsertOutcome::Existing` directly), so no caller was missed.

### 3. (Low) Redis residuals narrowed, not closed: negative version clamps to 0; wrong-type current collapses to `Changed{None}`

Two sub-cases of the cb10f3c5 Finding 2/3 class survive d24f7498.
(a) `version_for` clamps any negative counter to 0
(`redis_v2.rs:177-179`, `counter.max(0)`), and `observe` now accepts
any parseable `i64` including negatives (`:251`), so a present value
with `ver = -1` still reports `Present{version 0}`; the same clamp
applies on the `changed_outcome` (`:188`) and `insert_if_absent`
(`:285`) paths. The commit message claims only missing/unparseable
fixes, and a negative counter requires corrupt state (the shipped
scripts only increment from 0), hence Low — but it is the same
silent-version-0 class, unchanged. (b) In `changed_outcome`, any
current element that is not a bulk string maps to `None` via
`lua_bytes` (`:189`): `Boolean(false)` is the legitimate absent
marker, but a malformed `Int`/`Nil`/`Array` current with a parseable
version also reports `Changed{None}` ("key absent") instead of
`malformed_reply`. Reachability requires a malformed reply (scripts
return bulk-or-false only), hence Low. Related unchanged items:
`(None, None)` also matches a short/empty HMGET reply (length < 2)
rather than only `[nil, nil]`, silently reporting `Absent{0}` —
constructional only, the typed `hmget` conversion normally enforces
the reply shape; and `put`/`remove` still discard the `eval` result
entirely (`:217`, `:226`, cb10f3c5 Finding 3, untouched here).

### 4. (Verified sound) TursoTx lock-through-await closes the in-flight TOCTOU; commit/rollback lock-before-store order is correct and load-bearing

`TursoTx.conn` is now `Arc<tokio::sync::Mutex<turso::Connection>>`
(`crates/teloxide-storage/src/turso_v2.rs:542`, constructed at the
single site `:555-558`). Census: exactly 12 `lock().await` sites —
all 10 ops (Kv `:625`, `:650`, `:672`; Versioned `:698`, `:727`,
`:772`, `:810`; Lease `:849`, `:887`, `:915`) plus `commit` (`:589`)
and `rollback` (`:598`) — and every op checks `finished` immediately
after acquiring, as the first statement under the guard. The
linearisation argument that closes cb10f3c5 Finding 5: whoever
acquires the mutex first decides. An op that acquires before commit
sees `finished == false` (commit stores the flag only *after*
acquiring, `:589-590`), holds the guard across all its awaits
(including `insert_if_absent`'s retry loop and `read_current`
follow-ups), and therefore executes entirely before COMMIT — inside
the transaction. An op blocked on the mutex while commit holds it
acquires only after COMMIT has executed and the guard is dropped,
then observes `finished == true` and returns `Err` without touching
the connection — it can never execute in autocommit. Lock-before-store
in commit/rollback (`:589-590`, `:598-599`) is the correct order:
storing before locking would let a lock-winning op still see `false`
in the window before the store (autocommit leak) or, worse, make the
outcome depend on poll interleaving rather than mutex order.
If COMMIT itself fails, `finished` stays set (fail-closed, unchanged
from cb10f3c5 Finding 6) and queued ops fail typed after the guard
drops. Escaped-op futures created before finish but first polled
after it also fail typed, now under the lock. No fairness assumption
is needed: mutual exclusion plus store-under-lock suffices (tokio's
Mutex is FIFO anyway); at worst a queued op waits, never misorders.

### 5. (Verified sound) TursoTx: no re-entrant-lock or `read_current` deadlock; feature change is additive and warning-free

Deadlock audit: every op body calls only static helpers on the
storage type (`read_current(&conn, …)` at `:702`, `:746`, `:792`,
`:830`; `current_outcome` at `:795`, `:833`) — no op calls another
`TursoTx` op, so the non-reentrant tokio Mutex is never re-acquired
while held. `read_current` takes `&turso::Connection` and issues only
`query`/`next` (`:135-157`); under the guard it is called as
`&conn` where `conn: MutexGuard<Connection>` derefs to `Connection` —
it cannot lock, by signature. The remaining sleeps in the file are
both outside any tx guard: `with_conn` backoff (`:127`, non-tx fresh
connections) and `begin_tx` retry (`:566`, before the Mutex exists).
`TursoTx::insert_if_absent`'s in-lock loop is bounded (`0..4`,
`:731`) with no sleep, so a queued commit waits a bounded number of
statements — contention/delay, not deadlock. Non-transactional
`TursoKvStorage` ops are unaffected (fresh `connect()` per op via
`with_conn`, WAL semantics unchanged). `TursoTx` is constructed at
exactly one site (`:555`); `cargo check --features turso-storage`
compiles the `MutexGuard`-across-await `BoxFuture`s (Send bounds
satisfied). Feature: `turso-storage` gains `tokio/sync`
(`crates/teloxide-storage/Cargo.toml:80`) — additive, same pattern as
the sqlite/postgres/dialogue features (`:42`, `:51`, `:60`, `:69`,
`:78`), no new dependency, version, or lockfile change in the commit.

### 6. (Low) TursoTx residual parity + evidence gap: cancel/drop before lock acquisition, and no dynamic interleave test

The lock-through-await fix does not change the cb10f3c5 Finding 7
parity residual, now narrowed to the lock-acquisition window:
`finished` is stored only after `commit`/`rollback` acquire the
mutex (`:589-590`), so a finish future dropped/cancelled *while
waiting on the lock* (or dropped unpolled, or the `TursoTx` handle
dropped without finishing) leaves `finished == false` and escaped
ops still execute inside the still-open transaction (rolled back only
when the last connection clone drops). Same Low severity and same
accepted-for-SQLite parity as before; not a regression. Evidence gap:
d24f7498 adds no Turso test — `turso_tx_commit_applies_and_rollback_discards`
(`turso_v2.rs:1053`) covers normal order only, and no test polls an
op concurrently with commit to demonstrate block-then-`Err`. The
Finding 4 claim is therefore constructional (mutex + store-under-lock
argument), not dynamically demonstrated; likewise the Redis
malformed-reply paths still have no unit test feeding crafted
`redis::Value`s (only the `CI_REDIS`-gated live contract test,
`redis_v2.rs:452-454`). Turso live/file tests and Redis live tests
were NOT RUN in this review (turso-only compile check only).

### 7. (Verified sound) InMem get escaped-op now pinned; prescribed mutant killed

The extended test (`crates/teloxide-storage/src/v2.rs:1397-1420`)
creates both `pending_put` and `pending_get` before `rollback` and
asserts both fail after it. Removing the finished check in
`InMemTx::get` alone (`v2.rs:1008-1010`, local mutant, uncommitted)
now makes the test **FAIL** ("get future created before rollback must
fail after it") — the surviving-mutant defect from cb10f3c5 Finding 8
is closed for the read path. The other eight guarded ops remain
unpinned individually (uniform copy pattern; `put` was already
pinned), so per-op negative-control coverage is still thin beyond
get/put — Low, unchanged in kind.

## Test runs

All in `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp`. Mutant was local-only, uncommitted, and
restored byte-identical (md5-verified). Warning-free check/clippy
runs were forced into real recompiles (`touch` on `lib.rs`/
`turso_v2.rs`, content unchanged) so "no warnings" is not a cache
artifact — each log shows a fresh `Checking teloxide-storage` line.

| Run | Result |
|---|---|
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib` (prescribed suite, baseline) | **PASS** 48/48, 0 failed (matches the commit's "48/48" claim; includes the extended InMem escaped-op test) |
| `cargo clippy -p teloxide-storage --all-features` (prescribed; fresh recompile forced) | **PASS**, exit 0, no warnings (also compile evidence for turso/redis/postgres paths, incl. TursoTx `MutexGuard`-across-await Send bounds) |
| `cargo check -p teloxide-storage` (default features, prescribed; fresh recompile forced) | **PASS**, exit 0, no warnings |
| `cargo check -p teloxide-storage --features turso-storage` (turso-only, prescribed; fresh recompile forced) | **PASS**, exit 0, no warnings — `tokio/sync` feature addition sufficient, no missing-feature or unused-import diagnostics |
| Mutant (prescribed): finished check removed in InMemTx `get` only (`v2.rs:1008-1010`) → `tx_op_created_before_rollback_fails_after_rollback` | **FAILED as expected**: exit 101, panicked on `get future created before rollback must fail after it` (escaped get returned `Ok` on the detached snapshot) — the `get` guard is genuinely pinned now |
| Post-restore re-run: full prescribed lib suite | **PASS** 48/48, exit 0, no warnings |
| Restore verification | `v2.rs` md5 identical pre/post mutant (`58b452de9149a3464166af8777cb83c3`); `git diff HEAD` empty; `git status` shows only the pre-existing untracked `scripts/audit_inventory.py` (present before this review) plus this new review file |
| `grep outcome\[` over `crates/teloxide-storage/src/` | **0 hits**; `changed_outcome` callers exactly 2 (`redis_v2.rs:322`, `:356`), both pre-checked |
| Redis live tests (`redis_v2_contract`, `CI_REDIS`-gated) | **NOT RUN** — no Redis service in this review |
| Turso tests (`turso_tx_*` etc., file-backed via `temp_dir`) | **NOT RUN** — turso-only compile check only; the lock-through-await interleave claim is constructional (Finding 6) |
| PostgreSQL live tests | **NOT RUN** — untouched by d24f7498, `CI_POSTGRES`-gated |
| Lean formal gate | **NOT RUN** in this review; no proof claim made or assessed |

**Final: accept-with-notes** — the Redis `observe` silent-0 fix, the
`changed_outcome` short-reply `Err` at both callers (with `false` →
`Changed{None}` preserved and a zero-hit `outcome[` census), the
TursoTx mutex-through-await finished-guard (correct lock-before-store
order in commit/rollback, no re-entrant/`read_current` deadlock,
additive `tokio/sync`), and the InMem `get` escaped-op pin (mutant
killed, byte-identical restore) are sound; notes are the negative-
version clamp and wrong-type-current collapse (Low, narrowed), the
short-HMGET conflation and unchanged unchecked `put`/`remove` replies
(Low), the cancel-before-lock/drop TursoTx parity residual (Low), and
the absence of dynamic Turso-interleave / Redis-malformed tests
(constructional evidence only, live NOT RUN).
