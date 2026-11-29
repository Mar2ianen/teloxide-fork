# Teloxide Bot API 10.5 quality testing

## Regular checks

Every PR compiles all targets, checks formatting and Clippy, and runs
core and high-level tests across stable, beta, nightly and the workspace MSRV.
The offline fake Bot API runs without a Telegram token or network. It covers
`getMe`, channel posts from `Channel_Bot`, and error responses.

The tests in `bot_api_10_5_properties.rs` use `proptest` to verify
tri-state optional settings and independent self-capability flags. Proptest's
regression files should be committed when a new shrinking counterexample is
found, so future runs reproduce the exact issue.

## Generator

The code generator is intentionally **check-only by default**: stale files
fail with a message and do not modify the source tree. To regenerate:

```sh
TELOXIDE_CODEGEN_WRITE=1 cargo test -p teloxide-core --features full codegen_
cargo test -p teloxide-core --features full codegen_
git diff --check
```

`RUSTFMT` can be set to the path of a rustfmt binary; no hardcoded
`rustup run nightly-2025-06-12` is required by the generator itself.
The repo still pins nightly for **byte-for-byte reproducible historical
formatting**, because `rustfmt.toml` uses nightly-only options. Stable
rustfmt can run with reduced formatting features but may generate a diff.
The user-facing compile path remains stable, including the 1.85 MSRV.

## Deep quality

`.github/workflows/deep-testing.yml` runs on pull requests, pushes to `next`,
weekly, and on explicit dispatch. Mutation tests are reserved for non-PR runs:

- `cargo-nextest` / `cargo-hack`: focused test suite and feature matrix;
- `cargo-llvm-cov`: line coverage artifact (not a quality target by itself);
- `cargo-mutants`: mutants in the typed self-check implementation;
- `cargo-fuzz`: short libFuzzer sessions on incoming updates and rich
  identity payloads. Long fuzz campaigns can run locally using the same
  targets. Avoid real bot tokens and use only sanitized fixtures.

Run locally:

```sh
cargo +stable nextest run -p teloxide-core --features full
cargo +stable hack check -p teloxide-core --each-feature --exclude-features nightly --no-dev-deps
cargo +stable llvm-cov -p teloxide-core --features full --lcov --output-path coverage.lcov
cargo +stable mutants -p teloxide-core --file crates/teloxide-core/src/self_check.rs --timeout 180 -- --lib --features full self_check::tests::
cargo +nightly fuzz run updates -- -max_total_time=60
```

### UTF-16 message-entity verification

The UTF-16 entity range properties have a separate deep profile with 10,000
Proptest cases (the regular profile uses 2,048). Kind, offset, and length
strategies are independent; scalar-edge values, every UTF-16 offset (including
the interior of every surrogate pair), each checked-range error class, and
payload-bearing kinds are included. The fuzz target uses the same separate
selectors and compares both parsers against an independent
`char_indices`/`encode_utf16` oracle:

```sh
mkdir -p target/tmp
TELOXIDE_DEEP_TESTING=1 TMPDIR="$PWD/target/tmp" \
  cargo test -p teloxide-core --features full --lib \
  types::message_entity::tests::offset_map_and_parsers_match_independent_oracle

cd fuzz
mkdir -p target/tmp target/message_entity_utf16-inputs
cp -a corpus/message_entity_utf16/. target/message_entity_utf16-inputs/
cp -a seeds/message_entity_utf16/. target/message_entity_utf16-inputs/
TMPDIR="$PWD/target/tmp" \
  cargo fuzz run message_entity_utf16 target/message_entity_utf16-inputs \
  -- -max_total_time=60 -max_len=16384
```

The tracked corpus can be coverage-minimized without overwriting it first:

```sh
cd fuzz
mkdir -p target/message_entity_utf16-cmin
cp -a corpus/message_entity_utf16/. target/message_entity_utf16-cmin/
cargo +nightly-2025-06-12 fuzz cmin message_entity_utf16 \
  target/message_entity_utf16-cmin -- -max_len=16384
find corpus/message_entity_utf16 -type f | wc -l
find target/message_entity_utf16-cmin -type f | wc -l
```

`cmin` minimizes the corpus passed as its optional directory argument in place;
copy the tracked seeds first, then review the result before replacing them. The
tracked UTF-16 corpus was reduced from 390 inputs / 1.6 MiB to 274 inputs /
1.1 MiB while retaining all 656 coverage edges from the original set. The
fixed semantic seeds are stored separately under `fuzz/seeds/` and are merged
into a disposable fuzz input directory by the workflow, so coverage
minimization cannot discard them. The UTF-16 fuzz target uses a 16-bit split
selector (covering the configured 16 KiB input budget) and has a fixed seed
that generates a valid 1,000-byte Unicode string without lossy UTF-8 decoding.
The deep-testing workflow runs the UTF-16 property, mutation, and fuzz targets.

The Aeneas extraction harness is an isolated Cargo workspace. It imports the
production lookup helper through a source symlink and keeps Lean/Charon/Aeneas
dependencies out of normal Teloxide builds:

```sh
cd verification/utf16
cargo lean-rust extract
python3 ../../scripts/normalize_utf16_lean_generated.py
cargo lean-rust check
python3 ../../scripts/check_utf16_obligations.py lean-rust.lock
python3 ../../scripts/check_utf16_source_link.py ../..
LEAN_RUST_REQUIRE=proved cargo build --locked
```

`expected-obligations.toml` is the reviewed allowlist for extracted models,
their source items, proof specifications, statuses, and kernel-reported axioms.
The source-link check ensures Aeneas translates the production helper rather
than a copied implementation.

The executable Lean oracle is a separate, `Std`-only Lake project so it does
not change the Aeneas extraction project's pinned Lake configuration:

```sh
cd verification/utf16/oracle
lake build utf16Oracle
cd ../../..
TELOXIDE_UTF16_LEAN_ORACLE="$PWD/verification/utf16/oracle/.lake/build/bin/utf16Oracle" \
  cargo test -p teloxide-core --features full --test utf16_lean_differential -- --ignored
TELOXIDE_DEEP_TESTING=1 \
  TELOXIDE_UTF16_LEAN_ORACLE="$PWD/verification/utf16/oracle/.lake/build/bin/utf16Oracle" \
  cargo test -p teloxide-core --features full --test utf16_lean_differential -- --ignored
```

The end-to-end UTF-16 parser benchmark checks output equality before comparing
the public production parser with the former parser. Its runner resolves the
executable from Cargo's JSON artifact output and saves raw per-process CSV,
combined CSV, and toolchain/host/source-hash metadata under `target/`:

```sh
scripts/run_utf16_parser_benchmark.sh
```

Set `UTF16_BENCH_RUNS` or `UTF16_BENCH_CPU` to change the default 15 runs or
CPU 2 pin. An optional output-directory argument selects a new destination;
the runner refuses to overwrite an existing directory. The recorded raw CSV
and metadata are checked in under
[`benchmarks/utf16-entity-parse/2026-11-29`](benchmarks/utf16-entity-parse/2026-11-29).

The dedicated `UTF-16 formal verification` workflow pins the lean-rs/Aeneas
toolchain by flake revision and checks extraction, proof status, the strict
`LEAN_RUST_REQUIRE=proved` build, and the executable differential test from a
clean checkout. It also checks the exact obligation manifest and production
source symlink.

For the fuller local negative-gate suite (stale lock, unexpected model,
wrong source symlink, missing range theorem, transitively injected axiom,
changed production lookup, broken termination measure, and `sorry`), run
`bash scripts/check_utf16_formal_gate.sh` inside the pinned lean-rust
environment. The reproducible outcomes and parser benchmark are recorded in
[`utf16-verification-report.md`](utf16-verification-report.md), including
paired end-to-end parser performance results and raw benchmark data.

The deep-testing workflow separately mutates the production offset and range
helpers. Its focused helper test covers all integer lookup offsets and a
matrix of ranges against a linear oracle. The test isolates those cases in a
child process so a mutation that breaks binary-search progress is killed and
reported as a failing mutant instead of stalling the whole mutation run.

### Proof and evidence boundary

- **PROVED:** the Lean `Std` model proves strict monotonicity of UTF-8/UTF-16
  prefix coordinates, bounds and uniqueness of mapped offsets, sortedness of
  the abstract boundary graph, and equivalence of graph lookup with
  `ByteOffset`. The Aeneas binary-search model refines exact lookup for every
  strictly increasing `Usize` table. The range helper also refines the
  specification for non-empty ranges, checked addition, and both endpoint
  lookups over a strictly increasing table. The explicit
  `RepresentsTextBoundaries` predicate composes lookup with the mathematical
  graph. `CheckedRange` has an exact success characterization and the
  empty/overflow classifications are proved at the natural-number
  specification level. The extraction lock records the Aeneas theorems'
  kernel-reported axioms.
- **TESTED:** the Rust offset map and both entity parsers are compared with an
  independent scalar-encoding oracle and the compiled Lean oracle. Generated
  tests include UTF-8/UTF-16 scalar thresholds, every offset in each text,
  surrogate-interior endpoints, empty/overflow/invalid-boundary batches,
  original error indices, and payload-bearing entity kinds. Fuzzing exercises
  the same kind of boundary and range behaviors.
- **ASSUMED:** the Aeneas lookup precondition is that the table's UTF-16
  coordinates are strictly increasing. Refinement to a concrete text also
  requires the explicit `RepresentsTextBoundaries` equality. The proofs use
  Lean's standard kernel axioms recorded in `verification/utf16/lean-rust.lock`;
  no new axioms or `sorry` declarations are introduced.
- **UNVERIFIED:** Aeneas does not prove that Rust's `str::chars`,
  `char::len_utf8`, and `char::len_utf16` construct the represented graph.
  Constructing the concrete boundary table and parser behavior remain tested
  by property/differential/fuzz checks, not proved.

## Runtime capability checks

`teloxide_core::self_check::{inspect_bot, check_bot}` compare a `getMe`
snapshot against application-declared expectations. They never invoke
`setMySettings`. A disabled feature is not an error unless an application
expects it to be enabled.

`CacheMe` automatically invalidates the shared `getMe` cache for all clones
after successful `setMySettings` and `setMyName` requests made **through the
adaptor**. Failed, unsent and canceled requests do not invalidate it. In-flight
`getMe` results belong to their original generation, so they cannot repopulate
the new cache after invalidation. Explicit `clear()` also invalidates all clones.

If the bot was reconfigured outside this adaptor, or a strongly fresh snapshot
is required, pass `cache.inner()` to `check_bot` to bypass the cache.
Unsupported capabilities must not be inferred from `BotFullInfo`.

## Live Telegram

The locally mocked HTTP API is **not** an authoritative emulator of Telegram
server semantics. Verify behavioral compatibility against the official
Telegram test environment in a separately configured, secret-protected CI
job or before releasing; do not give tokens to untrusted pull requests.

## Downstream compatibility

The advisory `.github/workflows/downstream-compat.yml` checks
`teloxide-ui` against the current Teloxide checkout, overriding only its
pinned Git dependency in a disposable worktree. This is independent of the
required Teloxide CI. No NedoBot source or deployment is part of this pipeline.
The check can also be run manually:

```sh
python3 scripts/check_downstream.py teloxide-ui
```

These compatibility jobs are advisory until consumers migrate: an unrelated
consumer build failure must not silently block a library release. The Telegram
`Channel_Bot` and `GroupAnonymousBot` are internal synthetic identities,
not downstream repositories; they are covered by offline fixtures.
