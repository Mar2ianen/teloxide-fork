# Multi-day local semantic campaign

Start only after the remaining code fixes are settled and the candidate commit
is frozen. Keep the existing PR checks and the exact-SHA
[Pre-release semantic references](README.md) smoke and release jobs. This is
additional local evidence, not CI admission or a release authorizer.

## Prepare immutable inputs once

Use a clean detached candidate and the pinned upstream Teloxide source in the
current workflow. Build the reference from the workflow's TDLib tarball and
Bot API source blob using its checked-in oracle build recipe. Respect the
toolchain per lane (upstream adapter and TDLib slot: Rust 1.96.1; valid URL
properties: 1.94.0). Acquire only verified public sources and Cargo
dependencies before the run. The same candidate/output distribution must
remain offline throughout the long test. No bot token, credentials, Telegram
requests or external targets are needed.

1. Run the existing 32-case smoke in a dedicated output directory. It captures
   both independent Cargo lockfiles and builds the
   `target/debug/reference-wire-{candidate,upstream}` adapters. Preserve those
   lockfiles; a new online resolution is a **different** campaign input.
2. Build the same TDLib test harness as CI with `cargo test --offline --locked
   --no-run --manifest-path fuzz/entity-proptest/Cargo.toml --features
   tdlib-oracle --test tdlib_roundtrip`. Build the URL canonical valid cases
   with `cargo test --offline --locked --no-run --manifest-path
   crates/teloxide-url/Cargo.toml --test proptest_url`, and the URL detection
   adapter with `cargo build --offline --locked --manifest-path
   crates/teloxide-url/Cargo.toml --example dump_find`. Use separate target
   directories per source checkout and collect the resolved executable paths
   from the compiler outputs, not via newest-mtime guesses.
3. Save a JSON build record with keys `candidate`, `upstream`, `tdlib`, `tba`
   (source SHAs), `toolchains` (exact Rust/native versions), `binary_sha256`
   (six roles below mapped to file digests), and `adapter_lock_sha256`
   (`candidate` and `upstream` resolved Cargo lock digests). Also keep the smoke
   logs, source and binary provenance, native inputs and linker/system version
   info alongside the build record. A binary hash binds the bytes; it alone
   does not certify their source. Do not mix builds from different worktrees.

Seal from that clean candidate. This pins source revisions, toolchain/provenance
file, binary hashes, interpreter version, case budgets and a derived seed
matrix distinct from the three hosted seeds:

```sh
python3 -B scripts/reference-campaign/long-run.py seal \
  --commit "$CANDIDATE_SHA" --upstream "$UPSTREAM_TREE" --build-record "$BUILD_RECORD" \
  --binary "oracle=$ORACLE" --binary "wire-candidate=$WIRE_CANDIDATE" \
  --binary "wire-upstream=$WIRE_UPSTREAM" --binary "render-tests=$RENDER_TESTS" \
  --binary "url-tests=$URL_TESTS" --binary "dump-find=$DUMP_FIND" \
  --cases 20000 --shards 12 --out "$NEW_OUTPUT"
```

Record the printed plan SHA-256 separately. A version, source, executable, or
budget change requires a new plan/output. Do not combine passes across plans.

## Execute and resume

Run a separate **32-case, 1-shard** sealed end-to-end smoke first. If it passes
all lanes, record time/disk per lane and adjust the long plan's cases before
sealing. The example long plan has 48 attempts (12 seeds × 4 lanes);
20,000 is a per-property budget, not the number of cases each process or the
whole campaign covers.

Use one process, one lane at a time, low priority. A two-hour window of up to
eight attempts is a cap, not an expectation that it finishes all eight.
Repeat windows over several days around normal PC use. Keep 20 GiB reserved,
start with one active campaign, and place all build and results directories on
the intended data disk. Stop or shorten the window if interference is noticed.
The runner creates no scheduler, persistent daemon or CI dispatch.

```sh
nice -n 10 python3 -B scripts/reference-campaign/long-run.py run \
  --out "$NEW_OUTPUT" --plan-sha256 "$PLAN_SHA" --limit 8 --seconds 7200
```

Repeat the command to continue **pending** lanes. An interrupted or timed-out
attempt is not passed; after checking the cause, use `--retry-timeout` to allow a
new attempt (at most three for that shard). An ordinary failure is never retried
by the runner. Every attempt has separate logs/evidence; old attempts are not
overwritten. A budget exit or an unfinished/failed plan returns 1;
configuration and provenance rejection returns 2. Add `--status` for a
read-only check of results (it takes the same local mutual exclusion lock).

## Scope and evidence

- `wire`: independently compare common-domain MessageEntity and ChatId
  projections against the pinned upstream adapter row by row.
- `render`: valid generated HTML, MarkdownV2, inline boundaries and plain
  Unicode; semantic text/entity parity with the pinned TDLib oracle.
- `url-builders`: six valid Telegram URL builder/parser properties, not the
  arbitrary-input suite.
- `url-entities`: supported plain-text detection versus TDLib on the identical
  generated rows, including exact UTF-16 offsets. This does not compare all
  typed routes.

No hostile inputs or vulnerability probes. This does not establish full wire
coverage, live Bot API parity, fuzzing of arbitrary inputs, generated-code
correctness or a duration-based guarantee. CI remains the source of exact
codegen, Workerd and Formal evidence. Report requested/finished shards per lane,
candidate/reference and plan digests, executed budgets, elapsed time,
unfinished/time-out/fail counts, and each first ordinary mismatch with its
seed and links to immutable evidence. Keep sibling results when one lane fails.
A fix changes candidate identity; re-run the affected lane on both the
previous discrepancy seed and the approved candidate's full plan.

Run the [fixed companion and release checks](COMPANIONS.md) once on the
same immutable candidate. They have separate evidence and are not shard counts.
