# B7 — teloxide-storage audit

Auditor scope: `crates/teloxide-storage/**` at HEAD
`00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`. Read-only; only this report was
written. Verification runs: `cargo test -p teloxide-storage --features
sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer
--lib` → 40 passed; `cargo check --features sqlx` and `--features
cloudflare-sqlite-storage` → pass; three out-of-tree probe binaries (since
removed) reproduced B7-D01, B7-D02 and B7-D05. Turso/PostgreSQL/Redis tests
were **not run** locally (no PG/Redis services; Turso not compiled in this run).

## Scope

| Area | Files |
|---|---|
| Crate manifest, docs | `crates/teloxide-storage/Cargo.toml` (127 lines), `README.md` |
| V2 contracts + InMem V2 | `src/v2.rs` (1261), `src/inmem_lease_policy.rs` (5) |
| V2 backends | `src/sqlite_v2.rs` (943), `src/postgres_v2.rs` (847), `src/redis_v2.rs` (458), `src/turso_v2.rs` (1048), `src/cloudflare_sqlite_v2.rs` (261), `src/cloudflare_sqlite_cas_policy.rs` (42), `src/sqlite_path_policy.rs` (55) |
| Legacy dialogue API | `src/lib.rs` (503, traits `Storage`/`AtomicStorage`, erasure), `src/in_mem_storage.rs` (209), `src/sqlite_storage.rs` (881), `src/postgres_storage.rs` (191) + `src/postgres_storage/queries/*.sql`, `src/redis_storage.rs` (240), `src/trace_storage.rs` (120) |
| Serializer | `src/serializer.rs` (79) |
| Bench | `benches/v2_ops.rs` (148) |

≈7.3k lines of Rust (src + bench), 52 unit tests (counted below). No
`unsafe` (one comment mention, `cloudflare_sqlite_v2.rs:87`). No
testcontainers (see Test coverage).

## Architecture

Two independent API generations coexist in one crate and share **no storage
layout, keyspace, or migration path**:

- **Legacy (V1)**, gated by feature `dialogue`: `teloxide-storage::Storage<D>`
  (`lib.rs:121`) — `get/update/remove_dialogue` keyed by `ChatId`, plus
  defaulted `observe_dialogue`/`recover_dialogue` (conditional recovery of
  absent/undecodable rows, `lib.rs:178-232`) and the opt-in `AtomicStorage`
  (`insert_dialogue_if_absent`, `lib.rs:325-353`). Backends hold a generic
  `Serializer` (JSON/CBOR/Bincode, `serializer.rs`). Error types are
  per-backend enums (`InMemStorageError`, `SqliteStorageError<SE>`, …).
  Only the SQLite legacy backend implements decode-aware
  `observe_dialogue`/`recover_dialogue`/`is_decode_error`
  (`sqlite_storage.rs:194-383`, generation triggers `sqlite_storage.rs:95-120`);
  PostgreSQL/Redis/InMem inherit the defaults (decode errors surface as
  `Err`, recovery returns `Unsupported`).
- **Storage V2**, always compiled (`pub mod v2`): byte-oriented
  `KvStorage` / `VersionedStorage` (CAS) / `LeaseStorage` /
  `TransactionalStorage`+`Transaction` (`v2.rs:284-426`) over `ScopedKey`
  (`v2.rs:111-134`). Unified error `StorageError` (`v2.rs:208`). Backends
  implement only traits they can prove and report the rest via
  `Capabilities` (`v2.rs:277-281`); in practice leases/transactions are
  mostly compile-time (trait absence), with one runtime case: InMem leases
  return `Unsupported` on bare Wasm (`v2.rs:604-617`,
  `inmem_lease_policy.rs:3-5`).

```mermaid
classDiagram
    class KvStorage { <<trait v2.rs:284>> }
    class VersionedStorage { <<trait v2.rs:301>> }
    class LeaseStorage { <<trait v2.rs:369>> }
    class TransactionalStorage { <<trait v2.rs:416>> }
    class Transaction { <<trait v2.rs:405>> }
    class InMemKvStorage { v2.rs:624 }
    class SqliteKvStorage { sqlite_v2.rs:36 }
    class PostgresKvStorage { postgres_v2.rs:26 }
    class RedisKvStorage { redis_v2.rs:98 }
    class TursoKvStorage { turso_v2.rs:40 }
    class DurableObjectSqliteStorage { cloudflare_sqlite_v2.rs:57 }
    KvStorage <|.. InMemKvStorage
    VersionedStorage <|.. InMemKvStorage
    LeaseStorage <|.. InMemKvStorage
    TransactionalStorage <|.. InMemKvStorage
    KvStorage <|.. SqliteKvStorage
    VersionedStorage <|.. SqliteKvStorage
    LeaseStorage <|.. SqliteKvStorage
    TransactionalStorage <|.. SqliteKvStorage
    KvStorage <|.. PostgresKvStorage
    VersionedStorage <|.. PostgresKvStorage
    LeaseStorage <|.. PostgresKvStorage
    TransactionalStorage <|.. PostgresKvStorage
    KvStorage <|.. RedisKvStorage
    VersionedStorage <|.. RedisKvStorage
    LeaseStorage <|.. RedisKvStorage
    KvStorage <|.. TursoKvStorage
    VersionedStorage <|.. TursoKvStorage
    LeaseStorage <|.. TursoKvStorage
    TransactionalStorage <|.. TursoKvStorage
    KvStorage <|.. DurableObjectSqliteStorage
    VersionedStorage <|.. DurableObjectSqliteStorage
```

```mermaid
sequenceDiagram
    participant C as Caller
    participant B as Backend (SQL/Redis/Lua)
    Note over C,B: replace_if_version(observedVersion, value)
    C->>B: observe(key) → Present{value, Version{instance,key,counter}}
    C->>B: UPDATE … SET value=?, version=version+1 WHERE scope/key AND version=? AND value IS NOT NULL
    alt rows_affected == 1
        B-->>C: ConditionalOutcome::Applied
    else 0 rows (stale / foreign / absent / tombstone)
        B->>B: SELECT value, version (read-back, separate statement*)
        B-->>C: ConditionalOutcome::Changed{current}
    end
    Note over C,B: *except InMem (single lock) and Cloudflare (synchronous, single-threaded DO): read-back is atomic w.r.t. the attempt
```

Serialization: legacy stores `Serializer` output bytes (`Json` default;
`Cbor`/`Bincode` behind features); V2 stores raw caller bytes. There is no
format marker/versioning in stored dialogue bytes, so switching serializer
on an existing database yields undecodable rows (recoverable only on
SQLite legacy).

Key mechanisms per backend:

- **InMem V2** (`v2.rs:428-1006`): one `std::Mutex` over
  `HashMap<ScopedKey,InMemEntry>`; version = per-key counter, tombstones
  retained (`mem_remove_present`, `v2.rs:464`). Transactions clone the whole
  state at `begin()` and optimistic-commit via a global `generation`
  counter (`v2.rs:831-871`).
- **SQLite/PG/Turso V2**: one row per key, `value IS NULL` tombstone,
  monotonic `version` (`sqlite_v2.rs:3-8` and analogues); every conditional
  op is a single upsert/`UPDATE … WHERE version=?` statement (atomic across
  pool connections/processes sharing the DB). Leases are a second table
  with guarded upsert (`deadline <= now`), fencing incremented per
  acquisition, `release` sets deadline 0.
- **Redis V2** (`redis_v2.rs:25-95`): per-key hashes (`v`/`ver`, lease hash
  `fencing`/`deadline`), each conditional op one Lua script (atomic,
  single-node only, no cluster claim `redis_v2.rs:3-9`). Keys are
  length-prefixed (`v:{len}:{scope}{key}`, `redis_v2.rs:106-108`) — scope/key
  collisions impossible.
- **Cloudflare** (`cloudflare_sqlite_v2.rs`): synchronous Durable Object
  SQLite (`SqlStorage`), KV+CAS only; revisions bound as decimal text to
  avoid JS Number rounding (`cloudflare_sqlite_v2.rs:151-155`, policy in
  `cloudflare_sqlite_cas_policy.rs`); token identity is an `Arc<()>` per
  handle — separately opened handles reject each other's tokens even in the
  same object (`cloudflare_sqlite_v2.rs:48-50`).
- **Policies**: `sqlite_path_policy.rs` classifies `":memory:"` / `file:` /
  literal paths (shared by legacy and V2 SQLite opens, used at
  `sqlite_v2.rs:44-54`, `sqlite_storage.rs:54-68`);
  `cloudflare_sqlite_cas_policy.rs` admits a revision iff handle+scope+key
  match and revision > 0.

## Contracts & invariants

V2 trait contract (`v2.rs:1-25`): conditional mismatches are values
(`Changed`/`Existing`), never errors; work happens at first poll
(unpolled future = no mutation); conditional replace/remove apply only to
a *present* value with matching version; tokens distinguish
delete→recreate (ABA) or the backend must not claim CAS. Outcomes and
cancellation (ambiguous outcome after drop; blind retry forbidden) are
documented there. **No equivalent capability/introspection exists for the
legacy traits** — recovery support is discoverable only by calling
`recover_dialogue` and getting `Unsupported`, or by type.

| Backend | KV | Versioned CAS mechanism | Leases / fencing start | Transactions | Token instance binding | Error type | Atomicity scope / notes |
|---|---|---|---|---|---|---|---|
| `InMemKvStorage` (`v2.rs:624`) | ✓ | counter in `HashMap`, `std::Mutex` | ✓ (not bare Wasm) / first fencing **0** (`v2.rs:572`) | ✓ snapshot-clone + global generation optimistic commit | per-instance `instance_id` (from 1) | `StorageError` | single process/instance; foreign-instance tokens rejected |
| `SqliteKvStorage` (`sqlite_v2.rs:36`) | ✓ | single-statement upserts/UPDATEs, tombstone rows | ✓ / 1 | ✓ `BEGIN IMMEDIATE` on pooled conn (B7-D01/D03) | instance `0` — interchangeable across handles to same DB; cross-DB misuse documented (`v2.rs:157-159`) | `StorageError::Backend(sqlx)` | `Database is locked` possible across processes; busy_timeout default 5s (sqlx) |
| `PostgresKvStorage` (`postgres_v2.rs:26`) | ✓ | same SQL shape, `$n` binds | ✓ / 1 | ✓ raw `BEGIN` (read-committed) (B7-D01/D03) | instance `0` | `StorageError::Backend(sqlx)` | schema install serialized by advisory lock (`postgres_v2.rs:45-50`) |
| `RedisKvStorage` (`redis_v2.rs:98`) | ✓ | single Lua scripts/EVAL | ✓ / 1 | ✗ (`transactions:false`) | instance `0` | `StorageError::Backend(redis)` | single node; `open()` lazy, unvalidated (`redis_v2.rs:131-137`) |
| `TursoKvStorage` (`turso_v2.rs:40`) | ✓ | single statements, `busy_timeout` 5s + whole-op conflict retry ×5 (`turso_v2.rs:109-129`) | ✓ / 1 | ✓ `BEGIN IMMEDIATE` (WAL) / `BEGIN CONCURRENT` (MVCC) | instance `0` | `StorageError::Backend(turso)` | multiprocess explicitly not claimed (`turso_v2.rs:19-21`); MVCC conflicts surface as `Backend`, not `VersionConflict` |
| `DurableObjectSqliteStorage` (`cloudflare_sqlite_v2.rs:57`) | ✓ | single statements, sync, text-bound revision | ✗ (trait absent) | ✗ (trait absent) | per-handle `Arc<()>` identity, strictest | `StorageError::Backend(sanitized io::Error)` (`:173-177`) | atomic attempt+read-back (no awaits between); emscripten only (`lib.rs:17-20`) |
| `InMemStorage` legacy (`in_mem_storage.rs:23`) | dialogue only | — (`AtomicStorage` insert-if-absent ✓ under tokio Mutex) | n/a | n/a | n/a | `InMemStorageError::DialogueNotFound` | `remove` of absent = error (V1 contract, `lib.rs:124-127`); no observe/recover |
| `SqliteStorage` legacy (`sqlite_storage.rs:21`) | dialogue only | observe/recover ✓ via `(rowid,generation,bytes)` token + DB triggers (`:95-119,:386-398`) | n/a | n/a | **no instance binding** on `ObservedVersion` | `SqliteStorageError<SE>` | only legacy backend with recovery; triggers recreated transactionally on every `open` |
| `PostgresStorage` legacy (`postgres_storage.rs:34`) | dialogue only | — (`AtomicStorage` ✓ single INSERT … DO NOTHING) | n/a | n/a | n/a | `PostgresStorageError<SE>` | no observe/recover/is_decode (defaults); `open` has no advisory-lock schema serialization (cf. V2) |
| `RedisStorage` legacy (`redis_storage.rs:38`) | dialogue only | — (`AtomicStorage` SET NX ✓) | n/a | n/a | n/a | `RedisStorageError<SE>` | no observe/recover/is_decode; `get` releases pool conn before deserialize (`:105-119`, tested) |
| `TraceStorage` (`trace_storage.rs:12`) | forwards all, incl. observe/recover/atomic | — | n/a | n/a | — | inner's | `Debug`-formats dialogue at trace level before write (`:54-59`); no tests |

Cross-cutting invariants (verified by reading):

- All V2 conditional writes are single statements/scripts — no
  read-modify-write in Rust code. The *read-back* after a failed CAS is a
  separate statement on SQL backends (snapshot is "current at read-back",
  not "current at failed attempt").
- Leases: acquire iff free/expired (`deadline <= now`), renew iff same
  fencing and unexpired, release iff same fencing even if expired
  (matches `v2.rs:391-394` on all backends). Zero TTL = immediately
  expired everywhere.
- Legacy V1 `remove_dialogue` on absent key is an **error** on every
  backend; V2 `remove` is idempotent. Intentional generation difference,
  documented in each file.
- V1 and V2 keyspaces are disjoint (legacy tables `teloxide_dialogues` vs
  V2 `teloxide_storage_v2(+_leases)`; legacy Redis raw `chat_id` keys vs V2
  `v:`/`l:` hashes). No migration bridge exists in this crate.

## Defects

Severity: High = data loss/corruption or pool-wide failure reachable by
normal API use; Medium = reachable failure/data misplacement or contract
violation; Low = robustness/maintainability hazards needing unusual inputs.

### B7-D01 (High) — Dropped SQLite/PG transaction poisons the connection pool

- Evidence: `sqlite_v2.rs:425-446` begins a *raw* `BEGIN IMMEDIATE` via
  `conn.execute(...)` (`:429`) and stores the `PoolConnection` in
  `SqliteTx` (`:420-422`) with no `Drop` impl; `postgres_v2.rs:407-412`
  does the same with raw `BEGIN` (`:410`), `PgTx` at `:403-405`. This
  bypasses `sqlx::Transaction` (which rolls back on drop). sqlx 0.9 pool
  return performs no rollback (verified in sqlx-core 0.9.1 sources:
  release path only pings / runs optional `after_release`, default None).
  Contract requires drop-without-finish to leave "no partial effects"
  (`v2.rs:400-402`); Turso documents its drop-rollback assumption
  (`turso_v2.rs:525-528`), SQLite/PG document and test nothing.
- Reproduced (probe, SQLite V2): begin tx, `put`, `drop(tx)` → next
  `begin()` fails `cannot start a transaction within a transaction`, and
  the recycled connection keeps holding the `BEGIN IMMEDIATE` write lock
  (a subsequent unrelated `acquire` failed with `database is locked`).
  One forgotten/panicked transaction therefore wedges the pool's writers.
- Recommendation: use `sqlx::Transaction` (spawned rollback on drop) or an
  explicit drop guard that rolls back / closes the connection; add a
  drop-without-commit regression test (SQLite + PG). Same audit for Turso
  handles held by spawned op futures.

### B7-D02 (Medium) — Absurd TTL panics *after* the lease row is written (SQLite/PG autocommit)

- Evidence: `sqlite_v2.rs:367` and `postgres_v2.rs:350` compute
  `Instant::now() + ttl` (panics on overflow) *after* executing the lease
  upsert (`sqlite_v2.rs:351-364`, `postgres_v2.rs:334-347`). Tx variants
  correctly use saturating `add_duration` (`sqlite_v2.rs:759`,
  `postgres_v2.rs:726`), as do Turso/Redis/InMem. Compounding:
  `deadline_unix_ms` (`v2.rs:58-60`) truncates `ttl.as_millis() as i64`
  (wrap → negative deadline for huge TTLs).
- Reproduced (probe, SQLite V2, debug): `acquire(key, Duration::MAX)`
  panics `overflow when adding duration to instant`; a following normal
  acquire returns fencing **2** — the panicked call already inserted a
  lease row (fencing 1, negative deadline, instantly expirable).
- Recommendation: use `add_duration(Instant::now(), ttl)` everywhere;
  make `deadline_unix_ms` saturating and reject/clamp absurd TTLs before
  any write.

### B7-D03 (Medium) — Transaction contract is backend-divergent; in-flight ops can execute after commit

- Evidence: all SQL/Turso backends advertise `transactions: true`
  (`sqlite_v2.rs:94`, `postgres_v2.rs:88`, `turso_v2.rs:168`) but isolation
  differs: SQLite `BEGIN IMMEDIATE` serializes writers at `begin`
  (`sqlite_v2.rs:429`, tested at `:908-928`); PG is plain read-committed
  `BEGIN` (`postgres_v2.rs:410`); Turso MVCC dooms the tx on write-write
  conflict, surfacing a raw `Backend` error from statements
  (`turso_v2.rs:1016-1022` test accepts either); InMem is optimistic with
  a *global* generation (any unrelated mutation — even a lease renew —
  fails commit, `v2.rs:443-445,858-860`). The trait doc (`v2.rs:397-404`)
  specifies none of this. Additionally, ops take `&self` and clone the
  connection handle (e.g. `sqlite_v2.rs:491-506`), while `commit(self)`
  consumes the handle (`sqlite_v2.rs:467`): a spawned op future that
  acquires the tx mutex/connection *after* `COMMIT` executes in
  autocommit and its writes persist outside any transaction (same shape
  in PG `:431-446`, Turso `:569-574`; InMem is harmless — writes land in an
  orphaned snapshot).
- Recommendation: specify isolation/conflict semantics per backend in the
  trait docs (or capability flags); make commit invalidate the handle
  (generation flag checked by every op) so post-commit ops fail instead
  of executing.

### B7-D04 (Medium) — Legacy Redis `remove_dialogue` can panic (`unreachable!` + unchecked indexing)

- Evidence: `redis_storage.rs:70-84` — matches `Value::Array`, indexes
  `values[0]`, and hits `unreachable!("Must return …")` (`:84`) for any
  other reply shape (non-standard proxy/cluster replies, protocol drift).
  A storage call must not panic on server reply shape.
- Recommendation: return a `RedisStorageError` on unexpected shape; use
  `values.first()`.

### B7-D05 (Medium) — `file:` SQLite paths silently become literal filenames; URI parameters ignored

- Evidence: `sqlite_path_policy.rs:20-27` classifies `file:…` as
  `FilePrefix`; both opens then pass `Path::new(".").join(path)` to
  sqlx `filename()` (`sqlite_v2.rs:48-50`, `sqlite_storage.rs:59-64`,
  comment at `:60` claims "SQLite itself treats this prefix as URI
  syntax"). sqlx 0.9 `filename()` does no URI treatment — it
  percent-encodes the whole name into its own `file:…?mode=rwc` URI
  (verified in sqlx-sqlite 0.9.1 `options/parse.rs`/`establish.rs`).
- Reproduced (probe): `open("file:probe3?mode=memory")` created a regular
  on-disk file literally named `file:probe3?mode=memory` — parameters
  ignored, dialogue data persisted to disk where the caller expected
  memory mode.
- Recommendation: either parse the URI properly (pass through sqlx URL
  parsing) or reject `file:` paths explicitly; add an open-level test
  (current policy test `sqlite_path_policy.rs:38-54` only tests
  classification).

### B7-D06 (Medium) — Unbounded tombstone/generation retention; no GC or compaction path

- Evidence: V2 SQL backends never delete rows (`value=NULL` tombstones,
  `sqlite_v2.rs:3-8`, `postgres_v2.rs:3-7`, Turso idem; Redis hashes have
  no TTL — scripts `redis_v2.rs:25-95` never `EXPIRE`); legacy SQLite
  `teloxide_dialogue_generations` rows persist per chat forever
  (`sqlite_storage.rs:87-94`). Retention is required for ABA protection,
  but no trait method, backend option, or documented operational procedure
  exists to reclaim keys whose tokens can no longer be presented. Deleted
  keys' `(scope,key)` are retained indefinitely (values are nulled).
- Recommendation: document the retention cost as an operational contract;
  consider a GC/compaction API (e.g. drop tombstones older than a
  caller-supplied horizon, accepting the ABA trade-off explicitly).

### B7-D07 (Medium) — Error contract incompleteness and payload-leak inconsistency

- Evidence: (a) `StorageError::NotFound` and `StorageError::LeaseLost`
  (`v2.rs:209-214`) are **never constructed** anywhere in the crate
  (grep: only the definitions) — the documented error surface is partly
  dead, and lease loss is reported only as `false`. (b) Doc promise
  "Payloads are never embedded: stored values and keys must not leak"
  (`v2.rs:205-206`) vs `Backend` Display passthrough (`v2.rs:230`) of raw
  sqlx/redis/turso errors, whose server messages can embed key material
  (e.g. PG unique-violation detail). Cloudflare backend deliberately
  sanitizes (`cloudflare_sqlite_v2.rs:173-177`); others do not.
  (c) Legacy SQLite recovery returns `DialogueNotFound` when the row is
  absent at read time (`sqlite_storage.rs:326`) but a synthetic
  `sqlx::Error::Configuration("dialogue disappeared during recovery")`
  for the same condition after a lost race (`:291-295`, `:370-374`).
- Recommendation: emit or remove `NotFound`/`LeaseLost`; sanitize or
  document backend-error contents; unify the legacy "disappeared" error.

### B7-D08 (Low) — Redis V2 response parsing panics on short arrays, silently defaults on parse failure

- Evidence: `outcome[0]`/`outcome[1]`/`outcome[2]` indexing
  (`redis_v2.rs:252,256-257,290,320`) panics if `EVAL` ever returns an
  unexpected shape; `lua_bytes(...).unwrap_or_default()` (`:256`) would
  fabricate an empty "existing" value; `observe` maps unparsable `ver` to
  0 (`:225-230`), issuing a version-0 token for a present value, and
  `changed_outcome` does the same (`:165-176`).
- Recommendation: length/shape-check script replies and return
  `Backend` errors; never synthesize version 0 for present rows.

### B7-D09 (Low) — Lease expiry compares client clocks across a distributed backend

- Evidence: SQL/Redis/Turso deadlines use the *caller's*
  `now_unix_ms()` (`sqlite_v2.rs:349-350`, `postgres_v2.rs:332-333`,
  `redis_v2.rs:338-339` passes `now` into Lua, `turso_v2.rs:426-427`).
  A node with a fast clock can treat a live lease as expired and fence
  out its holder (fencing still increases monotonically, so a downstream
  that checks fencing is safe — but the contract never says it must).
  InMem is immune (local `Instant`, `v2.rs:568`).
- Recommendation: document clock-skew assumptions, or use server time
  (PG `clock_timestamp()`, Redis `TIME` inside Lua).

### B7-D10 (Low) — Duplicated backend implementations already drifting

- Evidence: each SQL backend carries two near-copies of every op
  (autocommit + Tx): `sqlite_v2.rs:90-416` vs `:484-809`;
  `postgres_v2.rs:84-399` vs `:448-776`; `turso_v2.rs:164-511` vs
  `:590-861`. Drift already visible: insert-retry bound 4 (autocommit
  `sqlite_v2.rs:198`, `postgres_v2.rs:189`) vs 3 (PG Tx
  `postgres_v2.rs:559`); fencing cast bare `as u64` (autocommit
  `sqlite_v2.rs:367`, `postgres_v2.rs:350`) vs `.max(0)` (Tx `:758`/`:725`)
  — feeds B7-D02. Legacy PG/SQLite duplication is acknowledged in-code
  (`postgres_storage.rs:95-96` FIXME; TODO at `:28`).
- Recommendation: extract shared SQL op helpers parameterized by executor;
  one retry/fencing policy source.

### B7-D11 (Low) — Forgeable tokens/leases; inconsistent token identity semantics

- Evidence: `Version::new(instance,key,counter)` (`v2.rs:166-168`) and
  `Lease::from_parts` (`v2.rs:349-351`) are public; docs disclaim them as
  a security boundary (`v2.rs:164-165`), but any holder can mint a
  matching-version token for SQL backends (instance `0`, interchangeable
  across databases — a coincidental `(key,counter)` in another DB
  applies). InMem's first fencing token is 0 (`v2.rs:572` `fetch_add`
  returns the old value) while SQL/Redis start at 1 — cross-backend
  fencing semantics differ for code treating 0 as "none". Legacy
  `ObservedVersion` has no instance binding at all (token from DB-A
  presented to DB-B compares only `(rowid,generation,bytes)`,
  `sqlite_storage.rs:339-364`); the eraser silently substitutes a unit
  token on downcast failure (`lib.rs:446-455`), which for `Absent` still
  triggers a conditional insert (safe) but for `Undecodable` downgrades
  to `Unsupported`.
- Recommendation: consider `#[doc(hidden)]`/crate-visible constructors
  for new tokens (breaking-change decision); align fencing start at 1;
  bind legacy tokens to an instance id.

### B7-D12 (Low) — Dead `sqlx` feature; Cloudflare feature silently no-ops off-target

- Evidence: feature `sqlx` (`Cargo.toml:38`) has no `cfg(feature="sqlx")`
  anywhere in `src/`; its weak forwards (`sqlx?/sqlite`, `sqlx?/postgres`)
  enable neither driver nor any backend module alone (all gates reference
  `sqlite-storage-*`/`postgres-storage-*`, `lib.rs:30-67`) — verified:
  `cargo check --features sqlx` succeeds while exposing no SQL backend.
  Similarly `cloudflare-sqlite-storage` (`Cargo.toml:31`) depends on
  `worker` only under `target_os="emscripten"` (`Cargo.toml:117-118`) and
  the module is gated identically (`lib.rs:17-20`): enabling it on
  wasm32-unknown-unknown (the usual Workers target) compiles cleanly and
  exposes nothing. README documents emscripten as the primary target
  (`README.md:24-30`), so this is intentional-but-silent.
- Recommendation: deprecate/remove `sqlx` alias or make it imply a
  driver; emit a compile-time visible signal (docs + feature unification
  note) for the Cloudflare target restriction.

### B7-D13 (Low) — No size limits on values or serializer input

- Evidence: V2 `put` accepts unbounded `Vec<u8>` (`v2.rs:293`); no
  maximum-value constant exists in the crate. Legacy serializers feed
  stored bytes straight to `serde_json::from_slice` / `serde_cbor` /
  `bincode::deserialize` (`serializer.rs:26-28,48-50,76-78`) — input is
  already materialized by the backend read, so the exposure is memory
  (huge/corrupt rows) rather than parser streaming; still unbounded.
  `serde_cbor 0.11` and `bincode 1.3` are old major lines
  (`Cargo.toml:110-111`); Turso/roaring are exact-pinned (`:112-115`,
  MSRV-driven comment).
- Recommendation: document/ enforce a per-backend max value size;
  plan serializer dependency upgrades.

### B7-D14 (Low) — Pool/timeout configuration is implicit and inconsistent

- Evidence: SQLite V2 opens with sqlx defaults (`sqlite_v2.rs:55`, 10
  conns, busy_timeout 5s is a sqlx default, never set in-crate); PG V2
  `open` takes no `max_connections` (`postgres_v2.rs:38`) unlike legacy
  PG (`postgres_storage.rs:61`); Redis V2 `open` creates a lazy deadpool
  with no connectivity check or timeouts (`redis_v2.rs:131-137`, comment
  admits first-use failure); Turso discards `busy_timeout` result
  (`turso_v2.rs:118` `let _ =`); no statement/inactivity timeouts
  anywhere. Busy-retry classification elsewhere relies on error-string
  matching (`sqlite_v2.rs:436-437`, `turso_v2.rs:49-52,583`) — fragile
  across dependency versions.
- Recommendation: expose pool/timeout options on V2 `open` APIs; classify
  busy/conflict by typed sqlx/turso errors where available.

### B7-D15 (Low) — `inmem_capabilities_are_honest` test fails on bare Wasm

- Evidence: `v2.rs:1190-1193` asserts `caps.leases == true`
  unconditionally, while the lease policy disables leases on
  wasm32-unknown-unknown (`inmem_lease_policy.rs:3-5`, `v2.rs:604-605`)
  and README advertises that target (`README.md:15-19`). The test would
  fail under `cargo test` for that target (CI's emscripten workflow runs
  it only where leases exist).
- Recommendation: gate the assertion on `IN_MEM_LEASES`.

### Soundness positives (verified)

- No SQL injection surface: all queries are fixed strings with bound
  parameters; the only dynamic DDL is the legacy SQLite generation
  triggers built from a literal array via `AssertSqlSafe`
  (`sqlite_storage.rs:95-120`, audited comment `:100-101`). Redis keys go
  through the protocol as bulk strings; Lua scripts are constants.
- CAS cores are single statements/scripts on every backend (see table);
  SHARED-state races in `insert_if_absent` read-backs are handled with
  bounded retries (4/3) ending in `VersionConflict`, consistent with the
  documented "exhausted internal retries" error case.
- Legacy SQLite recovery is genuinely atomic (conditional UPDATE binding
  rowid+generation+bytes, `sqlite_storage.rs:351-364`) and well tested
  under 2-writer barrier races.
- Cloudflare revision handling avoids f64 rounding exactly (text bind,
  `cloudflare_sqlite_v2.rs:151-155`) with an exhaustive policy test
  (`cloudflare_sqlite_cas_policy.rs:23-41`).

## Test coverage

52 `#[test]`/`#[tokio::test]` in-crate. Per file: `v2.rs` 18,
`sqlite_storage.rs` 10, `turso_v2.rs` 8, `sqlite_v2.rs` 6,
`in_mem_storage.rs` 3, `postgres_v2.rs` 2, `redis_v2.rs` 1,
`redis_storage.rs` 1, `lib.rs` 1, `sqlite_path_policy.rs` 1,
`cloudflare_sqlite_cas_policy.rs` 1, and **zero** in `postgres_storage.rs`,
`serializer.rs`, `trace_storage.rs`, `cloudflare_sqlite_v2.rs`,
`inmem_lease_policy.rs`.

- **No shared conformance harness.** Each backend re-implements scenario
  tests by hand and coverage drifts: InMem covers ABA, foreign tokens,
  lease expiry/zero-TTL, tx conflicts; SQLite V2 omits lease-expiry
  timing and foreign-token tests; Turso omits `remove_if_version`,
  foreign-token and scope-isolation tests; PG V2 (2 tests) omits
  renew/fencing-staleness, expiry, and tx-CAS; Redis V2 is one ignored
  mega-test. A single trait-level suite instantiated per backend would
  have caught B7-D02/D10 drift.
- **Service-gated, not testcontainers.** PG/Redis tests are
  `#[cfg_attr(not(CI_POSTGRES/CI_REDIS), ignore)]`
  (`postgres_v2.rs:794,815`, `redis_v2.rs:419`, `redis_storage.rs:188`)
  with env-URL overrides and hardcoded fallbacks
  (`postgres_v2.rs:787-791` localhost DB `test_postgres_json`;
  `redis_v2.rs:409-412` `127.0.0.1:7779/15`). CI sets both cfgs via
  `RUSTFLAGS` (`.github/workflows/ci.yml:19`), installs redis on
  7777–7779 and creates PG databases (ci.yml “Setup redis”/“Create
  PostgreSQL databases”), then runs a dedicated “Native Storage V2
  conformance” step (`-p teloxide-storage --features full,turso-storage
  v2`). Locally these tests are ignored by default — PG/Redis were not
  exercised in this audit.
- SQLite/Turso tests use `std::env::temp_dir()` paths
  (`sqlite_v2.rs:820-828`, `turso_v2.rs:872-880`, `sqlite_storage.rs:473-481`);
  SQLite tests remove only the main file (`sqlite_v2.rs:843` etc.) —
  `-wal`/`-shm` sidecars can be left behind (Turso cleans its sidecars,
  `turso_v2.rs:882-887`). Bench scratch correctly uses `target/`
  (`benches/v2_ops.rs:28-33`) but also leaves `-wal` undeleted.
- Legacy SQLite recovery tests are the strongest in the crate: barrier
  races (miss + decode), competitor-repair, identical-bytes recreate,
  stale-generation negative control, trigger repair, generation overflow
  (`sqlite_storage.rs:492-881`). InMem legacy has Drop-probe tests proving
  user `Drop` runs outside the lock (`in_mem_storage.rs:162-209`).
- Cloudflare V2 backend has no executable tests in-crate (emscripten-gated
  module); only the pure admission policy is tested natively. CI's
  experimental Cloudflare workflow runs `v2::tests` (InMem) on the
  emscripten target. Whether `DurableObjectSqliteStorage` itself is ever
  compiled+run in CI is an open question below.
- Bench (`benches/v2_ops.rs`): InMem/SQLite/Turso put+get and
  observe+CAS only; no leases, transactions, PG/Redis/Cloudflare;
  InMem CAS `Applied` checked only via `debug_assert!` (`:55`).
- My run: 40/40 lib tests passed with
  `sqlite-storage-rustls,dialogue,atomic-dialogue-storage,cbor-serializer,bincode-serializer`
  (excludes PG 2, Redis 2, Turso 8 — not run).

## Open questions

1. **PG tx-drop (B7-D01)**: SQLite reproduction is conclusive; PG uses the
   identical raw-`BEGIN` pattern but was not reproduced (no local PG).
   Confirm sqlx 0.9.1 PG pool-return behavior (ping inside an open
   transaction succeeds?) before rating PG half of D01 High.
2. **Turso `Connection::clone` concurrency**: `TursoTx` ops clone one
   connection with no mutex (unlike SQLite/PG Tx). Is concurrent use of a
   cloned Turso connection internally serialized by the SDK, and does
   dropping `TursoTx` reliably roll back when op futures still hold
   clones? No test covers concurrent Tx ops — only sequential ones
   (`turso_v2.rs:1001-1036`).
3. **Cloudflare CI reality check**: does any CI job compile *and run*
   `DurableObjectSqliteStorage` (vs. only the cas policy + InMem tests)?
   The module cannot be built for native targets, so its `query()` cursor
   handling (`cloudflare_sqlite_v2.rs:82-103`) has no executable evidence
   in this crate.
4. **Lease clock authority**: is client-clock expiry an accepted design
   (relying on fencing checks downstream), or should backends use server
   time? Contract (`v2.rs:368-395`) is silent on skew and on whether
   consumers must check fencing tokens.
5. **Transaction isolation intent**: are the four different tx semantics
   (immediate-lock / read-committed / MVCC-doom / optimistic-global) an
   intentional “backend-defined” contract, or should `TransactionalStorage`
   specify a minimum (e.g. statement-level CAS atomicity only)?
6. **`file:` paths**: was URI support ever intended (legacy comment
   `sqlite_storage.rs:60`), or should the `FilePrefix` branch be removed
   and `file:` rejected? Any downstream depending on the literal-filename
   behavior?
7. **Tombstone GC**: is there an operational plan (manual SQL, vacuum
   schedule) for unbounded tombstone/generation growth in long-lived
   bots, or is retention accepted as-is?
8. **Cross-instance legacy tokens**: is presenting an `ObservedVersion`
   from one `SqliteStorage` instance to another (same DB file, different
   pool) a supported pattern the eraser must preserve, or misuse? The
   trait docs (`lib.rs:198-220`) don't say.
9. **Value-size limits**: is unbounded value size a deliberate contract
   (callers bound their own dialogues), and should `put` document the
   backend's practical limits (SQLite/PG row size, Redis bulk string)?
