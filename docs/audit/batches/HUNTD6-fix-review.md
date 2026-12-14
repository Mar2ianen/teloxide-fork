# HUNT-D6 + H1-residual fix review — commits 9ad80ddd + 8523c3aa

- **Worktree / HEAD:** `teloxide-audit-wt` @ `8523c3aa` (`9ad80ddd` storage
  HUNT-D6 fencing, `8523c3aa` scheduler H1 residual), base `a0f3d40a`.
- **Context:** `HUNT-storage-conformance.md` §D6 (tx rollback reissues the
  same fencing token on SQL backends; the escaped pre-rollback lease can
  then renew/release the new holder), `HUNT-scheduler-ownership.md` H1 and
  the residual note in `CIBLOCK-fix-review2.md` Finding 6 (grant transfer
  targeted raw `pending.first()`, which may be a stale cancelled entry).
- **Method:** line-by-line adversarial read of both diffs and all six SQL
  acquire paths, grep for residual row-increment in acquire, clean test
  runs, and one targeted mutant per commit (scripts in
  `target/tmp/review-huntd6/`, read-before-write with sha256 logged,
  restored byte-identical at run time). `TMPDIR=$PWD/target/tmp`
  throughout. This review made no production source edits.

## Verdict

accept-with-notes

Both fixes are correct on their pinned paths and close the findings as
scoped: SQL fencing draws are now burned on rollback instead of
reissued (SQLite pin + counter-ignoring mutant both verified
independently), and the scheduler grant transfer resolves the first
*live* pending successor (raw-first mutant verified to fail the new
pin). Scheduler 131/131 and storage (sqlite+turso) 46/46 are green;
Postgres compiles under `postgres-storage-nativetls`; clippy
`-D warnings` passes for both crates. Notes, none blocking: (1) the
"process-global" counter is per opened storage instance, so the
rollback-burn guarantee does not extend across two opens of the same
database or across processes sharing one (committed monotonicity still
holds via the row-max); (2) the `saturating_add` / `i64` cast edge at
2^63 draws is theoretical only; (3) only SQLite carries a
rollback-fencing pin — Turso has none, and the Postgres live path in CI
exercises autocommit acquire but contains no D6 assertion, so the
commit's "PG live path CI-verified" overstates D6-specific evidence.

## Findings

### 1. `draw_tx_fencing` CAS loop — correct, no lost update (task 1)

`v2.rs:553-565`: each iteration loads `current`, computes
`next = current.max(row_fencing).saturating_add(1)`, and returns only
on a successful `compare_exchange_weak(current, next)`. A failed CAS
(retried with a fresh load) or a spurious weak failure can never lose
an update or return a duplicate below saturation: the returned value
is always strictly greater than every value previously returned by
that counter (`next >= current + 1 > current`) and strictly greater
than the `row_fencing` it was maxed with. Two racing draws on
different keys serialize through the CAS — the loser's retry reloads
the winner's `next` and draws `next + 1` (or jumps past a larger
row). `Relaxed` ordering is sufficient: the counter publishes no other
data, and CAS read-modify-write coherence alone gives uniqueness.
This matches the InMem draw discipline (`mem_acquire`,
`v2.rs:771`, `fetch_add`) elevated with the row-max so a fresh
instance/process joining a populated table does not restart below
committed rows.

Saturation edge (note, not a defect at any reachable scale): at
`current == u64::MAX`, `saturating_add(1)` yields `MAX` and
`compare_exchange_weak(MAX, MAX)` succeeds, so repeated draws return
`MAX` — duplicates after 1.8e19 draws on one counter. The `i64` bind
is the tighter bound: `row_fencing` comes from an `i64` column, so
`next` can reach `i64::MAX + 1 = 2^63`, and `fencing as i64` then
wraps to `i64::MIN` (in-tx paths read it back with `.max(0)`, token
`0`; autocommit SQLite/PG cast back with `as u64`). Reaching that
needs a pre-seeded `i64::MAX` row or 9.2e18 acquisitions; no panic,
no wrap in the counter itself (`saturating_add` prevents overflow).

### 2. All acquire paths draw from the counter — no `fencing + 1` left (task 2)

All six acquire paths (autocommit + in-tx × SQLite/Turso/Postgres)
follow the identical shape: `SELECT fencing` row value in the same
scope, `draw_tx_fencing(&counter, row.max(0) as u64)`, upsert with the
drawn value bound as a parameter:

- SQLite autocommit `sqlite_v2.rs:361-382`, in-tx `:812-835`;
- Turso autocommit `turso_v2.rs:457-487`, in-tx `:934-964`;
- Postgres autocommit `postgres_v2.rs:342-365`, in-tx `:771-794`.

Grep over `crates/teloxide-storage/src` finds **zero** occurrences of
`fencing + 1` anywhere (the old `teloxide_storage_v2_leases.fencing + 1`
upsert increments are gone from all three files, autocommit and tx).
The only `, 1,` insert literal left is the unrelated dialogue table in
legacy `sqlite_storage.rs:783` (not a lease acquire). Renew/release
paths are untouched by the diff (fencing-equality `UPDATE`s only).
Counter sharing is complete: every constructor clones the same `Arc`
— `open` (`sqlite_v2.rs:90`, `postgres_v2.rs:81`, `turso_v2.rs:78`),
`begin()` rebuilds (`sqlite_v2.rs:500`, `postgres_v2.rs:458`, Turso via
`clone_handle` `:568-573` + `begin` `:637`), and `begin_tx` into each
Tx struct (`sqlite_v2.rs:473`, `postgres_v2.rs:446`,
`turso_v2.rs:615`). Turso's autocommit `with_conn` retry re-runs the
whole closure (re-`SELECT` + re-draw) on conflict, which burns the
first draw and stays monotonic. Failed acquires (lease held live) also
burn their draw — gaps only, never reuse.

### 3. Monotonicity both directions; rollback burns (task 3)

Every acquire writes the drawn value into the row:
`ON CONFLICT … DO UPDATE SET fencing = EXCLUDED.fencing` (PG
`postgres_v2.rs:355,784`; `excluded.fencing` SQLite `:374,825`, Turso
`:476,953`), with the drawn token bound in `VALUES`. So, within one
storage instance:

- **in-tx commit → autocommit:** the committed row carries the in-tx
  draw; the next autocommit draw is `max(counter, row) + 1`, strictly
  greater on both arguments (counter alone already exceeds every prior
  draw from that instance).
- **autocommit → in-tx:** symmetric — autocommit commits the drawn
  row value (and advances the shared counter), the in-tx `SELECT`
  reads it (SQLite `BEGIN IMMEDIATE` / Turso-WAL hold the single
  writer; PG READ COMMITTED reads latest committed per statement) and
  draws above it.
- **rollback:** the row write vanishes but the counter draw does not —
  the next draw from the same instance is strictly greater, and the
  escaped pre-rollback lease's `renew`/`release` miss on fencing
  equality (pinned exactly: `sqlite_v2.rs:1319-1361`, stale renew and
  release both `false`).

The autocommit `SELECT`-then-upsert is two statements, not one
atomic increment as before. Adversarial interleavings within one
instance still cannot produce a successful duplicate or a backward
row: draws from the shared counter are distinct and increasing
regardless of a stale row read, and the upsert's
`deadline_unix_ms <= now` guard (with `now` sampled *before* the
draw) rejects a racing second writer whose stale snapshot predates
the winner's deadline. The residual windows are cross-instance /
cross-process (Finding 9) and the already-documented Turso-MVCC
snapshot staleness (`v2.rs:550-552`: a conflicting commit dooms the
transaction for caller retry, per the `Transaction` contract).

### 4. D6 mutant kills the pin; restore byte-identical (task 4)

`target/tmp/review-huntd6/mutant_d6.py` (read-before-write, clean
sha256 asserted before writing, mutant = `row_fencing.saturating_add(1)`
with the counter ignored in `draw_tx_fencing`): the pin fails with
`fencing must strictly increase across rollback (1 vs 1)` at
`sqlite_v2.rs:1343` — the exact pre-fix reissue. Restored to the
clean sha256 exactly (Test runs). The pin therefore proves the
counter (not the row read) is load-bearing for the rollback case.

### 5. Postgres: compiles; live D6 path is CI-only *and unpinned* (task 5, note)

`cargo check -p teloxide-storage --features postgres-storage-nativetls`
passes, and the clippy all-targets run below compiles the PG test
module as well. Live verification is indeed CI-only here: the two PG
tests are `#[cfg_attr(not(CI_POSTGRES), ignore)]`
(`postgres_v2.rs:871,892`), CI sets `--cfg CI_POSTGRES`
(`.github/workflows/ci.yml:19`) with a `postgres` service (`:132`) and
runs the storage v2 tests (`:227-228`). **Note:** neither CI test
asserts rollback fencing — `postgres_v2_contract` exercises only
autocommit acquire/release, and no PG (or Turso) equivalent of
`sqlite_tx_rollback_never_reissues_fencing` exists. So "PG live path
CI-verified" holds for the PG paths generally, but the D6-specific
PG in-tx/autocommit interplay is verified only by compile + textual
identity with the pinned SQLite paths. Recommend porting the pin to
Turso (runnable locally) and to PG behind `CI_POSTGRES`. Turso
likewise has no rollback-fencing pin, though its suite (including
WAL/MVCC tx tests) is green locally.

### 6. Grant transfer resolves the first LIVE successor; mutant killed (task 6)

`grant()` (`scheduler.rs:2150-2185`) now resolves the transfer target
as `lane_state.pending.iter().find_map(|&(_, succ)|
self.jobs.contains_key(&succ).then_some(succ))` (`:2174-2177`) —
mirroring the existing live-head resolutions at `:1406-1410` and
`:1558-1562`. "Live" is the right predicate: `remove_waiting` removes
the job from `jobs` (`:961`) while its lane `pending` entry drains
lazily (`:964-967`), so a cancelled successor is invisible to
`contains_key` but would absorb a raw `pending.first()` transfer.
The granted head itself is doubly excluded (removed from `jobs` at
`:2151`, `pop_first` at `:2156`), making the `successor !=
candidate.job` guard redundant but harmless. The new pin
`lane_owner_backlink_skips_cancelled_successor` (`:7109-7152`) drives
the natural path (cancel non-head B, grant A at refill, assert C —
not dead B — carries the backlink, cancel C, reservation released).
Reviewer mutant (raw `pending.first()`, script
`target/tmp/review-huntd6/mutant_h1.py`): pin fails
`left: None, right: Some(Global)` at `:7146`, exactly the residual
shape. Restored byte-identical (Test runs).

### 7. Borrow/disjoint fields in `grant()` — sound, logic preserved (task 7)

`lane_state` is a `&mut` borrowed from the `self.lanes` field only
(`:2154`); `self.jobs.contains_key` (`:2177`) and
`self.jobs.get_mut` (`:2180`) borrow the disjoint `self.jobs` field —
direct field paths, so the borrow checker accepts the split (proven
by compilation, clippy, and the full suite). The `find_map` closure
only reads `self.jobs` and copies out the `JobId`; the immutable
`lane_state` borrow ends before the `get_mut`. Lane bookkeeping order
is unchanged from the pre-residual code: `pop_first`, in-flight
assignment, and `in_flight_count` all happen before the transfer
(`:2155-2164`), the transfer only writes the successor job's
`reservation_owner`, and the unconditional assignment still clobbers
only `None` on a non-head job (the Finding-6 argument in
`CIBLOCK-fix-review2.md` §6 carries over verbatim to the live
successor: non-heads never hold a backlink, and any stale value would
be same-window or guarded by `release_reservation`'s forward-owner
check). No lane-logic change beyond the resolution predicate.

### 8. Suites and clippy green (task 8)

Scheduler suite 131 passed (129 pre-existing + H1 pin + residual pin),
storage suite 46 passed under `sqlite-storage-rustls,turso-storage`
(clean re-runs after both mutant restores), Postgres nativetls check
passes, clippy `-D warnings` passes for `teloxide-core`
(`--all-targets --all-features`) and `teloxide-storage`
(`--all-targets` with sqlite/turso/postgres-nativetls; `--all-features`
also passes). Details in Test runs.

### 9. Note — counter is per-instance, not process-global

The helper doc and code comments say "process-global", but each
`open()` creates a fresh `Arc<AtomicU64>(0)`; the counter is shared
only among clones/Txs of that one opened storage
(`sqlite_v2.rs:358-360`, `v2.rs:544-546` overstate this). The normal
deployment (one `Arc<Storage>` shared, txs spawned from it) gets the
full guarantee. Two opens of the same SQLite/Turso file, or two
processes against one Postgres, each have independent counters: a
rollback in instance A (drawn, uncommitted) followed by an autocommit
acquire in instance B re-reads the pre-tx row and can reissue A's
token. Committed acquisitions remain monotonic across instances via
the row-max, and the upsert deadline guard blocks most stale
overwrites, so the residual is specifically the rollback-burn across
instances/processes (plus the zero-TTL same-millisecond corner where
an already-expired row lets a stale cross-process upsert land).
Bounded and strictly narrower than pre-fix D6 (which reissued within
a single handle); a follow-up could use a truly static counter for
the same-process multi-open case and/or a non-transactional sequence
for Postgres. Wording fix to the comments would also be appropriate.
Not blocking for this commit.

## Test runs

All runs at HEAD `8523c3aaaf89057e260910451298e96ad5b1f786` in the
shared worktree, `TMPDIR=$PWD/target/tmp`. Clean sha256 (verified
before mutants and after every restore, at run time):

- `crates/teloxide-storage/src/v2.rs`
  `a1b07992e876886c5626626c9eb10ed28059edcf381dfa695880928adecc9c66`
- `crates/teloxide-storage/src/sqlite_v2.rs`
  `2bfd49aacb1b6b0132e0951a29510124dd39a724296e1f5c196f89511521b1c1`
- `crates/teloxide-storage/src/turso_v2.rs`
  `986b0e0b603b4d20232800845b962bc05684ef6ea6b18875ec0ce4269018511b`
- `crates/teloxide-storage/src/postgres_v2.rs`
  `fa163c9ab3860b2fd6ebdca43dc492501cc3028e7b8e4f3c2fb8a92478b3861f`
- `crates/teloxide-core/src/outbound/scheduler.rs`
  `8c64f68a5492049dceb22b34daa1c715f9b4b3f1b634addfa9b670fad9d6b5ac`
  (at review time; a concurrent session's unrelated uncommitted
  scheduler edits appeared in the shared worktree after the clean
  runs above — not part of this review, deliberately not touched)

- `cargo test -p teloxide-storage --lib --features sqlite-storage-rustls,turso-storage sqlite_tx_rollback_never_reissues_fencing`
  — **PASS** (clean): 1 passed.
- D6 mutant (`target/tmp/review-huntd6/mutant_d6.py apply`; mutant
  sha256 `7caacb26bc6a4f14767527e3d776bffa678581639f898afdefdb48c0f2ae7252`;
  `draw_tx_fencing` ignores the counter → `row_fencing + 1`): same pin
  — **FAIL as required**: `fencing must strictly increase across
  rollback (1 vs 1)` at `sqlite_v2.rs:1343`. Restored; sha256 back to
  `a1b07992…` exactly.
- `cargo test -p teloxide-core --lib outbound::scheduler`
  — **PASS** (clean, after H1 mutant restore): 131 passed / 0 failed /
  2 ignored.
- `cargo test -p teloxide-storage --lib --features sqlite-storage-rustls,turso-storage`
  — **PASS** (clean, after D6 mutant restore): 46 passed / 0 failed.
- H1 mutant (`target/tmp/review-huntd6/mutant_h1.py apply`; mutant
  sha256 `ba2c5b3991e5c401e3afd14f19be6f896cb428aa9beb7b25af78f4085d47f960`;
  transfer targets raw `pending.first()`):
  `cargo test -p teloxide-core --lib lane_owner_backlink_skips_cancelled_successor`
  — **FAIL as required**: `left: None, right: Some(Global)` at
  `scheduler.rs:7146`. Restored; sha256 back to `8c64f68a…` exactly.
- `cargo check -p teloxide-storage --features postgres-storage-nativetls`
  — **PASS**. Live PG tests NOT RUN locally (no server; `CI_POSTGRES`
  CI only, Finding 5).
- `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings`
  — **PASS**.
- `cargo clippy -p teloxide-storage --all-targets --features sqlite-storage-rustls,turso-storage,postgres-storage-nativetls -- -D warnings`
  — **PASS**; `--all-targets --all-features` also **PASS**.

Final: accept-with-notes
