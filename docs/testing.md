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

The feature-unification limitations and baseline comparison for
`serde_json/arbitrary_precision` are documented in
[`serde-json-limitations.md`](serde-json-limitations.md).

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
The user-facing compile path remains stable, including the 1.94 MSRV.

## Deep quality

`.github/workflows/deep-testing.yml` runs on pull requests targeting `next`
or `master`, pushes to `next`, weekly, and on explicit dispatch.

- `cargo-nextest` / `cargo-hack`: focused test suite and feature matrix;
- `cargo-llvm-cov`: line coverage artifact (not a quality target by itself);
- `cargo-mutants`: three jobs for typed self-checks, UTF-16 entity ranges,
  and UTF-16 offset and range helpers. These jobs run on PRs targeting
  `master` and on non-PR events listed above, but skip PRs targeting `next`.
  On a release PR they analyze its head commit, not the synthetic merge commit;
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

The update corpus also contains sanitized P0 message regressions for missing
MIME, opaque unknown content, common extras, decoded duplicate keys, conflicting
media discriminators, and a missing reaction actor. To run a bounded smoke test
without letting libFuzzer modify the tracked corpus, copy it to a disposable
directory:

```sh
cd fuzz
mkdir -p target/tmp target/test-tmp/nedobot-unblock-updates
cp -a corpus/updates/. target/test-tmp/nedobot-unblock-updates/
TMPDIR="$PWD/target/tmp" \
  cargo fuzz run updates target/test-tmp/nedobot-unblock-updates \
  -- -max_total_time=20 -max_len=8192
```

### UTF-16 message-entity verification

The UTF-16 entity range properties have a separate deep profile with 10,000
Proptest cases (the regular profile uses 2,048). Kind, offset, and length
strategies are independent; scalar-edge values, every UTF-16 offset (including
the interior of every surrogate pair), each checked-range error class, and
payload-bearing kinds are included. Random text is weighted across arbitrary
Unicode scalars (2/6), script-aware strings sampled from all 174 pinned UCD
Script buckets (3/6: three quarters single-script and one quarter mixed-script),
and fixed encoding-threshold strings (1/6). The deterministic UCD fixture
coverage remains unchanged. The fuzz target uses the same separate selectors
and compares both parsers against an independent
`char_indices`/`encode_utf16` oracle:

```sh
mkdir -p target/tmp
TELOXIDE_DEEP_TESTING=1 TMPDIR="$PWD/target/tmp" \
  cargo test -p teloxide-core --features full --lib \
  types::message_entity::tests::offset_map_and_parsers_match_independent_oracle

cd fuzz
mkdir -p target/tmp target/test-tmp/message_entity_utf16-inputs
cp -a corpus/message_entity_utf16/. target/test-tmp/message_entity_utf16-inputs/
cp -a seeds/message_entity_utf16/. target/test-tmp/message_entity_utf16-inputs/
TMPDIR="$PWD/target/tmp" \
  cargo fuzz run message_entity_utf16 target/test-tmp/message_entity_utf16-inputs \
  -- -max_total_time=60 -max_len=16384
```

The tracked corpus can be coverage-minimized without overwriting it first:

```sh
cd fuzz
mkdir -p target/test-tmp/message_entity_utf16-cmin
cp -a corpus/message_entity_utf16/. target/test-tmp/message_entity_utf16-cmin/
cargo +nightly-2025-06-12 fuzz cmin message_entity_utf16 \
  target/test-tmp/message_entity_utf16-cmin -- -max_len=16384
find corpus/message_entity_utf16 -type f | wc -l
find target/test-tmp/message_entity_utf16-cmin -type f | wc -l
```

`cmin` minimizes the corpus passed as its optional directory argument in place;
copy the tracked corpus first and review the result before replacing it. On the
2026-11-29 run, libFuzzer reduced 274 corpus files / 84,665 logical bytes to
203 files / 67,794 logical bytes while retaining 696 instrumented coverage
edges. The 31 fixed Unicode 17 semantic inputs are generated from
`utf16_semantic_seeds.json` and stored separately under `fuzz/seeds/`; the
workflow copies them into a disposable input directory before fuzzing, so
`cmin` cannot discard them. Their generated inputs total 2,777 bytes. The
UTF-16 target uses a 16-bit text split selector (covering the configured 16 KiB
input budget), includes a fixed valid long-Unicode case, and does not conflate
invalid transport bytes with Rust `str`.

The UTF-16 verification workflow runs the exhaustive scalar-space and three
fixed-seed deep differential profiles on schedule or manual dispatch. The
separate deep-testing workflow runs bounded fuzzing and the production-helper
mutation target. To reproduce the multi-seed differential locally:

```sh
TELOXIDE_DEEP_TESTING=1 \
TELOXIDE_UTF16_SEEDS=0x55544631365f4c4e,0x0123456789abcdef,0xfeedfacecafebeef \
TELOXIDE_UTF16_LEAN_ORACLE="$PWD/verification/utf16/oracle/.lake/build/bin/utf16Oracle" \
TMPDIR="$PWD/target/tmp" \
  cargo +nightly-2025-06-12 test --locked -p teloxide-core --features full \
    --test utf16_lean_differential -- --ignored

TMPDIR="$PWD/target/tmp" \
  cargo +nightly-2025-06-12 test --locked -p teloxide-core --features full --lib \
    -- --ignored types::message_entity::tests::exhaustive_unicode_scalar_space_lengths_boundaries_and_ranges
```

On a differential mismatch, the harness records the seed, full original
request, bounded minimized request, Lean expected output, Rust actual output,
and shrink-attempt count as JSON under
`target/test-tmp/utf16-differential-failures` (override with
`TELOXIDE_UTF16_REGRESSION_DIR`). Replay a saved case with
`TELOXIDE_UTF16_REPLAY_JSON=/path/to/regression.json` and the same oracle path.
Shrinking is a deterministic candidate-deletion/range-reduction pass with
bounded oracle calls and time; Proptest's initial `current()` value is not
treated as a shrunk counterexample. The formal verification workflow uploads
these JSON records for 14 days when a job fails, so runner cleanup does not
erase a minimized mismatch.

The standalone Rich input decoder is exercised through
`InputMessageContent` in JSON (including `arbitrary_precision`) and native
CBOR. Tests cover late tagged blocks, conflicting envelope shapes, numeric
fields, and the unchanged legacy RON and nested inline-location paths. Local
uploads and multipart `attach://` references cannot be reconstituted from a
standalone input object. Lossless Rich decoding through serde-buffered
`InlineQueryResult` remains separate from this change.

The Aeneas extraction harness is an isolated Cargo workspace. It imports the
production UTF-16 lookup, actor-wire, and message-dispatch policy helpers
through source symlinks and keeps Lean/Charon/Aeneas dependencies out of normal
Teloxide builds. Its reviewed refinements — enumerated, with their source
items and proof statuses, in `verification/utf16/expected-obligations.toml`
(counts there are the source of truth and are checked against the lock by
`check_utf16_obligations.py`; audit B9-D09) — cover UTF-16 offset/range
lookup, actor-shape and wire-key selection, discriminator classification,
and message field ownership. The obligation list includes a few
constant-equality obligations (e.g. the `pre_close` and
`custom_emoji_open` byte-string identities), which are proved by
definition unfolding; read total proved counts accordingly (audit B9-D13). The Serde/parser boundary itself remains outside the proof:
the source-linked C04 proof covers the pure message-policy helpers (including
discriminator selection and variant field ownership), but not `Update`/`Message`
deserialization, `UpdateId`, duplicate-key rejection, or quarantine persistence.
The existing Aeneas extraction workflow does not model Serde's generic
`MapAccess` visitors or serde_json/CBOR format behavior. Proving those would
require extracting or duplicating a format parser rather than proving the
production pure helpers, so this pass stops at that boundary. JSON text versus
`serde_json::Value` property tests, JSON/CBOR contract fixtures, duplicate-key
regressions, and the `updates` fuzz target exercise the external boundary.

```sh
cd verification/utf16
cargo lean-rust extract
cargo lean-rust check
python3 ../../scripts/normalize_utf16_lean_generated.py
python3 ../../scripts/check_utf16_obligations.py lean-rust.lock
python3 ../../scripts/check_utf16_source_link.py ../..
LEAN_RUST_REQUIRE=proved cargo build --locked
```

`expected-obligations.toml` is the reviewed allowlist for extracted models,
their source items, proof specifications, statuses, and kernel-reported
axioms. Lean discovers source theorem declarations by their defining module
and source range, independently of `utf16_audit`; the attribute classifies
those declarations and untagged theorems are rejected. The environment-derived
tagged declaration set is cross-checked against
`verification/utf16/expected-lean-axioms.toml`, while
`crates/teloxide-core/lean/Proofs/AxiomAudit.lean` queries each public theorem's
kernel axioms. `scripts/check_utf16_lean_axioms.py` checks both sets and the
transitively used private proof helpers.
Generated `core.result.Result.ok` and
`core.slice.Slice.binary_search_by_key` declarations are recorded as unused
external axioms, not approved theorem dependencies. The source-link check
ensures Aeneas translates the production helper rather than a copied
implementation.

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

The end-to-end UTF-16 parser benchmark checks full output equivalence before
comparing the public production parser with the parser at the pinned legacy
base SHA. Timing uses the default system allocator; a separate executable
counts allocation calls and requested bytes. The runner resolves both
executables from Cargo's JSON artifact output and saves alternating paired
samples, raw per-process CSV, combined CSV, summary statistics, allocation
counts, and toolchain/host/source-hash metadata:

```sh
scripts/run_utf16_parser_benchmark.sh
```

Set `UTF16_BENCH_RUNS` or `UTF16_BENCH_CPU` to change the default 15 runs or
CPU 2 pin. An optional output-directory argument selects a new destination;
the runner refuses to overwrite an existing directory. The recorded raw CSV
and metadata are checked in under
[`benchmarks/utf16-entity-parse/2026-11-29-ab-final`](benchmarks/utf16-entity-parse/2026-11-29-ab-final).

The crate package preflight verifies both `cargo package --list` and the
generated `.crate` archive, ensures the production helper, benches and Unicode
fixtures remain included, checks that the Unicode license next to the fixtures
matches the pinned Unicode 17 notice byte-for-byte, and rejects
verification-only sources:

```sh
scripts/check_utf16_package_preflight.sh
```

The dedicated `UTF-16 formal verification` workflow pins the lean-rs/Aeneas
toolchain by flake revision and checks extraction, proof status, the strict
`LEAN_RUST_REQUIRE=proved` build, and the executable differential test from a
clean checkout. It also checks the exact obligation and theorem/axiom manifests,
the production source symlink, and the package preflight. Scheduled and manual
runs additionally execute the full Unicode scalar-space test and a
three-seed deep Lean differential.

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
  specification level. The kernel audit covers the public UTF-16, actor-wire,
  and message-policy declarations plus the private helpers used transitively
  by the refinements; exact counts are recorded in
  `verification/utf16/lean-rust.lock`,
  `verification/utf16/expected-obligations.toml`, and
  `verification/utf16/expected-lean-axioms.toml` and are cross-checked by
  `check_utf16_obligations.py` / `check_utf16_lean_axioms.py` in the formal
  gate, so this document does not restate numbers that drift (audit
  B9-D09). The reviewed standard-kernel axiom set is exactly
  `Classical.choice`, `Quot.sound`, and `propext`.
- **TESTED:** the Rust offset map and both entity parsers are compared with an
  independent scalar-encoding oracle and the compiled Lean oracle. The pinned
  Unicode 17 corpus contains 5,968 unique source sequences and 31 separate
  semantic seeds. Exhaustive testing visited all 1,112,064 Unicode scalars,
  including all 1,048,576 supplementary scalars and their surrogate-interior
  offsets. Generated tests include UTF-8 byte thresholds, empty/overflow/
  invalid-boundary batches, original error indices, and payload-bearing
  entities; fuzzing exercises the same behaviors.
- **ASSUMED:** the Aeneas lookup precondition is that the table's UTF-16
  coordinates are strictly increasing. Refinement to a concrete text also
  requires the explicit `RepresentsTextBoundaries` equality. Kernel-reported
  dependencies are checked against
  `verification/utf16/expected-lean-axioms.toml`; the generated external
  `Result.ok` and `Slice.binary_search_by_key` axioms are not in the audited
  theorem dependencies. No new axioms or `sorry` declarations are introduced.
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
