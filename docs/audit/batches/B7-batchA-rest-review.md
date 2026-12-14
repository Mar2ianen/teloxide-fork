# B7 Batch A rest review — commit cb10f3c5 (Redis parsing B7-D08 + InMem/Turso finished-guards)

Independent review of commit `cb10f3c5` in worktree
`/home/chechulin/Projects/teloxide-audit-wt`, with `9d6c220e` (native
sqlx `Transaction` + shared `TxState`) as already-accepted context
(`docs/audit/batches/B7-native-fix-review.md`). Method: full diff re-read,
grep census of every `outcome[`/`lua_int`/`unwrap_or(0)` site and of every
Kv/Versioned/Lease op on `InMemTx`/`TursoTx`, pinned turso 0.8.4 source
reading for connection-operation semantics, prescribed test/clippy/check
runs, and two local mutants (prescribed `get` mutant + supplementary `put`
mutant) restored byte-identical. Redis/Turso/PG live backends NOT RUN.

## Verdict

**accept-with-notes.** cb10f3c5 closes the panic/silent-default class on
the checked Redis Lua paths (every direct `outcome[i]` index is gone;
short/unparseable replies on insert/CAS/lease paths become
`Backend(InvalidData)`, and `changed_outcome`'s version parse now
propagates), and it closes the sequential escaped-op case (op future
created before finish, first polled after) for InMem and Turso, with all
10 ops per backend guarded including Turso's `LeaseStorage` impl beyond
the Kv region. Notes: one B7-D08 site was missed (`observe` silent
version 0, Low), `changed_outcome` still collapses truncated replies to
`Changed{None}` (Low), the Turso guard is check-at-entry only so an
already-polled in-flight op can still race a concurrent COMMIT (Medium
residual, narrowed), drop/cancel-before-first-poll leaves `finished`
unset on both new guards (Low, parity with the accepted SQLite
residual), and per-op negative-control coverage is thin — the prescribed
`get` mutant provably survives the existing escaped-op test (Low).

## Findings

### 1. (Verified sound) Redis: all direct outcome indexing replaced with checked helpers on the Lua paths

`grep outcome[` over `redis_v2.rs` (and the whole storage `src/`) returns
zero hits. The new helpers (`crates/teloxide-storage/src/redis_v2.rs:128-141`)
map a missing element or unparseable field to
`StorageError::Backend(io::Error(InvalidData, "malformed Redis Lua reply"))`
— a typed error, never a panic and never a fabricated 0/empty value.
Coverage by op: `insert_if_absent` checks indices 0/1/2
(`redis_v2.rs:270-275`, replacing `outcome[0]`/`outcome[1]`/`outcome[2]`
plus `unwrap_or(0)`/`unwrap_or_default()`); `replace_if_version` /
`remove_if_version` check index 0 and route the mismatch branch through
the now-`Result` `changed_outcome` (`redis_v2.rs:308-311`, `:338-341`);
lease `acquire`/`renew`/`release` check index 0 (`redis_v2.rs:366`,
`:393`, `:408`, replacing `unwrap_or(0)` / `== Some(1)`). In
`changed_outcome` itself (`redis_v2.rs:181-194`), `version_for` now
receives `lua_int(version).ok_or_else(malformed_reply)?` (`:188`) —
the former `unwrap_or(0)` version default is gone on the path where
both fields are present. `eval()` normalises a bare scalar reply to
`vec![other]` (`redis_v2.rs:171-174`), so a Nil/garbage scalar reaches
`outcome_int` and errors instead of indexing. There is **no RedisTx**:
`RedisKvStorage` reports `transactions: false` (`redis_v2.rs:201`) and
implements no `TransactionalStorage`/`Transaction`, so no Tx impl site
was missed. `get` uses the redis crate's typed `hget` conversion
(`redis_v2.rs:209`), whose failures already surface as `Backend` errors.

### 2. (Low) Redis `observe` still silently synthesises version 0 — the one B7-D08 site cb10f3c5 missed

`crates/teloxide-storage/src/redis_v2.rs:243-248`: the `ver` hash field
is parsed with `.unwrap_or(0)`, so a missing, non-UTF-8, or unparseable
`ver` yields `version_for(key, 0)` even when a value is present
(`redis_v2.rs:249-256`, `Observed::Present` carrying version 0). This is
not a Lua `outcome[]` site (it is an `HMGET` read), but it is explicitly
inside the original B7-D08 evidence — "observe maps unparsable `ver` to
0 … never synthesize version 0 for present rows"
(`docs/audit/batches/B7-teloxide-storage.md:317-321`) — and cb10f3c5
does not touch it. A version-0 token for a present value is exactly the
hazard class the commit removes elsewhere. Precondition is a
corrupt/missing `ver` field (the shipped Lua scripts always maintain
`ver` alongside `v`), hence Low, matching B7-D08's registered severity.
Secondary instance of the same class: `version_for` clamps a negative
counter to 0 (`redis_v2.rs:177-179`), so a negative stored `ver` also
reads as version 0 rather than erroring.

### 3. (Low) Redis `changed_outcome` collapses truncated/malformed current-state replies to `Changed{None}`; put/remove replies unchecked

`crates/teloxide-storage/src/redis_v2.rs:186-193`: only the
`(Some(value), Some(version))` arm parses anything; every other shape
falls to `_ => None`. Consequences for malformed replies on the CAS
mismatch path: a truncated `{0, <bytes>}` (no version element) and a
`{0, <non-bytes>, <ver>}` (current of unexpected type) both report
`ConditionalOutcome::Changed{None}` — "key absent" — instead of
`Backend(InvalidData)`. The present-value case silently loses the
current value/version the caller relies on. Reachability requires a
malformed reply (the shipped scripts always return the full
`{0, current or false, ver}`), hence Low; note the asymmetry that a
present-but-unparseable version *does* error (`:188`) while a missing
version does not. Related unchecked-reply residuals, same severity:
`put`/`remove` discard the `eval` result entirely
(`redis_v2.rs:214-229`) so a malformed scalar reply still returns `Ok`
(write already applied server-side; an error would report unknown
outcome rather than false success), and lease `acquire` treats a
negative fencing reply as "held by another" (`Ok(None)`,
`redis_v2.rs:366-369`) while `renew`/`release` treat any non-1 integer
as `false` (`:393`, `:408`).

### 4. (Verified sound) InMemTx: finished-guard covers all 10 ops; commit-before-generation-check and rollback-by-value semantics are correct

Transform census — every `InMemTx` op clones the `finished` `Arc` and
checks it (`crates/teloxide-storage/src/v2.rs`): Kv `get`/`put`/`remove`
(`:1002`, `:1015`, `:1028`), Versioned `observe`/`insert_if_absent`/
`replace_if_version`/`remove_if_version` (`:1046`, `:1060`, `:1077`,
`:1096`), Lease `acquire`/`renew`/`release` (`:1122`, `:1140`, `:1158`).
No op is outside the transform; `capabilities()` is synchronous and not
an op future. Lease ops validate TTL representability before locking
(`:1131`, `:1149`) and check `finished` before any mutation (`:1133`,
`:1151`, `:1164`), so an escaped lease op errors without mutating
(worst case it reports the TTL error instead of the finished error —
still `Err`, no effect).

`commit` stores `finished = true` at `:974`, *before* the generation
check at `:977`. An escaped op polled after a **failed** commit
(`VersionConflict`, early return before `mem::take` at `:980`) therefore
also fails typed. That is correct: `commit(self)` consumes the handle,
the transaction cannot be retried, and the contract requires retrying
the whole transaction from a fresh `begin` (`v2.rs:516-518`); leaving
the snapshot mutable after a failed commit would let escaped ops return
`Ok` with no effect. Race soundness: op bodies and the commit body
contain no awaits (std `Mutex` held synchronously), so an op that
passed the check while holding the snapshot lock is linearised before
commit; an op first polled after the flag store blocks on the lock if
commit holds it, then observes `finished` and errors.

Rollback double-poll: `rollback(self)` (`v2.rs:987`) is by-value, so a
second `rollback()`/`commit()` call is unrepresentable; the body is a
single atomic store + `Ok` with no suspension points, i.e. idempotent
within its one poll. Polling a completed `BoxFuture` again is a caller
future-contract violation, not a reachable API path. No double-rollback
test is needed or possible through the trait.

### 5. (Medium residual, narrowed) TursoTx: guard is check-at-entry only — an already-polled in-flight op can still race a concurrent COMMIT into autocommit

All ten Turso ops check `finished` once, as the first statement of the
async block, then await the connection without holding anything
(`crates/teloxide-storage/src/turso_v2.rs:616`, `:640`, `:660`, `:686`,
`:713`, `:757`, `:793`, `:830`, `:867`, `:894`). Unlike `TxState`
(SQLite/PG, guard held across awaits, `v2.rs:136-145`) and unlike InMem
(std mutex held synchronously), nothing orders an in-flight op against
a concurrent `commit`: an op that passed the check and is suspended at
`conn.query`/`execute` (including `insert_if_absent`'s retry loop and
`read_current` follow-ups) can have its statement reach the engine after
`COMMIT` has executed, i.e. in autocommit, returning `Ok`. Pinned
turso 0.8.4 source confirms no rescue from below: `Connection::{execute,query}`
take only a *shared* operation guard (exclusive is reserved for batch),
and clones share the gate, so a concurrent COMMIT statement is not
serialised behind the op. The sequential escaped-op pattern (created
before finish, first polled after) is fixed — that is the case the
flag covers — but the concurrent-interleave case of the same F7 hazard
survives by construction. Rated Medium residual (previously Medium for
the whole Turso F7 hole in the 9d6c220e review; this narrows it to the
in-flight window, which needs concurrent polling of op + commit).
No live Turso run or escaped-op test exists to demonstrate it
dynamically; the claim is constructional.

### 6. (Verified sound) TursoTx: transform is complete (incl. LeaseStorage beyond the Kv region); commit-before-COMMIT is fail-closed and correct

Census against the trait surface (3 Kv + 4 Versioned + 3 Lease = 10
ops): Kv at `turso_v2.rs:603-674`, Versioned at `:676-817`, and
`LeaseStorage for TursoTx` at `:819-912` (`acquire` check `:830`,
`renew` `:867`, `release` `:894`) — all guarded; there is no other
`TursoTx` trait impl. `commit` stores `finished = true` before
executing COMMIT (`turso_v2.rs:582-583`): if COMMIT fails, the error
propagates, the flag stays set, the handle is consumed, and
not-yet-started escaped ops fail typed instead of retrying against a
half-committed connection. Correct for the same reason as Finding 4:
retry is whole-transaction (`v2.rs:516-518`), never a second COMMIT.
`rollback` mirrors this (`:590` before ROLLBACK `:594-598`, with only
the documented "no transaction is active" tolerance). A commit future
cancelled *while suspended* at the COMMIT await has already set the
flag, so escaped ops still fail closed (drop of the last connection
clone rolls back per `turso_v2.rs:533-536`); the outcome is unknown but
no autocommit leak is reachable through the guard.

### 7. (Low) Drop / cancel-before-first-poll residual on both new guards

Neither `InMemTx` (`v2.rs:941-946`) nor `TursoTx`
(`turso_v2.rs:537-540`) has a `Drop` impl setting `finished`, and the
store is the first statement *inside* the async block, executed at
first poll. Dropping the tx handle, or dropping an unpolled
commit/rollback future, therefore leaves `finished == false`: an
escaped op then executes `Ok` on the detached InMem snapshot (no
storage effect) or inside the still-open Turso transaction (rolled
back only when the last escaped connection clone drops; the escaping
clone itself keeps the connection alive). This is the same
drop-with-outstanding-futures residual accepted for SQLite/PG in the
9d6c220e review (Finding 4, Low) and is not a regression of cb10f3c5;
recorded here because the commit message's "ops created before
commit/rollback fail typed after finish" holds only once the finish
future has been polled at least once.

### 8. (Low) Negative-control coverage: escaped-op test pins only `put`-after-rollback; Turso/Redis guards have no malformed/escaped test

The single new test, `tx_op_created_before_rollback_fails_after_rollback`
(`v2.rs:1397-1411`), exercises `put` after `rollback` only — not `get`,
not the commit path, and not the other eight guarded ops. Local mutant
evidence (Test runs): removing the finished check in InMemTx `get`
alone leaves the test **passing** (the prescribed mutant survives,
because the test never calls `get`), while removing it in `put` makes
the test fail as expected. Turso has no escaped-op test at all
(`turso_tx_commit_applies_and_rollback_discards`, `turso_v2.rs:1031`,
covers normal order only), and the Redis helpers have no unit test
feeding short/unparseable `redis::Value`s (only the `CI_REDIS`-gated
live contract test, `redis_v2.rs:437-439`). The guards are a uniform
copy pattern, so the risk is Low, but per-op/per-backend negative
controls are the missing evidence, exactly as the mutant shows.

## Test runs

All in `/home/chechulin/Projects/teloxide-audit-wt`,
`TMPDIR=$PWD/target/tmp`. Mutants were local-only, uncommitted, and
restored byte-identical (md5-verified).

| Run | Result |
|---|---|
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib` (prescribed suite, baseline) | **PASS** 48/48, 0 failed (matches the commit's "48/48" claim; includes the new InMem escaped-op test) |
| `cargo clippy -p teloxide-storage --all-features` (prescribed) | **PASS**, exit 0, no warnings (also compile evidence for turso/redis/postgres paths) |
| `cargo check -p teloxide-storage` (default features, prescribed) | **PASS**, exit 0 |
| Mutant (prescribed): finished check removed in InMemTx `get` only (`v2.rs:1008-1010`) → `tx_op_created_before_rollback_fails_after_rollback` | **SURVIVED** — test PASS 1/1. The test exercises `put`, not `get`, so the `get` guard is unpinned (Finding 8). The task premise that this mutant must fail the test is not borne out |
| Mutant (supplementary): finished check removed in InMemTx `put` → same test | **FAILED as expected**: panicked on `op future created before rollback must fail after it` (escaped put returned `Ok` on the detached snapshot) — the test genuinely pins the `put` guard |
| Post-restore re-run: full prescribed lib suite | **PASS** 48/48 |
| Restore verification | `v2.rs` md5 identical pre/post mutants (`587bd14248b971b511d9c665160e8920`); `git diff` empty; `git status` shows only the pre-existing untracked `scripts/audit_inventory.py` (present before this review) plus this new review file |
| Redis live tests (`redis_v2_contract`, `CI_REDIS`-gated) | **NOT RUN** — no Redis service in this review |
| Turso live/file tests (`turso-storage` feature not in the prescribed suite; all-features compile only) | **NOT RUN** |
| PostgreSQL live tests | **NOT RUN** — untouched by cb10f3c5, `CI_POSTGRES`-gated |
| Lean formal gate | **NOT RUN** in this review; no proof claim made or assessed |

**Final: accept-with-notes** — the Redis panic/silent-0 fixes on the
checked Lua paths and the InMem/Turso sequential escaped-op guards are
sound and complete as transformed; notes are the missed `observe`
silent-0 (Low), the `changed_outcome` collapse and unchecked put/remove
replies (Low), the Turso in-flight TOCTOU residual (Medium, narrowed,
constructional, live NOT RUN), the drop/cancel-before-first-poll parity
residual (Low), and the per-op negative-control gaps demonstrated by
the surviving `get` mutant (Low).
