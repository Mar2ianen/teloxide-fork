# HUNTREDISD123 fix review — commit 15f493b4

Independent review of `15f493b4` ("test(storage): live Redis lease
release-semantics pin (D1/D2/D3, CI-executed)") at HEAD
`15f493b4ca12a15c24a233f367c06342e66986ca` in worktree
`/home/chechulin/Projects/teloxide-audit-wt`. The commit adds one test,
`redis_lease_release_semantics_match_sql_family`
(`crates/teloxide-storage/src/redis_v2.rs:514-550`, +38 lines, one file)
and nothing else. It pins the Redis side of the D1/D2/D3 family whose
production fix is `e81a9673` (Redis `LUA_RELEASE` requiring an existing
fencing field). No production code was modified by this review; the
single mutant applied during review was restored byte-identical
(see Test runs).

## Verdict

**accept-with-notes**

The pin is correctly ordered and does test what it claims:

- **D3 (forged release):** the forged fencing-0 release is the first
  statement after storage/scope setup (`redis_v2.rs:527-535`), before
  any acquire. Under the current `LUA_RELEASE` (`redis_v2.rs:86-95`)
  a missing `fencing` field returns 0 without creating the hash, so
  `release` maps the outcome to `false` (`redis_v2.rs:433-445`) and
  the assert passes. Under the reviewer-applied mutant (missing field
  defaults to `'0'`, i.e. the pre-`e81a9673` script) the forged lease
  matches fencing 0, `HSET`s `deadline=0` (creating a deadline-only
  hash), returns 1, and the forged assert panics immediately — the
  subsequent acquire/fencing asserts never run, so nothing can mask
  the failure.
- **D2 (first token):** `LUA_ACQUIRE` (`redis_v2.rs:68-74`) computes
  `tonumber(HGET fencing or '0') + 1`, so the first acquire on a fresh
  key mints exactly 1 (`redis_v2.rs:539`). Freshness in CI is provided
  by `unique_scope("lease-release")` = `v2-lease-release-{pid}`
  (`redis_v2.rs:469-471,524`): the tag is used only by this test (the
  sibling contract test uses `"contract"`, `redis_v2.rs:477`), and the
  CI redis-server on 7779 is started fresh per job with DB 15 empty.
- **D1 (double-release / stale fencing):** traced through the Lua
  scripts below — release leaves `fencing` untouched and only zeroes
  `deadline`, so a second release of the same token still matches and
  returns true, while after reacquire the bumped fencing (2) makes the
  stale token-1 release and renew both return false
  (`redis_v2.rs:540-549`).

CI really executes the pin: workflow-level `RUSTFLAGS` carries
`--cfg CI_REDIS` (`.github/workflows/ci.yml:19`), the `test` job's
"Setup redis" step starts redis-server on port 7779
(`ci.yml:204-209`, matching the default test URL
`redis://127.0.0.1:7779/15`, `redis_v2.rs:464-467`), and the
"Test unit & integration tests" step runs
`cargo test --locked --tests --verbose ${{ matrix.features }}` with
`--features full` on every matrix leg (`ci.yml:152-164,220-222`).
`full` in `crates/teloxide/Cargo.toml:102-108` includes
`redis-storage`, forwarded to `teloxide-storage/redis-storage`
(`crates/teloxide/Cargo.toml:70`, `crates/teloxide-storage/Cargo.toml:86-94`),
which gates the `redis_v2` module (`crates/teloxide-storage/src/lib.rs:51-55`);
with `CI_REDIS` set, the `#[cfg_attr(not(CI_REDIS), ignore)]` gate
(`redis_v2.rs:515`) is inactive and the test runs live. Both required
local compile configurations (`--no-run`, with and without the cfg)
pass, and the test symbol is present in both binaries.

Notes (non-blocking):

- Live evidence is compile-only plus mutant tracing locally: no Redis
  listens on 7779 on this machine, and the review was restricted to
  `cargo --no-run`. CI execution is established by workflow inspection,
  not by an observed green CI run of this test.
- D2 freshness rests on the pid-only `unique_scope` pattern inherited
  from the sibling contract test. That is sound for CI (fresh
  redis-server per job, pid unique per process), but a reused pid
  against a long-lived local Redis holding a previous run's hash under
  the same scope would make the first token ≠ 1 and fail spuriously.
  The D3 forged assert would still hold in that situation (stored
  fencing ≠ 0).
- Terminology: redis on 7779 is not a GitHub Actions `services:` entry
  in this workflow (the `services:` block at `ci.yml:130-143` defines
  only postgres); it is apt-installed and daemonised by the
  "Setup redis" step. Functionally equivalent for this pin.

## Findings

### 1. D3: forged fencing-0 release — first assert, mutant killed by order

Current script (`redis_v2.rs:86-95`):

```lua
local stored = redis.call('HGET', KEYS[1], 'fencing')
if not stored then return 0 end
local fencing = tonumber(stored)
if fencing == tonumber(ARGV[1]) then
  redis.call('HSET', KEYS[1], 'deadline', 0)
  return 1
end
return 0
```

On a never-acquired key `HGET fencing` is `false`, the guard returns
0, no hash is created, and `release` (`redis_v2.rs:437-444`) maps
outcome 0 to `false`, satisfying the forged assert
(`redis_v2.rs:532-535`).

Mutant trace (the exact pre-`e81a9673` form
`local fencing = tonumber(redis.call('HGET', KEYS[1], 'fencing') or '0')`):
missing field defaults to fencing 0, which equals the forged lease's
`ARGV[1]` (`"0"`, `redis_v2.rs:441`), so the script `HSET`s
`deadline=0` — creating a hash with only `deadline` — and returns 1.
`release` therefore returns `true` and `assert!(!true)` panics with
"forged fencing-0 lease must not release a never-acquired key" before
the first `acquire` (`redis_v2.rs:537-538`) is reached. The
acquire-after-forged-release sequence cannot mask the mutant failure:
the test aborts at the forged assert.

Counterfactual worth recording: had the forged assert been placed
after the D2 token assert, the mutant would have survived the D2
check — after the mutant's deadline-only hash, `LUA_ACQUIRE` sees
`deadline=0` (not `> now`) and missing fencing (`'0' + 1 = 1`), so the
first token would still be 1. The pin's D3 sensitivity rests entirely
on the forged assert, and it is correctly first.

### 2. D2: first fencing token is 1 on a fresh key

`LUA_ACQUIRE` (`redis_v2.rs:68-74`) returns 0 only while a stored
deadline is in the future; otherwise fencing is
`tonumber(HGET fencing or '0') + 1`. The correct-code forged release
creates no fields, so the first acquire sees no `deadline` (0, not
greater than now) and no `fencing` (0), mints 1, and
`assert_eq!(first.fencing_token(), 1)` (`redis_v2.rs:539`) holds.

Freshness: the encoded lease key derives from
`unique_scope("lease-release")` = `v2-lease-release-{pid}`
(`redis_v2.rs:469-471,524-525`). Within this crate the only other
V2 user of DB 15 is the contract test, scoped
`v2-contract-{pid}` (`redis_v2.rs:477`), and
`tests/statistics_conformance.rs` scopes under
`stats-{pid}-{epoch}-{seq}` — all disjoint encoded keys. In CI each
matrix leg runs on its own runner with a freshly started
redis-server (`ci.yml:204-209`), so DB 15 starts empty and the pid
discriminates the scope within the job. No collision path was found
for the intended CI environment; the pid-only caveat for long-lived
local Redis instances is recorded in the Verdict notes.

### 3. D1: double-release true,true; stale release/renew false after reacquire

Traced against `LUA_RELEASE`/`LUA_RENEW` (`redis_v2.rs:76-95`) and the
assert sequence (`redis_v2.rs:540-549`):

1. Acquire → hash `{fencing=1, deadline=future}`.
2. `release(first)`: stored fencing 1 == ARGV 1 → `HSET deadline 0`,
   return 1 → `true`. The `fencing` field is **not** deleted.
3. Second `release(first)`: stored still exists and equals 1 →
   `HSET deadline 0` again, return 1 → `true` (D1 semantics: repeat
   release of an unfenced token stays true, matching the SQL family).
4. Reacquire: stored deadline 0 is not `> now` → fencing
   `1 + 1 = 2`, hash `{fencing=2, deadline=future}`;
   `second.fencing_token() > first.fencing_token()` holds.
5. Stale `release(first)`: stored 2 ≠ ARGV 1 → return 0 → `false`.
6. Stale `renew(first)`: `LUA_RENEW` requires fencing equality
   (2 ≠ 1) → return 0 → `false`, regardless of the live deadline.
7. `release(second)` twice → `true`, `true` by the same tombstone
   logic as steps 2–3.

All asserts at `redis_v2.rs:540-549` follow from the scripts as
written; no ordering hazard (release does not clear fencing, renew
checks fencing before/alongside deadline).

### 4. CI execution is real

- `ci.yml:19`: workflow-level env
  `RUSTFLAGS: "--cfg CI_REDIS --cfg CI_POSTGRES -Dwarnings"` applies
  to the compile and test steps of the `test` job
  (`ci.yml:122`), making `#[cfg_attr(not(CI_REDIS), ignore)]`
  (`redis_v2.rs:515`, same gate as the pre-existing contract test)
  inactive.
- Redis availability: **not** a `services:` container (that block,
  `ci.yml:130-143`, is postgres-only). The "Setup redis" step
  (`ci.yml:204-209`) installs `redis-server` and starts instances on
  7777/7778/7779; the test's default URL is
  `redis://127.0.0.1:7779/15` (`redis_v2.rs:466`).
- Test step: "Test unit & integration tests" (`ci.yml:220-222`) runs
  `cargo test --locked --tests --verbose ${{ matrix.features }}` at
  the workspace root (members `crates/*`), which includes the
  `teloxide-storage` lib test target. Every matrix leg passes
  `--features full` (stable/beta/msrv, `ci.yml:152-164`; nightly adds
  `nightly`). `teloxide`'s `full` includes `redis-storage`
  (`crates/teloxide/Cargo.toml:102-108`), forwarded as
  `teloxide-storage/redis-storage` (`crates/teloxide/Cargo.toml:70`);
  the storage crate's own `full` likewise includes it
  (`crates/teloxide-storage/Cargo.toml:86-94`). `redis_v2` is compiled
  under `#[cfg(feature = "redis-storage")]` (`src/lib.rs:51-55`), so
  the pin is built and run live on each leg.
- The stable-only "Native Storage V2 conformance" step
  (`ci.yml:224-230`) is *not* the executor for this pin (turso only);
  the main `--tests` step above is.

No finding: the pin is not dead code in CI. The only inaccuracy is
the commit-message shorthand "CI redis service" for what is in fact
the "Setup redis" step (see Verdict notes).

## Test runs

| Check | Result |
|---|---|
| `git rev-parse HEAD` in worktree | `15f493b4ca12a15c24a233f367c06342e66986ca` (matches reviewed commit) |
| `redis_v2.rs` cleanliness before mutant | clean (`git status --porcelain` empty for the file; sha256 `b1e29325ab10b972296c255b65fa89c75a919dd59160e60ec2b315020c3c79d8`). Worktree also carries a pre-existing untracked `scripts/audit_inventory.py`, untouched by this review. |
| `cargo test -p teloxide-storage --features redis-storage --lib --no-run` (no cfg) | PASS — `Finished test profile`, executable `teloxide_storage-0a0c417bf7753399` |
| `RUSTFLAGS="--cfg CI_REDIS" cargo test -p teloxide-storage --features redis-storage --lib --no-run` | PASS — executable `teloxide_storage-b5f965a4b8f27b85` |
| Test symbol present in both binaries | PASS — `strings` on both executables contains `redis_v2::tests::redis_lease_release_semantics_match_sql_family` (ignored without cfg, active with cfg) |
| D3 mutant (replace stored-check with `or '0'` default in `LUA_RELEASE`), `RUSTFLAGS="--cfg CI_REDIS" cargo test -p teloxide-storage --features redis-storage --lib --no-run` | PASS (compiles, as expected — the mutant is a Lua-string change; its kill is established by the trace in Finding 1, first assert) |
| Mutant restoration | Restored byte-identical: sha256 back to `b1e29325…c79d8`, `git diff` for `redis_v2.rs` empty |
| Live test execution | NOT RUN — per review constraints (`cargo --no-run` only; no Redis on 7779 locally). First live run is CI per Finding 4. |

This review created exactly one file:
`docs/audit/batches/HUNTREDISD123-fix-review.md`. Nothing was
committed.
