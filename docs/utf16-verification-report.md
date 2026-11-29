# UTF-16 verification report

Snapshot: 2026-11-29, branch `test/lean-utf16-entities`, based on HEAD
`b87e0a7ee3862074d94f7fd656cb6870facf33b2`. The formal, mutation, fuzz, and
benchmark checks below include the uncommitted phase-A+B changes. Benchmark
source hashes and raw measurements are preserved in
[`benchmarks/utf16-entity-parse/2026-11-29`](benchmarks/utf16-entity-parse/2026-11-29).

## Tooling and workflow validation

```sh
go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.12
"$HOME/go/bin/actionlint" -version
"$HOME/go/bin/actionlint" .github/workflows/*.yml
```

Installed actionlint `1.7.12`; all workflow files passed with no diagnostics.
The UTF-16 workflow pins the lean-rust flake to
`github:conao3/lean-leanfran/f916ea9e7e1747281e161255562f1ae8c29601a5?dir=Rust`
and Rust to `nightly-2025-06-12`.

## Formal and executable pipeline

The pinned Aeneas toolchain extracted the two production helpers,
`byte_offset_in` and `byte_range_in`, into two models and two refinement
obligations. Both obligations are `proved`; the lock records only the standard
kernel axioms `Classical.choice`, `Quot.sound`, and `propext`. A direct
`#print axioms` of both refinement theorems reported the same set. The strict
locked build and reviewed obligation-manifest check passed:

```sh
REF='github:conao3/lean-leanfran/f916ea9e7e1747281e161255562f1ae8c29601a5?dir=Rust'
cd verification/utf16
cargo lean-rust extract
python3 ../../scripts/normalize_utf16_lean_generated.py
cargo lean-rust check
python3 ../../scripts/check_utf16_obligations.py lean-rust.lock
python3 ../../scripts/check_utf16_source_link.py ../..
LEAN_RUST_REQUIRE=proved cargo build --locked
```

The exact model/item/spec/axiom allowlist is
`verification/utf16/expected-obligations.toml`. The source-link check ensures
the extraction input remains a symlink to the production helper rather than a
copied implementation. The negative gate also confirms that generated model
and obligation additions are rejected.

The standalone Lean oracle was built, then compared in both regular and deep
profiles:

```sh
nix develop --no-write-lock-file "$REF" --command bash -euo pipefail -c '
  cd verification/utf16/oracle
  lean --version
  lake build utf16Oracle
'

export TELOXIDE_UTF16_LEAN_ORACLE="$PWD/verification/utf16/oracle/.lake/build/bin/utf16Oracle"
export TMPDIR="$PWD/target/tmp"
TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 test --locked -p teloxide-core --features full \
  --test utf16_lean_differential -- --ignored
TELOXIDE_DEEP_TESTING=1 \
  TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 test --locked -p teloxide-core --features full \
  --test utf16_lean_differential -- --ignored
```

Lean `4.35.0` built `utf16Oracle`; both differential runs passed (one test
each, 9.11 s regular and 47.13 s deep). The independent Rust property test also
passed in deep mode with 10,000 generated cases.

## Negative formal-gate tests

Run inside the same pinned Nix environment after adding its `bin` directory to
`PATH` and setting `LEAN_RUST_CLI` to its `lean-rust` binary:

```sh
bash scripts/check_utf16_formal_gate.sh
```

All scenarios behaved as required; the script restored the proof and source
files, and the final check, manifest, source-link, and strict-build gates
passed:

| Scenario | Expected rejection observed |
| --- | --- |
| Stale lockfile | lock check exited 1 |
| Unexpected extracted model or obligation | exact manifest check exited 1 |
| Wrong production-source symlink | source-link check exited 1 |
| Missing range refinement theorem | manifest check exited 1; strict build exited 101 |
| Transitive injected auxiliary axiom | lock reported `axioms`; manifest rejected it; strict build exited 101 |
| Changed production lookup | formal check exited 1 |
| Non-terminating loop measure | Lake build exited 1; strict build exited 101 |
| Range theorem replaced with `sorry` | manifest check exited 1; strict build exited 101 |

The check phase intentionally reports some edited proof states (including
`axioms` and `sorry`) so the exact manifest and strict
`LEAN_RUST_REQUIRE=proved` build can be tested as rejecting gates.

## Rust quality and mutation testing

The UTF-16 parser and capability self-check mutation targets completed with no
missed mutants or timeouts. The new focused production-helper target also
caught every generated mutant:

```sh
TELOXIDE_DEEP_TESTING=1 \
  cargo test -p teloxide-core --features full --lib \
  types::message_entity::tests::offset_map_and_parsers_match_independent_oracle

cargo +stable mutants -p teloxide-core \
  --file crates/teloxide-core/src/types/message_entity.rs --timeout 180 -- \
  --lib --features full types::message_entity::tests::

cargo +stable mutants -p teloxide-core \
  --file crates/teloxide-core/src/self_check.rs --timeout 180 -- \
  --lib --features full self_check::tests::

cargo +stable mutants -p teloxide-core \
  --file crates/teloxide-core/src/types/utf16_offset.rs --timeout 240 \
  --output target/utf16-helper-mutation-final -- --lib --features full \
  types::utf16_offset_tests::helpers_match_sorted_table_contract
```

| Target | Total | Caught | Unviable | Missed | Timeouts |
| --- | ---: | ---: | ---: | ---: | ---: |
| UTF-16 message entities | 52 | 20 | 32 | 0 | 0 |
| Capability self-checks | 18 | 14 | 4 | 0 | 0 |
| UTF-16 offset/range production helpers | 26 | 26 | 0 | 0 | 0 |

The 5-second seeded fuzz run loaded all 275 fixed corpus/semantic-seed files,
completed 35,296 executions, and increased coverage to 595 counters / 3,075
features without a crash. A one-run corpus smoke also completed successfully.
The full workspace tests (including integration and documentation tests) and
Clippy with warnings denied passed:

```sh
TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 fmt --all -- --check
TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 test --locked \
  -p teloxide-core --features "full nightly" codegen -- --nocapture
TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 test --locked \
  --workspace --features "full nightly"
TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 clippy --locked \
  --workspace --all-targets --features "full nightly" -- -D warnings
TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 check --locked \
  --workspace --examples --features full
TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 check --locked \
  --workspace --no-default-features
TMPDIR="$PWD/target/tmp" cargo +nightly-2025-06-12 doc --locked \
  --workspace --no-deps
```

Clippy's `question_mark` lint is narrowly allowed on `byte_range_in`: the
pinned Aeneas extractor cannot currently translate `Option`'s `?` or
combinators, so explicit `match` expressions are required for the proof input.
No lint is allowed globally or at module scope. Documentation generation
completed with 12 existing broken intra-doc-link warnings in unrelated
feature-gated adaptor/storage/webhook documentation; none point to the UTF-16
changes.

## Production lookup performance

The `byte_offset_in` binary-search loop is unchanged from its parent proof
commit; `byte_range_in` is a separately modeled wrapper over that lookup and
checked addition. The isolated lookup benchmark previously compared the loop
with an exact copy of the parent helper and with the former `origin/next`
`binary_search_by_key` lookup. It showed small, workload-dependent differences
for 2- and 8-entry mixed-query tables (including the previously reported
2.01 ns vs 1.63 ns and 2.53 ns vs 2.22 ns). That microbenchmark excludes table
construction and parser allocations, so it was followed by an end-to-end
paired parser benchmark.

The first parser-level run found a real regression for a one-scalar text:
33.32 ns vs 24.99 ns for the previous parser (median of seven process runs).
The cause was a separate `text.chars().count()` pass used only to reserve the
boundary vector. The production map now uses UTF-8 byte length as a cheap
capacity upper bound for texts up to 64 bytes, avoiding that extra pass; for
longer texts it retains the exact scalar count to avoid large non-ASCII
over-allocation. The short-text reserve is bounded by 65 boundary entries
(1,040 bytes).

The tracked end-to-end benchmark compares the public production parser with
the prior `origin/next` parser implementation, including boundary construction,
per-entity lookup, and result-vector construction. It checks ranges for equality
before timing. Workloads include short, typical, caption-sized and long
messages, with both mixed ASCII/Unicode and emoji-only text. The runner gets
the executable from Cargo's JSON artifact output (not a guessed Cargo path),
preserves each process's raw CSV, emits a combined CSV, and records host,
toolchain, and source hashes:

```sh
scripts/run_utf16_parser_benchmark.sh
```

Recorded results use 15 process runs pinned to CPU 2, each with nine paired
samples of 50,000 parses. The exact combined raw measurements and metadata are
checked in under
[`benchmarks/utf16-entity-parse/2026-11-29`](benchmarks/utf16-entity-parse/2026-11-29).
Values below are median nanoseconds per parse; ratio is the median paired
current/legacy ratio. Every workload improved in the median, and 14/15 or
15/15 process runs were faster:

| Workload (scalars / entities) | Current | Legacy | Ratio | Faster runs |
| --- | ---: | ---: | ---: | ---: |
| Tiny text (1 / 1) | 44.63 ns | 48.21 ns | 0.928 | 14/15 |
| Tiny mixed (7 / 3) | 67.52 ns | 136.18 ns | 0.506 | 15/15 |
| Short message (32 / 4) | 139.29 ns | 268.22 ns | 0.540 | 15/15 |
| Typical message (128 / 5) | 458.25 ns | 706.23 ns | 0.652 | 15/15 |
| Caption-sized (256 / 5) | 717.11 ns | 962.32 ns | 0.755 | 15/15 |
| Long message (1,024 / 10) | 2,332.47 ns | 2,899.67 ns | 0.777 | 15/15 |
| Emoji-only short (7 / 3) | 73.34 ns | 144.16 ns | 0.513 | 15/15 |
| Emoji-only long (1,024 / 10) | 3,532.18 ns | 4,055.48 ns | 0.880 | 15/15 |

Thus the earlier tiny-lookup slowdown did not persist in actual parsing. The
reproducible end-to-end benchmark found no production parser regression after
removing the extra short-text scan. The lookup algorithm itself is unchanged;
no optional search fast path was retained. Absolute timings and spread are
host/compiler-specific and are not an end-to-end application latency
guarantee.

## Scope boundary

The formal result covers lookup and checked range translation for an abstract
strictly increasing boundary table. Constructing that table from Rust
`str::chars` and `char::len_*` remains tested rather than proved; the
specification and verification boundary are documented in
[testing.md](testing.md#proof-and-evidence-boundary).
