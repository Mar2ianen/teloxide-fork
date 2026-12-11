# Storage V2 — design proposal

Status: proposal for maintainer review. No code in this document is merged;
sequencing below is the order of future draft PRs against `next`.

## Inventory (2026-12-11)

| Piece | State |
|---|---|
| Dialogue `Storage`/`AtomicStorage`, InMem/SQLite/Postgres/Redis/Trace backends | in `crates/teloxide/src/dispatching/dialogue/storage*`, KV `ChatId -> opaque bytes`, `Serializer` abstraction |
| #190 atomic dialogue init | merged |
| #504/#505 cross-backend dialogue contract + reference model tests | merged |
| #582 storage driver isolation vs legacy `sqlx` feature | merged |
| #527 SQLite generation triggers + staged `enter()` recovery (integrates #512 head; teloxide_dialogue_generations, tombstones, ABA fencing) | draft, exact-head CI green at time of writing, formal boundary BLOCKED (see Verification) |
| #512 staged observe/recover for `enter()` | superseded by #527 (delta is only the SQLite generation mechanism) |
| #457 TraceStorage lazy logging | draft, CI green, verified locally |
| #471 InMem per-entry locks | draft, rebased on `next`, local lib tests pass |
| #472 Postgres borrow lookup | draft, rebased, compiles, lib tests pass |
| #473 Redis single-`DEL` deletion | draft, rebased, fake-RESP test passes |

Consumers today: the `teloxide` dialogue module is the only in-repo user.
`teloxide-statistics` is 100% pure computation (no storage trait, no I/O).
`teloxide-antispam` is stateless pure scoring (no persistence; models are
caller-loaded JSON). NedoBot uses none of the dialogue backends; its state is
PostgreSQL tables plus one shared SQLite reputation file, with per-domain
claim/lease/fence SQL repeated in each feature module.

## Why a V2, and why a separate crate

The current `Storage<D>` contract is deliberately narrow ("used only to store
dialogue states, it can't be used as a generic database"). Consumers now need,
independent of the dialogue facade:

- scoped keys/namespaces (multi-tenant by chat/instance/consumer),
- typed and raw value access,
- versioned compare-and-swap with ABA protection (version tokens that
  distinguish delete→recreate),
- atomic conditional transitions (insert-if-absent, replace-if-version),
- leases with fencing tokens (job claims),
- transactions and batch/range operations where the backend truly supports them.

None of that fits the existing trait without breaking it, and
statistics/antispam must not depend on the full `teloxide` facade just to
persist state. Proposal: extract `teloxide-storage` as a fourth workspace
crate in this repo (own release cycle like the other crates), depending only
on `teloxide-core` types where unavoidable — ideally on nothing but `std`
plus optional backend drivers, with `ChatId` adaptation living in `teloxide`.

### Crate boundary

- `teloxide-storage` owns: key/scope types, core KV/versioned/transactional/
  lease traits, typed errors, backend implementations (InMem, SQLite,
  Postgres, Redis, Turso), serializer trait, capability reporting.
- `teloxide` keeps the dialogue facade (`Storage`, `AtomicStorage`,
  `Dialogue`, `enter`) as a thin adapter over `teloxide-storage`, preserving
  every public path (`teloxide::dispatching::dialogue::*` re-exports),
  persisted formats (`teloxide_dialogues` tables, serializers) and feature
  names. Existing backends move with their tests; the move itself is
  mechanical and must not change formats.
- `teloxide-core` stays storage-free (no dependency direction changes:
  `teloxide-storage` must not be depended on by core).

Feature graph migration: the delicate lattice (legacy both-driver `sqlx`
alias vs single-driver `sqlite-storage-*`/`postgres-storage-*` with weak
forwards, mutually exclusive nativetls/rustls variants) moves into
`teloxide-storage`; `teloxide` storage features become forwards to it.
This must be validated with the existing downstream/feature-matrix CI, not
assumed. sqlx 0.9 is the baseline (see the dependency-refresh draft PR);
`sqlx-turso`/Toasty are explicitly not adopted, RocksDB is reference only.

## Contract sketch (thin, subject-scoped — no ORM, no SQL executor)

Backends expose capabilities; unsupported operations return a typed
`Unsupported` error. Nothing is emulated. Indicative surface:

```rust
pub struct Scope<'a>(&'a str);          // validated namespace, e.g. "dialogue", "stats:v1"
pub struct ScopedKey<'a> { scope: Scope<'a>, key: &'a str }

pub enum Version { /* opaque, backend-defined; comparable within a key */ }

pub enum StorageError {
    NotFound, VersionConflict, LeaseLost, Unsupported,
    Backend(BackendError),              // typed kind + source, never payloads
}

trait KvStorage {                       // raw bytes
    async fn get(&self, key: ScopedKey) -> Result<Option<Vec<u8>>>;
    async fn put(&self, key: ScopedKey, value: Vec<u8>) -> Result<()>;
    async fn remove(&self, key: ScopedKey) -> Result<()>;
}

trait VersionedStorage {                // CAS / ABA-safe conditional writes
    async fn observe(&self, key) -> Result<Observed>;          // Present(v,ver) | Absent(ver) | present-but-undecodable at typed layer
    async fn insert_if_absent(&self, key, value) -> Result<InsertOutcome>;
    async fn replace_if_version(&self, key, expected: Version, value) -> Result<ReplaceOutcome>;
}

trait TransactionalStorage {            // only where backend truly transacts
    async fn transaction(&self, f: impl FnOnce(&mut Tx) -> Fut) -> Result<()>;
}

trait LeaseStorage {                    // job claims
    async fn acquire(&self, key, ttl) -> Result<Option<Lease>>; // Lease { fencing: u64, expires }
    async fn renew(&self, lease) -> Result<bool>;
    async fn release(&self, lease) -> Result<bool>;              // CAS on fencing token
}
```

Typed access is a thin layer (`TypedStorage<D>` over `Serializer<D>`, reusing
the existing serializer trait), not a schema/ORM system. Batch/range are
capability-gated (`PrefixScan`, `BatchWrite` in one transaction), not part of
the base trait. Cancellation contract, stated honestly: dropping a future
mid-operation yields an *unknown* outcome; conditional operations are
retry-safe with the same version token (converges to `Existing`), blind
retries are forbidden — the #527 `enter()` resolution is the reference model
for this policy at the dialogue layer.

Backend capability honesty (must be proven per backend by tests, not claimed):

| Backend | KV | CAS/ABA | Tx | Leases | Notes |
|---|---|---|---|---|---|
| InMem (std) | yes | yes (entry locks, #471) | n/a (single-process mutex semantics documented) | yes (in-process) | not durable |
| SQLite (sqlx) | yes | yes (generation triggers, #527) | BEGIN IMMEDIATE | yes (single writer) | file format unchanged |
| PostgreSQL (sqlx) | yes | yes (version column + conditional UPDATE) | yes | yes (`FOR UPDATE SKIP LOCKED` reference shape) | |
| Redis (deadpool-redis) | yes | insert-if-absent (SET NX); versioned replace via WATCH/Lua — prove or mark unsupported | not multi-key atomic | via expiring keys + fencing counter — prove or mark unsupported | |
| Turso (native SDK) | yes | yes (conditional UPDATE in tx) | yes (see Turso section) | per chosen concurrency mode | see below |

## Turso backend

Pin: `turso = "=0.8.4"` (latest stable at assessment; MIT). API facts verified
against the 0.8.4 sources and a runtime probe (2026-12-11):

- No `Database::open`: `Builder::new_local(path).build().await` →
  `Database` (Clone, cheap, shareable); `db.connect()` is sync-cheap and
  yields independent connections. Use `default-features = false`
  (default `mimalloc` installs a global allocator; `fts` pulls Tantivy).
- DI shape: clone `Database` into components; per-operation `connect()`;
  **never** a global `Mutex<Connection>`. Note `Connection::clone()` shares
  the same underlying connection — independent transactions need separate
  `connect()` calls, not clones.
- WAL mode (default): single writer. A second `BEGIN IMMEDIATE` fails with
  typed `Error::Busy("database is locked")`; `busy_timeout()` opts into
  SQLite-style phased sleeps.
- MVCC mode (`PRAGMA journal_mode='mvcc'`, opt-in per database): snapshot
  isolation, eager write-write conflicts at write time, auto-rollback of the
  loser. The conflict surfaces as **untyped** `Error("Write-write conflict")`
  (string match required; pin regression-tests the exact behaviour).
  Isolation is snapshot, not serializable — multi-row invariants still need
  `BEGIN IMMEDIATE` reasoning or retries.
- Dropping a `Transaction` without `finish()` leaves a dangling rollback
  intent that surfaces as an error on the **next operation of that same
  connection** (verified in probe). Per-operation `connect()` contains the
  blast radius; the backend must always `finish()` transactions explicitly.
- Multiprocess: default mode rejects a second process on the same file;
  experimental multiprocess WAL exists but is mutually exclusive with MVCC.
  Decision (single-process MVCC vs multiprocess WAL vs WAL+busy_timeout) is
  deferred to prototype evidence under realistic concurrency, not preference.
- Sidecars are part of the database (`-wal`, `.db-log`): backups must
  checkpoint first or copy sidecars together. `PRAGMA synchronous` must be
  set explicitly (FULL for durability-critical writes).
- Cancellation: the binding exposes no `interrupt()`; dropping futures has
  under-specified semantics — prototype must pin drop-mid-execute behaviour
  before the backend claims cancellation safety.
- Dialect: SQLite-compatible SQL incl. upsert (`ON CONFLICT`), triggers see
  decoded rows; vectors are BLOBs with SQL-side `vector32`/`vector_distance_*`
  functions (no Rust `Value::Vector`); FTS is not FTS5.

Turso is the intended production backend for the NedoBot analytics workload
(NedoBot #196) and must pass the same contract/conformance suite as the SQLx
backends against the **real** engine — SQLite/mock results do not substitute.

## Statistics / Antispam consumption (contracts only; implementations follow)

`teloxide-statistics` keeps its pure API byte-for-byte (exact-day
`retention_table`, sentiment, reputation heads). A new optional `storage`
feature adds stateful projections over `teloxide-storage`: idempotent event
ingestion with dedup keys, author-day activity with consumer-supplied
day-boundary/cutoff/completeness (the 05:00 Moscow rule stays consumer
policy, passed in as data), reaction event-vs-snapshot duality preserved,
and cumulative new-author returns per NedoBot #195 semantics (distinct
authors active in `[D0+1, D0+N]`, ratio-of-sums, mature cohorts only) as a
pure function plus storage-backed cohort queries. Tension to resolve in
review: #195 assigns cumulative returns to the NedoBot analytics layer; the
maintainer direction for this program puts the universal algorithm in
statistics. Exact-day function remains unchanged either way.

`teloxide-antispam` keeps pure scoring/EWMA-free classifiers unchanged. A
new optional `storage` feature persists: scoped reputation state
(per-instance/per-chat keys, versioned by model/head versions already
carried in score contexts), bounded detector windows (recent-message
fingerprints with TTL), and conditional updates (CAS on version) with
fail-closed recovery (unknown/version-mismatch ⇒ no state, never invented
state). No sanctions or community policy cross into either library; no
dependency cycles (both depend on `teloxide-storage`, never on each other's
stateful layers).

## Verification plan

- Extend the merged cross-backend contract/reference-model suite (#504/#505)
  to every V2 operation; differential tests vs an independent reference
  model per backend, real DB engines in CI (SQLite/Postgres/Redis/Turso).
- ABA, stale-write, scope-isolation, crash/reopen, rollback, replay,
  concurrent-claim and cancellation sequences as deterministic tests;
  property/metamorphic + fuzz where the existing harnesses fit.
- Lean: the pure fencing predicates (version-token match, lease
  expiry/fencing monotonicity, env-behaviour classifier already pinned by
  truth-table test in #527) are the candidate obligation domain. Existing
  formal infrastructure covers UTF-16/actor/message domains only; a dialogue
  domain needs approved obligations per `docs/development/verification.md`
  and is **BLOCKED** on maintainer decision — no proof is claimed by this
  proposal. SQLx/Redis/Turso engines are explicitly trust boundaries.
- Downstream fixtures: extend `tests/downstream/` with a crate exercising
  the V2 surface through public entry points only (incl. legacy dialogue
  paths), validated by the downstream-compat workflow.
- Benchmarks for any perf claim from pinned baselines (existing harnesses);
  no invented measurements.

## Sequencing (small draft PRs into `next`, no merges without maintainer)

1. Land #527 (formal disposition pending), #457, #471, #472, #473.
2. Dependency refresh (sqlx 0.9 line) — separate draft PR, MSRV justification.
3. Extract `teloxide-storage` crate mechanically (move code, keep formats and
   re-exports), then additive V2 traits per backend behind capabilities.
4. Turso backend + conformance suite; concurrency-mode decision from evidence.
5. Statistics `storage` feature; antispam `storage` feature (separate repos/PRs).
6. NedoBot adoption is a later, separately gated step (fixtures + plan in
   NedoBot #196; production cutover is not automatic).
