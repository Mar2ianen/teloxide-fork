# HUNT — Storage V2 cross-backend conformance (semantic divergences)

- **Worktree / HEAD:** `teloxide-audit-wt` @ `d00ee292` (read-only hunt; no `src/` edits)
- **Surface:** `crates/teloxide-storage/src/v2.rs` traits `KvStorage` / `VersionedStorage` /
  `LeaseStorage` / `TransactionalStorage` vs InMem (`v2.rs`), SQLite (`sqlite_v2.rs`),
  PostgreSQL (`postgres_v2.rs`), Redis (`redis_v2.rs`), Turso (`turso_v2.rs`).
  Cloudflare SQLite (`cloudflare_sqlite_v2.rs`) is outside the tasked surface
  (Kv+Versioned only, no leases/tx by its own docs at `cloudflare_sqlite_v2.rs:52-55`).
- **Method:** line-by-line diff of every conditional/lease/tx path across the five
  backends + empirical probe binary in scratch (`target/tmp/hunt-storage-conformance/`,
  path-deps on the crate, features `sqlite-storage-rustls,turso-storage,redis-storage`)
  exercising InMem/SQLite/Turso-WAL live. **No Redis/PostgreSQL server exists in this
  environment** (`redis-server`/`postgres` not found), so Redis/PG rows are
  *code-confirmed predictions*, marked as such.
- **Baseline tests:** `TMPDIR=…/target/tmp cargo test -p teloxide-storage --lib
  --features sqlite-storage-rustls,turso-storage,redis-storage,postgres-storage-rustls`
  → **45 passed, 0 failed, 3 ignored** (Redis/PG contract tests) in 0.27 s.

Path prefixes below: `v2.rs` = `crates/teloxide-storage/src/v2.rs`, etc.

## Capabilities matrix (as reported)

| Backend | versioned_cas | leases | transactions | Evidence |
|---|---|---|---|---|
| InMem | true | true (native; false on bare wasm) | true | `v2.rs:833`, `v2.rs:776-777` |
| SQLite | true | true | true | `sqlite_v2.rs:94` |
| PostgreSQL | true | true | true | `postgres_v2.rs:86` |
| Turso | true | true | true | `turso_v2.rs:179` |
| Redis | true | true | **false** | `redis_v2.rs:211`; no `TransactionalStorage` impl exists in `redis_v2.rs` |

## Summary table

| # | Operation / boundary | Backend A behavior | Backend B behavior | file:line (A vs B) |
|---|---|---|---|---|
| D1 | `release()` twice on same lease | InMem: 2nd/3rd = `false` | SQLite/Turso: `true` repeatedly (emp.); Redis/PG same pattern (code) | `v2.rs:761-768` vs `sqlite_v2.rs:406-416`, `turso_v2.rs:512-523`, `redis_v2.rs:86-93`, `postgres_v2.rs:387-397` |
| D2 | First fencing token of a fresh key | InMem: `0` | SQLite/Turso/PG/Redis: `1` | `v2.rs:744`+`813` vs `sqlite_v2.rs:354-355`, `turso_v2.rs:447-448`, `postgres_v2.rs:335-336`, `redis_v2.rs:71` |
| D3 | `release()` of forged fencing-0 lease, key never leased | Redis: `true` (+ creates lease hash) | InMem/SQLite/Turso: `false` (emp. for the three) | `redis_v2.rs:87-90` vs `v2.rs:762`, `sqlite_v2.rs:407-408` |
| D4 | Sub-ms TTL (e.g. 500 µs) immediate `renew()` | InMem: `true` | SQLite/Turso: `false` (emp. 5/5); PG/Redis same ms helpers (code) | `v2.rs:740-755` vs `v2.rs:66-72` + `sqlite_v2.rs:387`, `turso_v2.rs:488`, `redis_v2.rs:79`, `postgres_v2.rs:368` |
| D5 | Absurd TTL (`Duration::from_secs(10^16)`) `acquire()` | InMem: `Ok(Some)` | SQLite/Turso: `Err(Unsupported)` (emp.); PG/Redis same helper (code) | `v2.rs:228-232,953` vs `v2.rs:66-72` + `sqlite_v2.rs:350`, `turso_v2.rs:439`, `redis_v2.rs:391`, `postgres_v2.rs:331` |
| D6 | Tx `acquire()` → rollback → autocommit `acquire()`: fencing reuse; stale rolled-back lease `renew()` | SQLite/Turso: fencing **reused**, stale lease renews new holder (`true`) (emp.) | InMem: fencing strictly increases, stale renew `false` (emp.) | `sqlite_v2.rs:783-788` (in-tx) + `turso_v2.rs:891-897` vs `v2.rs:1217,1227` (global counter outside snapshot) |
| D7 | Tx commit after *unrelated/disjoint* external write; empty-tx commit | InMem: `Err(VersionConflict)` both cases (emp.) | PG/Turso-MVCC: commit succeeds (disjoint) (code/test); SQLite/Turso-WAL: external write blocks instead (emp.) | `v2.rs:1044-1049` vs `postgres_v2.rs:426` (plain BEGIN), `turso_v2.rs:567` |
| D8 | Tx visibility of external commits made after `begin()` | InMem/Turso-MVCC: snapshot (sees begin-time state) | PG: latest committed per statement (READ COMMITTED); SQLite/Turso-WAL: external writer cannot commit meanwhile (emp. timeout) | `v2.rs:1025-1029` vs `postgres_v2.rs:421-427`, `sqlite_v2.rs:450`, `turso_v2.rs:567` |
| D9 | Second concurrent `begin()` | InMem/PG/Turso-MVCC: returns immediately | SQLite `BEGIN IMMEDIATE` / Turso-WAL: blocks >800 ms while first tx open (emp.; existing test `sqlite_v2.rs:955-974`) | `v2.rs:1019-1032` vs `sqlite_v2.rs:443-464`, `turso_v2.rs:566-590` |
| D10 | `replace_if_version` inside tx after external change to same key | InMem: `Applied` on snapshot, then commit `Err(VersionConflict)`; Turso-MVCC: statement `Err(Backend)` (doomed); PG: `Changed` + commit `Ok` (predicted) | SQLite/Turso-WAL: external change cannot land first; `Applied` + commit `Ok` | `v2.rs:1540-1552` (test), `turso_v2.rs:1124-1135` (test) vs `postgres_v2.rs:426`, `sqlite_v2.rs:450` |
| D11 | Token from instance/DB-A used on DB-B (same key+counter) | InMem: `Changed` (never applies) | SQLite: `Applied` on a *different DB file* (emp.); Redis/PG/Turso code-identical (instance `0`) | `v2.rs:355-359,1362-1374` vs `sqlite_v2.rs:255-256` (+`:175`), `redis_v2.rs:180-182,318`, `postgres_v2.rs:236-237`, `turso_v2.rs:361-362` |
| D12 | `Changed.current` / `Existing` read-back atomicity | InMem (single lock) / Redis (single Lua script): atomic with the attempt | SQLite/PG/Turso autocommit: separate `SELECT` after failed `UPDATE` (pool may hop connections) — race window | `v2.rs:683-707`, `redis_v2.rs:47-55` vs `sqlite_v2.rs:257-288`, `postgres_v2.rs:238-269`, `turso_v2.rs:361-378` |
| D13 | `insert_if_absent` retry exhaustion | InMem/Redis: atomic, never exhausts | SQL family: `Err(VersionConflict)` after bounded retries (PG **Tx** only 3 tries vs 4 elsewhere) — race-only | `postgres_v2.rs:590` vs `postgres_v2.rs:187`, `sqlite_v2.rs:198`, `turso_v2.rs:298` |
| D14 | `TransactionalStorage` availability | Redis: not implemented, `transactions:false` | all others implemented | `redis_v2.rs:211` vs trait allowance `v2.rs:22-25` |
| D15 | Oversize values (≳512 MB–1 GB) | InMem: bounded only by RAM | Redis (proto-max-bulk-len) / PG / SQLite / Turso: engine limit → `Err(Backend)` at differing thresholds (code-only; not probed at GB scale) | no size check in any `put` (`v2.rs:845`, `sqlite_v2.rs:113`, `redis_v2.rs:224`, …) |
| D16 | Out-of-band corrupted rows (non-BLOB value; value-without-version) | Turso: `Err(Backend/ConversionFailure)`; Redis `observe`: `Err(malformed)` | InMem cannot represent; SQLite/PG rely on column affinity/schema | `turso_v2.rs:148-159,198-204`, `redis_v2.rs:263-272` (corruption-path only) |

## Details (trait quote → predicted observable test)

### D1 — Double `release()` returns `true` forever on SQL family + Redis — *Medium sev, High conf (empirical SQLite/Turso; code Redis/PG)*

Trait (`v2.rs:563-564`): *"Releases iff the fencing token is still ours. Returns `true`
even if the lease already expired, as long as nobody else fenced it out."*

InMem `mem_release` (`v2.rs:761-768`) **removes** the lease row, so a second release
finds nothing → `false`. SQLite/PG/Turso `release` only `SET deadline_unix_ms = 0
WHERE fencing = ?` (`sqlite_v2.rs:407-408`, `postgres_v2.rs:388-389`,
`turso_v2.rs:514-515`) and Redis `HSET deadline 0` (`redis_v2.rs:89`) — the fencing
field persists until the next acquisition, so every repeat release still matches
and returns `true`.

Predicted test (already probed): `l=acquire(k); release(l)==true; release(l); release(l)`
→ InMem `[true,false,false]`, SQLite/Turso `[true,true,true]`. Also note the
converse case *does* conform everywhere: release of an expired-but-not-reacquired
lease is `true` on all five (no deadline check in any release path).

### D2 — First fencing token: InMem `0`, everyone else `1` — *Low sev, High conf (empirical ×3, code Redis/PG)*

Trait (`v2.rs:529-530`) promises only *strictly larger on every successful
acquisition*, no start value. InMem draws from a global `AtomicU64` starting at 0
(`v2.rs:744,813`) → first-ever lease (any key) has fencing `0` (probed: `first=0`).
SQL family inserts fencing `1` (`sqlite_v2.rs:355`, `postgres_v2.rs:336`,
`turso_v2.rs:448`); Redis computes `(stored or 0)+1` (`redis_v2.rs:71`) (probed
SQLite/Turso: `first=1`). A conformance assertion `fencing_token() >= 1` fails on
InMem only. (InMem fencing is also *global* across keys vs *per-key* elsewhere —
unobservable except via D6's rollback skip.)

### D3 — Forged fencing-0 lease releases a never-acquired Redis key — *Low sev, High conf (code; other backends empirical `false`)*

`Lease::from_parts` is public (`v2.rs:521`). Redis `LUA_RELEASE` defaults a missing
hash's fencing to `'0'` (`redis_v2.rs:87`) and matches ARGV `0` → returns `1` and
creates `{deadline: 0}` (`redis_v2.rs:88-90`). InMem/SQLite/Turso/PG require an
existing row/entry with that fencing (`v2.rs:762`, `sqlite_v2.rs:407-408`):
probed `false` on all three local backends. Predicted: `release(Lease::from_parts(k,0,now))`
on a fresh key → Redis `true`, others `false`. (Redis `renew` with forged 0 does
*not* diverge: stored deadline defaults to `0`, fails `deadline > now`,
`redis_v2.rs:79`.)

### D4 — Sub-millisecond TTLs are truncated to "already expired" on SQL family + Redis — *Medium sev, High conf (empirical SQLite/Turso; code PG/Redis)*

Trait (`v2.rs:558-559`): renew extends *"iff it is still ours (same fencing token,
not expired)"*; zero TTL is the documented already-expired case (`v2.rs:549-550`) —
but a 500 µs TTL is not zero. SQL-family/Redis deadlines go through
`deadline_unix_ms` (`v2.rs:67`: `ttl.as_millis()` truncates; `now_unix_ms()` at
`v2.rs:47-51` truncates "now" to ms), then compare in ms (`sqlite_v2.rs:387`,
`postgres_v2.rs:368`, `turso_v2.rs:488`, `redis_v2.rs:79`): a 500 µs TTL stores
deadline `floor(now_ms)+0`, so immediate renew already sees `deadline > now == false`.
InMem keeps a full `Instant` deadline (`v2.rs:745,753-754`).

Predicted test (probed, 5 fresh keys each): `l=acquire(k,500µs); renew(l,5s)` →
InMem `[true×5]`, SQLite/Turso `[false×5]`. Note `Lease::expires_at()` still
reports the full-precision `Instant` on SQL backends (`checked_instant_deadline`,
`v2.rs:84-92`) while the *stored* deadline is already past — the two disagree
within the same backend.

### D5 — Absurd TTL acceptance window differs (InMem-only validation is `Instant`-range) — *Low sev, High conf (empirical ×3; code PG/Redis)*

Shared helper `deadline_unix_ms` rejects TTLs whose millisecond count (plus now)
overflows `i64` (`v2.rs:66-72`), applied before any write on SQLite/PG/Redis/Turso
acquire *and* renew. InMem instead validates only `Instant::checked_add`
(`validate_instant_ttl`, `v2.rs:228-232`, called at `v2.rs:953,971`).
Probed with `Duration::from_secs(10^16)` (~317M years; `as_millis` > `i64::MAX`):
InMem `Ok(Some(lease))`, SQLite/Turso `Err(Unsupported("lease ttl out of
representable range"))`. Predicted identical for PG/Redis (same helper,
`postgres_v2.rs:331`, `redis_v2.rs:391`). Renew inherits the same split.

### D6 — Tx rollback **reissues the same fencing token** on SQL family; the rolled-back lease then fences *for* the stale holder — *High sev, High conf (empirical SQLite/Turso; code PG)*

Trait (`v2.rs:529-530`): *"every successful acquisition of this key (including after
expiry) yields a strictly larger value"*; renew/release key on fencing equality
(`v2.rs:558-564`). A lease acquired inside a transaction is a returned
`Some(Lease)` — a successful acquisition from the caller's viewpoint. On
SQLite/PG/Turso the in-tx acquire writes the lease row inside the native tx
(`sqlite_v2.rs:783-788`, `postgres_v2.rs:748-753`, `turso_v2.rs:891-897`), so
rollback erases it and the next autocommit acquire reissues the **identical**
fencing token. InMem draws fencing from the instance-global atomic *outside* the
snapshot (`v2.rs:1217,1227`; rollback at `v2.rs:1054-1059` never touches it), so
tokens are never reissued.

Probed: `tx.acquire → fencing f1; tx.rollback(); acquire → f2; renew(stale_tx_lease)`
→ SQLite/Turso `f1=1, f2=1, equal=true, stale_renew=true`; InMem `f1=6→f2=7,
stale_renew=false`. Consequence beyond the `renew` result: on SQL backends the
escaped pre-rollback lease handle is indistinguishable from the new holder's
(same fencing) — it can also `release()` the new holder's lease. PG predicted
identical (same upsert inside `sqlx::Transaction`, `postgres_v2.rs:748-765`).

### D7 — InMem tx commit conflicts on *any* intervening mutation (incl. disjoint keys and empty txs) — *Medium sev, High conf (empirical ×3; PG/MVCC code+test)*

InMem commit validates a single global `generation` counter (`v2.rs:1044-1049`)
bumped by *every* successful mutation (`put` `v2.rs:850`, conditional ops,
acquire/renew/release `v2.rs:957,975,988`, …) and bumps it again on commit even
for a no-op tx (`v2.rs:1049`). Probed: (a) `tx.put(k1); storage.put(k2 disjoint);
tx.commit()` → InMem `Err(VersionConflict)`; (b) two txs begun together, first
(empty) commits `Ok`, second `put+commit` → `Err(VersionConflict)` — an empty
commit poisons siblings. PG (plain BEGIN, `postgres_v2.rs:426`) and Turso-MVCC
(`BEGIN CONCURRENT`, `turso_v2.rs:567`) have no such global check: disjoint
writes commit fine. SQLite/Turso-WAL instead block the external write (probed:
external `put` timed out >700 ms while tx open).

### D8 — Tx read visibility after external commits — *Medium sev, High conf (empirical SQLite/Turso-WAL/InMem; PG code)*

`Transaction` doc (`v2.rs:571-576`): *"Operations inside the transaction use the
same Kv/Versioned/Lease contracts as the autocommit ones"* — but isolation is
backend-defined in practice. InMem reads its begin-time snapshot
(`v2.rs:1025-1029`); Turso-MVCC reads its snapshot (`turso_v2.rs:12`). PG uses a
plain `pool.begin()` with no isolation options anywhere in the crate (grep:
no `BeginOptions`/isolation setting in `src/`) → READ COMMITTED: each statement
sees newly committed data. SQLite `BEGIN IMMEDIATE` (`sqlite_v2.rs:450`) and
Turso-WAL `BEGIN IMMEDIATE` (`turso_v2.rs:567`) hold the single-writer lock, so
the external commit cannot happen mid-tx at all (probed TIMEOUT >700 ms).
Predicted test: `put(k,v1); tx=begin; put(k,v2); tx.get(k)` → InMem `v1`,
PG `v2`, Turso-MVCC `v1`, SQLite/Turso-WAL external put blocks/errors.

### D9 — Concurrent second `begin()` — *Medium sev, High conf (empirical + in-tree test)*

InMem `begin` just clones the snapshot (`v2.rs:1019-1032`) — instant. PG plain
BEGIN takes no lock (`postgres_v2.rs:426`) — instant. Turso-MVCC
`BEGIN CONCURRENT` (`turso_v2.rs:567`) — instant (in-tree test begins two MVCC
txs concurrently, `turso_v2.rs:1124-1125`). SQLite `BEGIN IMMEDIATE`
(`sqlite_v2.rs:450`, 5-attempt retry loop `sqlite_v2.rs:449-463`) blocks until
the first tx finishes — in-tree test asserts non-completion within 80 ms
(`sqlite_v2.rs:955-974`); probed `TIMEOUT>800ms` for both SQLite and Turso-WAL
(Turso: 5 000 ms `busy_timeout` per attempt, `turso_v2.rs:40,569-590`, so the
observable difference vs SQLite is *how long* it blocks and which error
(`Backend(database is locked)` vs Turso busy/conflict) surfaces after retries
exhaust — first probe run hit exactly `Err(Backend … "database is locked")` on
SQLite's second begin).

### D10 — Same-key CAS inside tx after external change: outcome kind diverges — *Medium sev, High conf (InMem/Turso-MVCC empirical via in-tree tests; PG predicted)*

Sequence: `put(k,v1)` + observe → `tx=begin` → external `put(k,v2)` →
`tx.replace_if_version(k, old_token, v3)`.
InMem: snapshot still holds `v1`@old_token → `Applied`, then commit
`Err(VersionConflict)` (in-tree test `v2.rs:1526-1537` pins the commit half).
PG (predicted, READ COMMITTED): the UPDATE statement re-evaluates against `v2`
→ `Ok(Changed{current: v2})`, commit `Ok` — the caller sees a *value*, not an
error, and the tx is not doomed. Turso-MVCC: eager write-write conflict →
statement `Err(Backend)` and the tx is doomed (trait explicitly allows this,
`v2.rs:574-576`; in-tree test tolerates `loser.is_err()`, `turso_v2.rs:1128-1135`).
SQLite/Turso-WAL: the external put cannot land first (D9), so `Applied` +
commit `Ok`. Four backends, three distinguishable outcome shapes for one script.

### D11 — Cross-database Version tokens apply on the instance-`0` family — *Low sev (doc-sanctioned misuse), High conf (empirical SQLite; code Redis/PG/Turso)*

Trait (`v2.rs:325-331`): tokens are *"bound to the issuing storage instance"*;
foreign tokens *"never apply"* — with the carve-out *"SQL backends use instance
`0`… using a token against a different database is API misuse."* InMem enforces
per-instance ids (`v2.rs:800-804`; test `v2.rs:1362-1374`). The SQL family +
Redis all mint instance `0` (`sqlite_v2.rs:175`, `postgres_v2.rs:167`,
`turso_v2.rs:277`, `redis_v2.rs:180-182`) and check only `(0,key,counter)`
(`sqlite_v2.rs:255-256`, `redis_v2.rs:318`, …). Probed: token from SQLite file A
applied to SQLite file B (both fresh, same key/counter) → `Applied`, B's value
overwritten; the InMem twin probe → `Changed{current: Some(b"same")}`.
A conformance test cloned from the InMem foreign-instance test therefore fails
on the whole instance-0 family if pointed at two distinct databases — filed as
divergence (documented misuse caveat lowers severity, does not remove the
observable split; Redis is not an "SQL backend" yet shares instance `0`).

### D12 — `Changed.current` is not snapshot-atomic with the failed attempt on SQL family — *Low-Med sev, Medium conf (race-only, code-confirmed construction)*

Trait (`v2.rs:438-443`): `Changed` *"carries the current state"* (of the failed
conditional). InMem computes attempt+current under one lock (`v2.rs:690-707`);
Redis returns both from one Lua script (`redis_v2.rs:47-55`). SQLite/PG/Turso
autocommit do `UPDATE … WHERE version=? AND value IS NOT NULL`, see 0 rows, then
a **separate** `SELECT` (`sqlite_v2.rs:257-288`, `postgres_v2.rs:238-269`,
`turso_v2.rs:363-378`; PG/SQLite pool may even hop connections between the two
statements). A writer interleaving between the statements changes what
`current` reports (newer value+version than the state that defeated the token).
Same shape in `insert_if_absent` read-back (`sqlite_v2.rs:214-229`,
`postgres_v2.rs:203-218`, `turso_v2.rs:317-327`), mitigated there by bounded
retries (D13). No deterministic test without a scheduling hook — observable
only under concurrent load.

### D13 — `insert_if_absent` retry exhaustion: `Err(VersionConflict)` vs atomic — *Low sev, Low-Med conf (race-only, code)*

Trait (`v2.rs:8-12`): conditional mismatches are values, `Err` reserved for
backend failures/retry exhaustion. SQL-family implementations loop
`INSERT … WHERE value IS NULL` + read-back up to 4 times and then return
`Err(VersionConflict)` (`sqlite_v2.rs:198,240`, `turso_v2.rs:298,339`,
`postgres_v2.rs:187,221`; **PG-tx only 3 iterations**, `postgres_v2.rs:590,624`
vs SQLite-tx `sqlite_v2.rs:620`). Exhaustion requires a concurrent tombstone
flip-flop inside one call — contrived, but the PG-tx 3-vs-4 asymmetry is plainly
visible in code. InMem (`v2.rs:664-681`) and Redis Lua (`redis_v2.rs:23-31`)
are single-step and cannot exhaust.

### D14 — Redis has no transactions (documented capability split) — *Info, High conf (code)*

Trait (`v2.rs:22-25`): *"Backends that cannot offer transactional semantics
simply do not implement it and report `transactions: false`."* Redis conforms
to that allowance (`redis_v2.rs:211`); listed because any generic
`TransactionalStorage` conformance harness must special-case Redis (and D6–D10
simply don't apply).

### D15 — No trait-level value-size bound; engine thresholds differ — *Low sev, Low conf (code-only, not probed at GB scale)*

No backend checks `value.len()` (e.g. `v2.rs:845`, `sqlite_v2.rs:113-127`,
`redis_v2.rs:224-233`). Predicted: a ~600 MB `put` succeeds on InMem (RAM-bound)
and SQLite/PG (~1 GB engine caps) but fails `Err(Backend)` on a default-configured
Redis (`proto-max-bulk-len` 512 MB). The trait is silent on value size, so this
is an unspecified-boundary divergence, recorded for completeness.

### D16 — Corrupted/out-of-band rows: explicit errors vs schema reliance — *Info sev, Medium conf (code)*

Only reachable by writing the tables/hashes outside the API. Turso rejects
non-BLOB/non-NULL values with `Backend(ConversionFailure)` on every read path
(`turso_v2.rs:148-159`, `198-204`, tx `658-664`); Redis `observe` errors
`Backend(malformed)` when a value exists without a parseable version
(`redis_v2.rs:263-272`) while its own `get` would return the value
(`redis_v2.rs:219`). InMem cannot represent corruption; SQLite/PG schema types
(`sqlite_v2.rs:62`, `postgres_v2.rs:54`) mostly preclude it. Not reachable via
the public API (see conforming notes).

## Checked and conforming (no divergence found)

- **ABA / version monotonicity (mainline paths):** all five keep a never-reset
  per-key counter on a tombstone (`value IS NULL` / missing `v` field):
  InMem `v2.rs:630-645`, SQLite `sqlite_v2.rs:116-140`, PG
  `postgres_v2.rs:108-132`, Turso `turso_v2.rs:220-247`, Redis Lua
  `redis_v2.rs:33-45`. Delete→recreate with identical bytes defeats the stale
  token on every backend (in-tree test per backend, all passing).
- **`replace_if_version` / `remove_if_version` on absent or tombstoned keys:**
  `Changed{current: None}` everywhere, never `Err`, never `Applied` — matches
  `v2.rs:18-20` (*"absent or tombstone state always yields
  `ConditionalOutcome::Changed` regardless of the token version"*). Probed on
  InMem/SQLite/Turso with the `Absent` token; code-identical guards
  (`value IS NOT NULL` / Lua `if current and …`) on PG/Redis.
- **`remove` of an absent key:** `Ok(())` and *version unchanged* everywhere
  (trait `v2.rs:467` idempotence). Probed: absent counter stays `0` across
  repeated removes on InMem/SQLite/Turso; Redis `LUA_REMOVE` bumps only when
  `v` exists (`redis_v2.rs:39-45`).
- **`get` after `remove`:** `None` on all five (tombstone reads).
- **`insert_if_absent` vs present/tombstone:** present → `Existing{value,version}`
  with no version bump; tombstone → `Inserted` with bump — all five (code;
  probed on the three local backends). Lease state is a separate
  table/hash/map in every backend (`v2.rs:613-614`, `sqlite_v2.rs:59,73`,
  `redis_v2.rs:104-106` prefixes `v:`/`l:`), so an **expired lease never makes
  a present KV entry "absent"** and vice versa — checked conforming.
- **Lease mainline semantics:** acquire while holder live → `None`; renew after
  expiry / after release / with stale fencing → `false`; release after expiry
  (not reacquired) → `true`; zero-TTL acquire → `Some` immediately-expired
  lease whose renew fails and which doesn't block the next acquire — all five
  (InMem test `v2.rs:1433-1440`; SQL `deadline <= now` acquire /
  `deadline > now` renew guards at `sqlite_v2.rs:357,387`; Redis Lua
  `redis_v2.rs:70,79`). Divergences are only at the edges D1–D6.
- **Empty and binary/non-UTF8 values:** `vec![]` is a *present* value distinct
  from absent, and `[0,255,254,10]` round-trips byte-exact — probed identical
  on InMem/SQLite/Turso (`get=Some([])`, `observe=Present`,
  second insert `Existing(len=0)`); Redis passes values as raw `Vec<u8>`
  ARGV/HGET bytes (`redis_v2.rs:219,295`), PG uses `BYTEA`
  (`postgres_v2.rs:54`). Conforming via the public API (cf. D16 for corruption
  paths only).
- **Key/scope limits are uniform by construction:** `ScopedKey::new` caps keys
  at 512 *bytes*, non-empty, no control chars (`v2.rs:290-296`); `Scope::new`
  caps 128 bytes with an ASCII charset/edge rules (`v2.rs:250-261`). Every
  backend method accepts only `ScopedKey` (private fields, single constructor),
  so no backend can observe an unvalidated key — no revalidation split exists.
- **SQLite `:memory:` pool sharing:** probed 32 concurrent tasks on one
  `:memory:` handle — 32/32 correct (sqlx shared-memory DB, same trick as the
  legacy backend at `sqlite_storage.rs:56-57`). No per-connection split-brain.
- **Tx sees its own writes; escaped futures after commit/rollback/drop fail
  typed** on InMem/SQLite/Turso (in-tree tests) and PG shares the same
  `TxState` machinery (`v2.rs:94-223`, used at `postgres_v2.rs:478` ff.) —
  conforming; the divergences are isolation/conflict semantics (D6–D10), not
  lifecycle.

## Empirical probe transcript (scratch binary, InMem/SQLite/Turso-WAL)

```
inmem  fencing: first=0 release1=true release2=false release3=false forged0=false
sqlite fencing: first=1 release1=true release2=true  release3=true  forged0=false
turso  fencing: first=1 release1=true release2=true  release3=true  forged0=false
inmem  huge_ttl_acquire = Ok(true)
sqlite huge_ttl_acquire = Err(Unsupported("lease ttl out of representable range"))
turso  huge_ttl_acquire = Err(Unsupported("lease ttl out of representable range"))
inmem  subms500us_immediate_renew x5 = [true, true, true, true, true]
sqlite subms500us_immediate_renew x5 = [false, false, false, false, false]
turso  subms500us_immediate_renew x5 = [false, false, false, false, false]
inmem  tx_rollback_fencing: in_tx=6 after_rollback_acquire=7 equal=false stale_renew=false
sqlite tx_rollback_fencing: in_tx=1 after_rollback_acquire=1 equal=true  stale_renew=true
turso  tx_rollback_fencing: in_tx=1 after_rollback_acquire=1 equal=true  stale_renew=true
inmem  tx_disjoint: external_put=Ok commit=Err(VersionConflict)
sqlite tx_disjoint: external_put=TIMEOUT>700ms (rolling back tx)
turso  tx_disjoint: external_put=TIMEOUT>700ms (rolling back tx)
inmem  tx_empty_commit: empty=Ok second_tx_commit=Err(VersionConflict)
sqlite tx_empty_commit: second_begin=TIMEOUT>800ms while first tx open
turso  tx_empty_commit: second_begin=TIMEOUT>800ms while first tx open
sqlite_memory_concurrent: ok=32/32
sqlite cross-db-token replace_on_other_db = Applied
inmem  cross-instance-token replace_on_other = Changed { current: Some(...) }
```

Redis/PG rows in D1–D15 are **predicted from code** (no servers in this
environment; their in-tree contract tests are the 3 ignored tests above).
Recommended follow-up harness: one conformance binary parameterized over all
five backends (with CI Redis/PG), asserting D1, D4, D6, D7, D9, D11 first —
each is a ≤10-line test with a deterministic outcome on the backends named.

