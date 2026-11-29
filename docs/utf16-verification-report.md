# UTF-16 verification report

Snapshot: 2026-11-29, branch `test/lean-utf16-entities`, verification commit
`f9b245d8ec43aa536ce3b04d9140d44cd1ad4de3`. The clean-checkout formal run
started with no Cargo `target/`, Lean `.lake/`, generated extraction, or proof
cache directories.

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

## Clean-checkout formal and executable pipeline

The detached worktree at the commit above had no proof/build artifacts. The
pinned extraction, proof check, and strict locked build were run from it:

```sh
REF='github:conao3/lean-leanfran/f916ea9e7e1747281e161255562f1ae8c29601a5?dir=Rust'
mkdir -p target/tmp
TMPDIR="$PWD/target/tmp" nix develop --no-write-lock-file "$REF" \
  --command bash -euo pipefail -c '
    tool_dir="$(nix build --no-write-lock-file --no-link --print-out-paths "$1#default")"
    export PATH="$tool_dir/bin:$PATH"
    export LEAN_RUST_CLI="$tool_dir/bin/lean-rust"
    export TMPDIR="$PWD/target/tmp"
    cd verification/utf16
    cargo lean-rust extract
    python3 ../../scripts/normalize_utf16_lean_generated.py
    cargo lean-rust check
    LEAN_RUST_REQUIRE=proved cargo build --locked
  ' bash "$REF"
```

The pinned `cargo-lean-rust 0.5.0` extracted one function and one obligation.
`crate::model_byte_offset_in.refines` was reported `proved`, with only the
standard kernel axioms `Classical.choice`, `Quot.sound`, and `propext`; the
strict locked build passed. Extraction/check/build left the checkout clean.

The standalone Lean oracle was built from scratch, then compared in both
regular and deep profiles:

```sh
nix develop --no-write-lock-file "$REF" --command bash -euo pipefail -c '
  cd verification/utf16/oracle
  lean --version
  lake build utf16Oracle
'

export TELOXIDE_UTF16_LEAN_ORACLE="$PWD/verification/utf16/oracle/.lake/build/bin/utf16Oracle"
export TMPDIR="$PWD/target/tmp"
cargo +nightly-2025-06-12 test --locked -p teloxide-core --features full \
  --test utf16_lean_differential -- --ignored
TELOXIDE_DEEP_TESTING=1 \
  cargo +nightly-2025-06-12 test --locked -p teloxide-core --features full \
  --test utf16_lean_differential -- --ignored
```

Lean `4.35.0` built `utf16Oracle`; both differential runs passed (one test
each, 5.80 s regular and 25.93 s deep).

## Negative formal-gate tests

Run inside the same pinned Nix environment after adding its `bin` directory to
`PATH` and setting `LEAN_RUST_CLI` to its `lean-rust` binary:

```sh
bash scripts/check_utf16_formal_gate.sh
```

All scenarios behaved as required; the script restored source and lock files
and the final check/build passed:

| Scenario | Expected rejection observed |
| --- | --- |
| Stale lockfile | lock check exited 1 |
| Missing proof | strict build exited 101 |
| Injected extra axiom | strict build exited 101 |
| Changed production lookup | formal check exited 1 |
| Non-terminating loop measure | Lake build exited 1; strict build exited 101 |
| `sorry` proof | strict build exited 101 |

The check phase intentionally accepts some edited proof states so the strict
`LEAN_RUST_REQUIRE=proved` build can be tested as the rejecting gate.

## Rust quality and mutation testing

Both mutation targets completed with no missed mutants or timeouts:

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
```

| Target | Total | Caught | Unviable | Missed | Timeouts |
| --- | ---: | ---: | ---: | ---: | ---: |
| UTF-16 message entities | 52 | 20 | 32 | 0 | 0 |
| Capability self-checks | 18 | 14 | 4 | 0 | 0 |

The 10,000-case deep UTF-16 property test passed. The following workspace
checks also passed: formatting, 10 codegen tests, full workspace tests with
`full nightly`, Clippy with warnings denied, examples, no-default-features,
and `cargo docs`:

```sh
cargo fmt --all -- --check
cargo test -p teloxide-core --features "full nightly" codegen -- --nocapture
cargo test --workspace --features "full nightly"
cargo clippy --workspace --all-targets --features "full nightly" -- -D warnings
cargo check --workspace --examples --features full
cargo check --workspace --no-default-features
cargo docs
```

## Production lookup performance

`crates/teloxide-core/src/types/utf16_offset.rs` is byte-for-byte unchanged
from its parent proof commit (`cf133a33`; SHA-256
`c346621143dcbd78b901cd41a2b4fc5ca953f71bc416c40be2c55abbc00f7dbe`). The
benchmark compares it both with an exact copy of that parent helper and with
the former `origin/next` `binary_search_by_key` lookup. The tracked
reproducer uses 11 internal samples per run and rotates measurement order:

```sh
mkdir -p target/tmp
TMPDIR="$PWD/target/tmp" rustc --edition=2021 -C opt-level=3 \
  scripts/benchmark_utf16_lookup.rs -o target/utf16-lookup-benchmark
for run in 1 2 3 4 5; do
  target/utf16-lookup-benchmark
done
```

Across five runs, the parent-helper comparison was effectively flat at 8,192
entries: 7.27 ns versus 7.30 ns for valid hits (0.989 ratio), and 7.48 ns
versus 7.50 ns for a 50/50 hit/miss profile (0.995 ratio). Against the old
lookup, the current helper was faster at larger tables: at 8,192 entries,
7.27 ns versus 12.34 ns for valid hits (0.584 ratio), and 7.48 ns versus
12.07 ns for mixed queries (0.619 ratio).

Small-table timings are noisier and expose a sub-nanosecond trade-off: at two
entries, the mixed profile measured 2.01 ns for the current helper versus
1.63 ns for the old lookup, while the parent-helper comparison remained
effectively even. No optional fast path was retained; the production helper
and its algorithm remain unchanged from the parent commit. These microbench
results are host/compiler-specific, not an end-to-end latency guarantee.

## Scope boundary

The formal result covers lookup for an abstract strictly increasing boundary
table. Constructing that table from Rust `str::chars` and `char::len_*` remains
tested rather than proved; the specification and verification boundary are
documented in [testing.md](testing.md#proof-and-evidence-boundary).
