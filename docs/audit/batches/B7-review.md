# B7 independent review — teloxide-storage

Reviewer scope: `docs/audit/batches/B7-teloxide-storage.md` (B7-D01…D15),
re-verified against current HEAD `0a2fb2bf` (rebased on `60ef6e74`; B7 was
written at `00e24f93`). All `file:line` below refer to current HEAD unless a
dependency path is named explicitly. Only this file was written in the tree.

Rebase delta `00e24f93..60ef6e74` for `crates/teloxide-storage` touches only
`Cargo.toml` (dev-dependency), `src/in_mem_storage.rs`,
`src/redis_storage.rs`, `src/trace_storage.rs`, and adds
`tests/statistics_conformance.rs`. Everything else in B7's scope is
byte-identical; defects there carry over unchanged.

Method: full re-read of the crate at HEAD; sqlx 0.9.1 / turso 0.8.4 registry
sources for pool-return and filename semantics; one out-of-tree probe binary
(since removed; scratch under git-ignored `target/`) exercising SQLite V2
drop/post-commit/TTL/`file:` paths and Turso drop/concurrency;
`cargo test -p teloxide-storage --features sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib`
→ **42 passed** (auditor saw 40 at `00e24f93`; +2 are the new legacy-InMem
tests, see Corrections); `cargo check` with `--features sqlx`,
`cloudflare-sqlite-storage`, `turso-storage` → pass. PG/Redis live behaviour
was **not run** (no services); PG statements below are source-derived from
`sqlx-postgres 0.9.1` and marked as such.

## Verdict summary

| ID | Verdict | One-line basis (current HEAD) |
|---|---|---|
| B7-D01 | **corrected** (High stands for SQLite/PG) | Raw `BEGIN`/`BEGIN IMMEDIATE` + no drop-rollback confirmed; symptom set wider than reported; Turso half refuted by probe/doc differs |
| B7-D02 | **corrected/extended** (Medium, arguably higher) | Panic-after-write confirmed by probe; plus silent negative-deadline corruption on every backend via `deadline_unix_ms` wrap (probe: renew) |
| B7-D03 | **confirmed** | Isolation divergence unchanged; post-commit op execution reproduced on SQLite |
| B7-D04 | **refuted on current base** | Fixed in rebase: typed `DEL` at `redis_storage.rs:70-74`; was correct at `00e24f93` |
| B7-D05 | **confirmed outcome, corrected mechanism** | Probe: literal `file:probe3?mode=memory` file created; percent-encoding claim wrong for the connect path; absolute `file:` URIs fail outright |
| B7-D06 | **confirmed** | Tombstones/hashes/generation rows never reclaimed; InMem entries too |
| B7-D07 | **confirmed** | `NotFound`/`LeaseLost` never constructed; error-payload and legacy-error inconsistencies unchanged |
| B7-D08 | **confirmed, extended** | Indexing sites plus three more `unwrap_or` sites (`:347,374,389`) |
| B7-D09 | **confirmed** | Client-clock deadlines at the cited lines |
| B7-D10 | **confirmed** | Retry bound 4 vs 3 (PG-Tx only outlier); fencing cast drift |
| B7-D11 | **confirmed** | Public forgeable constructors; InMem fencing starts at 0; legacy token has no instance binding |
| B7-D12 | **confirmed** | Dead `sqlx` feature; Cloudflare feature no-ops off emscripten |
| B7-D13 | **confirmed** | No value-size limits; old serializer majors |
| B7-D14 | **confirmed, extended** | Implicit pool/timeout config; Turso discards `busy_timeout` at two sites |
| B7-D15 | **confirmed, extended** | Unconditional lease-capability asserts at `v2.rs:1190-1193` and `:1201-1202` |

New findings: **B7R-01…B7R-06** (below). Counts: 8 confirmed, 3 confirmed
with extensions (D08, D14, D15), 2 corrected/extended (D01, D02),
1 confirmed-but-mechanism-corrected (D05), 1 refuted-on-current-base (D04).

## Key analyses requested by the coordinator

### B7-D01 — pool-return semantics rechecked (SQLite confirmed live; PG by sqlx source)

Code at HEAD is unchanged from the auditor's evidence: raw
`conn.execute("BEGIN IMMEDIATE")` at `sqlite_v2.rs:429` inside `begin_tx`
(`sqlite_v2.rs:425-447`), connection stored in `SqliteTx`
(`sqlite_v2.rs:420-422`, `Arc<tokio::Mutex<PoolConnection>>`) with **no
`Drop` impl**; PG identical at `postgres_v2.rs:403-412` (`BEGIN` at `:410`).
This bypasses `sqlx::Transaction`, whose drop spawns a rollback.

Pool return in sqlx-core 0.9.1 (`Cargo.lock` pins 0.9.1) does **not** roll
back: `PoolConnection::return_to_pool`
(sqlx-core-0.9.1 `src/pool/connection.rs:275-325`) runs only the optional
`after_release` callback (default `None`, `src/pool/options.rs:148`) and
then `ping()`. The two pings cannot detect an open transaction:

- SQLite: `ping()` is a worker-liveness oneshot
  (sqlx-sqlite-0.9.1 `src/connection/worker.rs:447-449` →
  `connection/mod.rs:247-249`); no SQL is executed.
- PostgreSQL: `ping()` is a protocol Sync round-trip
  (sqlx-postgres-0.9.1 `src/connection/mod.rs:205-212`,
  `write_sync` + `wait_until_ready`); Sync is legal and answered inside
  open *and aborted* transactions, and the transaction-status byte is not
  checked on release.

So a dropped `SqliteTx`/`PgTx` returns a connection that is still inside a
transaction, with its write lock / uncommitted writes intact. This answers
B7 open question 1: the PG half does not need a live PG to confirm the
mechanism — ping-on-release succeeds in-tx by construction.

Probe (SQLite V2, HEAD): `begin` → `put("in-tx")` → `drop(tx)` produced, in
one run, three distinct symptoms depending on which pooled connection the
next operation drew — wider than the auditor's single reproducer:

1. `get(k)` after drop initially returned `"base"` (clean connection), but
   `put(other)` failed `database is locked` (the poisoned connection holds
   the `BEGIN IMMEDIATE` RESERVED lock indefinitely), and a second `begin()`
   did not complete within 3 s (busy-wait + the 5-attempt retry loop at
   `sqlite_v2.rs:427-445`).
2. A later `get(k)` returned **`"in-tx"`** — the unrelated autocommit read
   landed on the poisoned connection and read the dropped transaction's
   uncommitted write (read-your-poisoned-transaction).
3. When the next `begin()` draws the poisoned connection itself, the
   auditor's observed failure occurs: `BEGIN IMMEDIATE` errors
   `cannot start a transaction within a transaction`, which is
   *non-retryable* per the string check at `sqlite_v2.rs:436-437`, and
   `begin_tx` returns the error while dropping the still-poisoned
   connection back into the pool for the next victim.

PG reuse differs by PG semantics (source-derived, not live-run): if the
leftover transaction is clean, a subsequent raw `BEGIN` (`postgres_v2.rs:410`)
is a WARNING-level no-op and `begin_tx` "succeeds" inside the *old*
transaction — its eventual `COMMIT` (`postgres_v2.rs:434`) would commit the
dropped transaction's writes too; if the leftover transaction is aborted,
statements (including `BEGIN`) fail with 25P02 until somebody rolls back,
and nobody in this code path does. Either way the connection is bricked or
silently shared. **High stands.**

Turso half **corrected**: the auditor already doubted it; probe at HEAD
(begin → put → drop → get / begin2+put+commit / get) showed **no** leak in
WAL mode: dropped writes never became visible and a second transaction
worked. But the in-code assurance is still unsubstantiated — see B7R-02.

### B7-D02 — `Instant + ttl` after the write, plus `deadline_unix_ms` wrap everywhere

Panic-after-write confirmed by probe: spawned
`acquire(key, Duration::MAX)` panicked
`overflow when adding duration to instant` (std `time.rs`), and the next
normal acquire returned **fencing 2** — the panicking call had already
executed the lease upsert. Sites unchanged: autocommit `sqlite_v2.rs:367`,
`postgres_v2.rs:350` (both after the execute at `sqlite_v2.rs:351-364` /
`postgres_v2.rs:334-347`); Tx variants use `add_duration`
(`sqlite_v2.rs:759`, `postgres_v2.rs:726`, defined `v2.rs:62-71`).

Correction/extension the auditor under-scoped: the *stored* deadline comes
from `deadline_unix_ms` (`v2.rs:58-60`): `now_unix_ms() + ttl.as_millis() as i64`.
The `as i64` truncation wraps for TTLs above ~i64::MAX milliseconds, and
that helper feeds **every** backend's acquire/renew
(`sqlite_v2.rs:350,386,739,779`; `postgres_v2.rs:333,369,706,746`;
`redis_v2.rs:339,370`; `turso_v2.rs:427,472,789,829`), including the
ones the auditor called safe. Those backends saturate only the local
`Lease` deadline (`add_duration`); the row they wrote can already be
expired. Probe (SQLite renew path, which never touches `Instant + ttl`):
acquire → `renew(lease, Duration::from_millis(u64::MAX))` returned
`Ok(true)` — `as_millis() as i64 == -1`, deadline set one ms in the past —
and a competing `acquire` immediately succeeded with fencing 2. The holder
believes it renewed; the lease is already stealable. In debug builds a
TTL with `as_millis() == i64::MAX` additionally panics on the `now + …`
addition at `v2.rs:59` *before* any write (release wraps). So D02 is three
mechanisms sharing one root cause — fix `deadline_unix_ms` to saturate (or
pre-validate TTL) once, and replace the two `Instant::now() + ttl` sites,
and the whole class closes.

### B7-D05 — how `file:` paths are actually handled now (coordinator grep miss explained)

The coordinator could not confirm via grep because the literal token
`file:` never appears in either open: classification is byte-wise in
`sqlite_path_policy.rs:20-27` (`b'f',b'i',b'l',b'e',b':'` →
`SqlitePathKind::FilePrefix`, type at `:2-6`). Both opens then do the same
thing:

- V2: `SqliteConnectOptions::new().create_if_missing(true).filename(Path::new(".").join(path))`
  at `sqlite_v2.rs:48-50`.
- Legacy: identical at `sqlite_storage.rs:59-64`, under the stale comment
  "SQLite itself treats this prefix as URI syntax" (`:60`) — which also
  contradicts the legacy doc comment three lines above ("URI parameters
  are no longer interpreted", `sqlite_storage.rs:44-49`).

`Path::new(".").join("file:probe?mode=memory")` yields
`./file:probe?mode=memory`. What sqlx 0.9.1 does with that on the
*connect* path: `filename()` merely stores the `PathBuf`
(sqlx-sqlite `src/options/mod.rs:228-231`); establish passes it verbatim
to `sqlite3_open_v2` with `SQLITE_OPEN_URI` set
(`src/connection/establish.rs:43-56`), percent-encoding into a
`file:…?` URI **only** when `immutable`/`vfs` params are present
(`establish.rs:94-106`) — neither is set by this crate. The
`build_url()` percent-encoding the auditor cited
(`src/options/parse.rs:118-…`) feeds only `to_url_lossy()` (display,
`src/options/connect.rs:28-29`), not `connect_with`. Because the name now
starts `./`, SQLite's URI recognition (requires a `file:` prefix) never
triggers: the whole string is a literal relative pathname.

Probe (HEAD, scratch cwd): `open("file:probe3?mode=memory")` succeeded and
created a regular on-disk file literally named `file:probe3?mode=memory`;
`open("file:plain.db")` created `file:plain.db`; a literal
`"lit?mode=memory.db"` likewise created a file with `?` in its name;
`:memory:` worked. Extension beyond the auditor's report: an *absolute*
`file:` URI, `open("file:/home/…/abs.db?mode=memory")`, **fails outright**
(`unable to open database file`, code 14) because `./file:/home/…` has
nonexistent parent directories. Verdict: outcome confirmed (parameters
ignored, data on disk where memory mode was requested), mechanism
corrected (raw pathname under `SQLITE_OPEN_URI`, not sqlx percent-encoding),
and the absolute-URI failure is an additional reachable breakage.

## Per-defect verdicts

**B7-D01 (High) — corrected.** Evidence above (`sqlite_v2.rs:420-447`,
`postgres_v2.rs:403-412`); contract at `v2.rs:400-402` ("dropping … must
leave no partial effects") violated for SQLite/PG. Auditor's symptom
("next `begin()` fails … and the recycled connection keeps holding the
write lock") is one rotation of a wider set (probe §D01). Turso: not
reproduced (probe clean in WAL); its doc claim is nevertheless wrong —
B7R-02. Trigger surface is also wider than drop-only — B7R-01.

**B7-D02 (Medium) — corrected/extended.** Panic-after-write reproduced
(`sqlite_v2.rs:351-367`, `postgres_v2.rs:334-350`). The wrapping
`deadline_unix_ms` (`v2.rs:58-60`) silently corrupts stored deadlines on
all backends and on renew (probe), which the auditor's "Tx/Turso/Redis
correctly use saturating add" framing misses: saturation there covers only
the in-memory `Lease` handle.

**B7-D03 (Medium) — confirmed.** `transactions: true` at
`sqlite_v2.rs:94`, `postgres_v2.rs:88`, `turso_v2.rs:168`; isolation still
divergent (`BEGIN IMMEDIATE` `sqlite_v2.rs:429` vs read-committed
`postgres_v2.rs:410` vs Turso MVCC doom vs InMem global generation
`v2.rs:677-678,858-860` bumps — commit-relevant bump sites include lease
renew/release `:801,814`, as reported). Post-commit execution **reproduced**
on SQLite: a `put` future created from `&tx` before `commit(self)`
(`sqlite_v2.rs:467`) and polled only after commit returned `Ok` and its
value was visible via autocommit `get` — the future clones the
`Arc<Mutex<PoolConnection>>` (`sqlite_v2.rs:491-497`), so commit consuming
the handle does not invalidate it. PG same shape by code
(`postgres_v2.rs:431-436`, clone at `:455-456`); Turso same shape by code
(`turso_v2.rs:569-574`, clones at `:598`); InMem harmless as reported
(orphaned snapshot).

**B7-D04 (Medium) — refuted on current base.** At `00e24f93` the auditor
was right (`values[0]` + `unreachable!`). The rebase (commit `b30d6a90`)
replaced it: current `remove_dialogue` is a typed
`let deleted: usize = conn.del(chat_id).await?` with a 0-check
(`redis_storage.rs:67-76`); unexpected reply shapes now surface as
`RedisStorageError`, never panic. No action needed beyond noting the fix
landed via integration, not via this audit.

**B7-D05 (Medium) — confirmed outcome, corrected mechanism.** See §D05.
Recommendation stands (parse URI properly or reject `file:`), plus:
absolute `file:` URIs should fail with a clear error rather than code 14,
`sqlite_path_policy.rs:38-54` tests classification only, no open-level
test exists, and the legacy comment/doc pair (`sqlite_storage.rs:47-49`
vs `:60`) contradicts itself.

**B7-D06 (Medium) — confirmed.** SQL tombstones never deleted
(`sqlite_v2.rs:3-8`, `postgres_v2.rs:3-7`, Turso analogues, e.g.
`turso_v2.rs:231-236`); Redis scripts (`redis_v2.rs:25-95`) contain no
`EXPIRE` (grep: none) and `LUA_REMOVE` (`:41-47`) keeps the hash; legacy
generation rows persist (`sqlite_storage.rs:87-90`, trigger writes
`:107-119`). Minor extension: InMem V2 also retains tombstone entries
forever (`v2.rs:464-473` sets `value = None`, entry stays) — bounded by
process lifetime there, so mostly an operational note for the SQL/Redis
backends, as reported.

**B7-D07 (Medium) — confirmed.** `NotFound`/`LeaseLost` (`v2.rs:209,214`)
have no construction sites (grep: only definitions + Display arm
`v2.rs:224,226`); unconditional `Backend` passthrough at `v2.rs:230`
(`sqlite_v2.rs:31-33`, `postgres_v2.rs:30-32` and analogues) vs the
no-leak promise at `v2.rs:205-206` and Cloudflare's sanitizer
(`cloudflare_sqlite_v2.rs:173-177`); legacy SQLite "disappeared" errors
split between synthetic `sqlx::Error::Configuration`
(`sqlite_storage.rs:291-295` and `:370-374`) and `DialogueNotFound`
(`:326`) for the same condition, as reported.

**B7-D08 (Low) — confirmed, extended.** Unchecked indexing at
`redis_v2.rs:252,256-257,290,320` (missing outcome elements panic;
`unwrap_or_default()` at `:256` fabricates an empty existing value);
`observe` defaults an unparsable `ver` to 0 (`:225-230`);
`changed_outcome` does the same (`:165-176`, esp. `:172`). Extension:
lease paths index/default identically — `lua_int(&outcome[0]).unwrap_or(0)`
at `:347` (silently reports "held by another" on a malformed reply),
`:374` and `:389` (silently reports lost/false).

**B7-D09 (Low) — confirmed.** Caller-clock deadlines: `sqlite_v2.rs:349-350`,
`postgres_v2.rs:332-333`, `redis_v2.rs:338-339` (now passed into Lua),
`turso_v2.rs:426-427`. Still a documentation/design question (B7 OQ4
stands).

**B7-D10 (Low) — confirmed.** Retry bounds: autocommit 4
(`sqlite_v2.rs:198`, `postgres_v2.rs:189`), PG-Tx **3**
(`postgres_v2.rs:559`) — sole outlier; SQLite-Tx and both Turso variants
are 4 (`sqlite_v2.rs:591`, `turso_v2.rs:284,683`). Fencing cast drift:
bare `as u64` autocommit (`sqlite_v2.rs:367`, `postgres_v2.rs:350`) vs
`.max(0)` Tx (`sqlite_v2.rs:758`, `postgres_v2.rs:725`) — feeds D02.
Legacy duplication acknowledged at `postgres_storage.rs:95-96`.

**B7-D11 (Low) — confirmed.** Public `Version::new` (`v2.rs:166-168`) and
`Lease::from_parts` (`v2.rs:349-351`); SQL backends issue instance-0 tokens
(e.g. `sqlite_v2.rs:175-178`, `postgres_v2.rs:169-176`) interchangeable
across handles to a database, documented at `v2.rs:157-159` but forgeable
cross-database. InMem first fencing is 0 (`v2.rs:572` `fetch_add` returns
the old value; counter init `v2.rs:641`) vs 1 elsewhere (e.g. Lua
`redis_v2.rs:73`, SQL insert literal `1`). Legacy `RowVersion`
(`sqlite_storage.rs:386-398`) binds only `(rowid, generation, bytes)`,
compared at `:351-364`; eraser downgrades unknown tokens to unit
(`lib.rs:450,454`). One precision the auditor omitted: legacy
`ObservedVersion::new` is `pub(crate)` (`lib.rs:287`), so external users
cannot *forge* legacy tokens — only present genuine ones cross-instance.
V2 constructors are fully public.

**B7-D12 (Low) — confirmed.** `sqlx` feature at `Cargo.toml:38`, zero
`cfg(feature = "sqlx")` in `src/` (grep empty), backend gates reference
only `sqlite-storage-*`/`postgres-storage-*`/etc. (`lib.rs:30-67`);
`cargo check --features sqlx` passes exposing no SQL backend.
Cloudflare: feature `Cargo.toml:31`, `worker` dep only for
`target_os = "emscripten"` (`Cargo.toml:117-118`), module gated identically
(`lib.rs:17-20`); enabling on `wasm32-unknown-unknown` compiles and
exposes nothing (check passes on native too).

**B7-D13 (Low) — confirmed.** No maximum-value constant anywhere (grep
clean); `put` signatures take unbounded `Vec<u8>` (`v2.rs:292-293`);
serializers feed stored bytes straight to `from_slice`
(`serializer.rs:27,49,77`); `serde_cbor 0.11` / `bincode 1.3` at
`Cargo.toml:110-111`, exact pins at `:112,115`.

**B7-D14 (Low) — confirmed, extended.** SQLite V2 uses bare sqlx pool
defaults (`sqlite_v2.rs:55`); PG V2 `open` has no `max_connections`
(`postgres_v2.rs:38`) unlike legacy PG (`postgres_storage.rs:61`); Redis
V2 `open` is lazy/unvalidated (`redis_v2.rs:127-137`, comment admits
first-use failure); Turso discards `busy_timeout` at `turso_v2.rs:118`
**and** at `turso_v2.rs:539` (begin path — extension); busy classification
by string matching at `sqlite_v2.rs:436-437`, `turso_v2.rs:49-52,583`.

**B7-D15 (Low) — confirmed, extended.** `inmem_capabilities_are_honest`
asserts `caps.leases` unconditionally (`v2.rs:1190-1193`) while
`IN_MEM_LEASES` is false on bare Wasm (`v2.rs:604-605`,
`inmem_lease_policy.rs:3-5`) and README advertises that target
(`README.md:15-19`). Extension: `tx_lease_capabilities_match_expiry_and_fencing`
hard-asserts the same at `v2.rs:1201-1202` (and exercises real leases).

## Missed by B7 (new)

### B7R-01 (Medium) — D01 trigger surface: failed/cancelled commit, rollback, and begin also poison the pool

Dropping the handle is only one way to abandon a raw transaction.
`commit`/`rollback` on SQLite (`sqlite_v2.rs:467-481`) and PG
(`postgres_v2.rs:431-445`) execute `COMMIT`/`ROLLBACK` and propagate errors
with `?`; on error — or if the returned future is dropped mid-execute
(timeout/cancellation) — `self` is dropped and the connection returns to
the pool still in-transaction (a failed COMMIT is exactly the case where
the transaction survives). Likewise, dropping a `begin()` future
(`sqlite_v2.rs:454-461`, `postgres_v2.rs:419-425`) while its
`BEGIN IMMEDIATE`/`BEGIN` execute is in flight drops the local
`PoolConnection` mid-statement; pool-return ping passes (see D01), so a
successfully-executed BEGIN whose `SqliteTx` was never constructed still
poisons the slot. The auditor tested only the clean drop path; the fix
(drop guard / `sqlx::Transaction` / close-on-abandon) must cover all four
paths, and regression tests should include commit-failure (e.g. COMMIT
against a busy/locked DB) and cancelled-begin cases.

### B7R-02 (Low) — TursoTx drop-rollback documentation is unsubstantiated for raw BEGIN

`turso_v2.rs:525-528` claims dropping the handle "rolls back via
connection drop in the core engine". TursoTx holds a bare
`turso::Connection` (`turso_v2.rs:529-531`) under a raw
`execute("BEGIN IMMEDIATE"/"BEGIN CONCURRENT")` (`:535,540`). In turso
0.8.4, `Connection` has **no `Drop` impl** (its `inner` Arc is recycled to
the SDK pool; `src/connection.rs:52-66`), and the dangling-transaction
machinery (`DropBehavior`, set on `Transaction` drop,
`src/transaction.rs:230-241`) applies only to SDK `Transaction` objects —
never created here. The header at `turso_v2.rs:16-18` even acknowledges
the binding's "lazy dangling-transaction rollback hazard" for autocommit
ops. Probe found the simple WAL drop benign (no poison, no leak after a
later tx commit), so today this is a false-assurance/documentation defect
plus an unexamined corner: op futures clone the connection
(`turso_v2.rs:598` et al.), so a post-drop op future keeps the connection —
and its open transaction — alive past `TursoTx` drop (cf. D03). Either
drive transactions through the SDK `Transaction` handle or correct the
doc and add the drop test the comment implies exists.

### B7R-03 (Low) — TraceStorage: observe/recover are not logged; update still formats before write

New code from the rebase (`b30d6a90`) fixed laziness for get/remove but
`observe_dialogue`/`recover_dialogue` still forward silently
(`trace_storage.rs:83-104`), despite the type doc claiming it "logs all
actions" (`trace_storage.rs:8-14`; the timing disclaimer lists only
get/remove/update/insert). `update_dialogue` still runs user `Debug`
formatting *before* the inner write (`trace_storage.rs:60-61`; now gated
by `log_enabled!` and logged only on success at `:62-64`), so a panicking
or side-effectful `Debug` prevents the store — inconsistent with
get/remove, which log the attempt before calling (`:45-47,73-75`). B7's
table noted the pre-write formatting but not the observe/recover silence
created/left by the rebase. No tests exist for this wrapper
(`trace_storage.rs` has no test module).

### B7R-04 (Low) — Legacy PG `open` races itself (the exact race V2 already fixed)

`PostgresStorage::open` runs a bare autocommit
`CREATE TABLE IF NOT EXISTS teloxide_dialogues …`
(`postgres_storage.rs:62-64`, SQL at
`postgres_storage/queries/create_teloxide_dialogues.sql:1-4`) with no
serialization. Two concurrent opens can both pass the existence check and
one dies on `pg_type_typname_nsp_index` (23505) — the precise failure the
V2 backend documents and prevents with a transaction-scoped advisory lock
(`postgres_v2.rs:40-50`). B7's table noted the missing lock in passing but
never rated it; it is the same defect class, still live in the legacy
backend that most existing users actually call.

### B7R-05 (Low) — Legacy SQLite recovery can panic on a stateful `Serializer`

In the undecodable branch, recovery first reduces
`deserialize(...).ok()` to a discriminant (`sqlite_storage.rs:331`), then
on version mismatch deserializes *again* and `.expect("current row was
just observed undecodable")` (`:344-349`). The `Serializer` trait takes
`&self` and permits interior state (`serializer.rs:6-11`); a
non-deterministic implementation returning `Err` then `Ok` for the same
bytes turns a storage call into a panic. Built-in Json/Cbor/Bincode are
pure, so reachability needs a custom stateful serializer — hence Low —
but the double decode is also wasted work on the hot error path; capture
the first `Result` instead of re-decoding.

### B7R-06 (Low) — Turso silently reads non-BLOB values as absent

`read_current` maps any value that is neither `Blob` nor `Null` to `None`
(`turso_v2.rs:144-148`), and `get` does the same (`turso_v2.rs:187-190`).
A row written out-of-band with TEXT storage class (manual SQL, another
client, a future schema change) is indistinguishable from a tombstone:
`get` returns `None`, `observe` reports Absent — silent data invisibility
instead of the decode/backend error the SQL backends would produce.
Precondition is external writes to a table this crate owns, hence Low,
but "absent" is the worst of the possible wrong answers here.

## Report corrections (stale at `00e24f93`, not defects)

- **Test census**: B7's "52 tests / 40 passed" predates the rebase. At HEAD
  the same feature set runs **42 passed**; the +2 are
  `in_mem_storage.rs:227-247` (`pending_read_does_not_block_replacement_and_keeps_its_snapshot`)
  and `:249-256` (`snapshots_do_not_require_dialogue_to_be_sync`).
- **Legacy InMem rework** (`25717b2b`): storage is now
  `HashMap<ChatId, Arc<Mutex<D>>>` (`in_mem_storage.rs:29`); `get_dialogue`
  captures the entry under the map lock then clones outside it
  (`:80-86`), `remove_dialogue` drops the removed `Arc` after unlock
  (`:53-56`), rejected atomic-insert candidates drop after unlock
  (`:95-117`, probe test `:208-225`). B7's architecture table (map of
  `D` under one lock, clone-under-lock implications) describes the old
  implementation; semantics (absent-remove = error, atomic insert) are
  unchanged and the Drop-probe guarantees B7 praised still hold, now with
  per-entry locking and its documented same-chat clone serialization
  (`in_mem_storage.rs:18-21`).
- **Shared harness partially exists now**: `tests/statistics_conformance.rs`
  provides a backend-generic `conformance<S>` driver (`:30`) instantiated
  for InMem (`:163`), SQLite (`:201-205`), PG (`:211`), Redis (`:222`),
  Turso WAL/MVCC (`:230-243`), plus an amplification measurement (`:256`).
  B7's "no shared conformance harness" is corrected in scope: this is a
  *statistics-projection* suite, still not a KV/CAS/lease/tx trait
  conformance suite — the drift in D02/D10 remains unguarded, but the
  blanket claim needs the qualifier.
- **TraceStorage laziness** (`b30d6a90`): unpolled futures no longer log
  (`trace_storage.rs:11-14` doc, impl `:45-48,59-66,73-76`); B7's
  "Debug-formats before write" note should now read "formats (when trace
  is enabled) before the write, logs only on success" — see B7R-03 for
  what remains.

## Disposition of B7 open questions

- OQ1 (PG tx-drop): **answered** — sqlx 0.9.1 pool-return ping succeeds
  in-transaction for both drivers (see D01); PG High rating justified
  without a live PG.
- OQ2 (Turso `Connection::clone` concurrency/drop): **partially answered**
  — simple drop and two concurrent quick `put`s behaved (probe); the
  documented rollback mechanism is still wrong (B7R-02). Concurrent
  long-running ops on cloned connections remain untested upstream.
- OQ3 (Cloudflare CI reality): unchanged, not re-investigated.
- OQ4/OQ5 (lease clock authority, tx isolation intent): unchanged design
  questions; D03/D09 stand as documentation defects until answered.
- OQ6 (`file:` intent): mechanism settled (D05); intent still needs an
  owner decision.
- OQ7 (tombstone GC): unchanged.
- OQ8 (cross-instance legacy tokens): unchanged; see D11 precision note.
- OQ9 (value-size limits): unchanged; D13 stands.

## Verification log

| Check | Result |
|---|---|
| Probe P1 SQLite dropped-tx poisoning (lock held, read sees `in-tx`, begin stalls) | PASS (defect reproduced) |
| Probe P2 SQLite post-commit `put` future persists | PASS (defect reproduced) |
| Probe P3 `acquire(Duration::MAX)` panics after write (next fencing = 2) | PASS (defect reproduced) |
| Probe P3 renew with wrapping TTL returns `true`, lease immediately reacquirable | PASS (defect reproduced) |
| Probe P4 `file:` opens create literal files; absolute `file:` fails code 14; `:memory:` ok | PASS (defect reproduced/extended) |
| Probe P5 Turso WAL dropped tx: no leak/poison; concurrent puts ok | PASS (no defect observed) |
| `cargo test -p teloxide-storage --features sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer --lib` | PASS (42/42) |
| `cargo check --features sqlx` / `cloudflare-sqlite-storage` / `turso-storage` | PASS |
| PG/Redis live reproduction | NOT RUN (no services) — PG conclusions are sqlx-source-derived |

## Final summary

At current HEAD the B7 report is substantially accurate: 11 of 15 defects
confirm (8 plainly, 3 with extensions), D01/D02/D05
confirm in outcome with corrected/widened mechanisms (D01's pool semantics
are now source-proven for PG and probe-broadened for SQLite; D02 extends
to silent lease corruption on renew and every backend; D05's mechanism is
raw-pathname-under-`SQLITE_OPEN_URI`, and absolute `file:` URIs fail
outright), and D04 alone is refuted because the rebase already fixed it.
Six missed items (B7R-01…06) add the failed/cancelled-commit poisoning
paths, the unsubstantiated Turso drop-rollback claim, TraceStorage's
silent observe/recover, the legacy-PG open race V2 already solved, a
stateful-serializer panic in legacy recovery, and Turso's silent
absent-on-TEXT reads. The rebase also invalidates B7's test census and
its legacy-InMem description (both corrected above); its "no conformance
harness" claim now needs the statistics-suite qualifier. Priority order
is unchanged: D01 (incl. B7R-01 paths) first, then the one-line-class
`deadline_unix_ms` saturation + two `Instant + ttl` sites (D02), then
D05's path-policy decision.
