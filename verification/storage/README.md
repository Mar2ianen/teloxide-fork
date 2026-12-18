# Storage scope oracle

This executable Lean specification tests two public Rust admission rules:
`Scope::new` over the ASCII namespace grammar and `ScopedKey::new` over Unicode
scalar values. It compares UTF-8 bytes for scopes and independently computes
UTF-8 widths for keys. The tests cover the 128-byte scope and 512-byte key
boundaries, mixed Unicode, C0 and C1 control code points, and deterministic
cases. This oracle supplies executable evidence, not a refinement proof.

With the pinned Lean/Lake 4.35.0 on PATH (for example via elan), from the
repository root:

```sh
(cd verification/storage/oracle && lake build storageOracle)
TELOXIDE_STORAGE_LEAN_ORACLE="$PWD/verification/storage/oracle/.lake/build/bin/storageOracle" \
  cargo test --locked -p telorite-storage --test scope_lean_differential -- --ignored
```

CI builds the oracle with the existing Formal job’s pinned toolchain. The oracle
needs no third-party Lean packages. The Rust tests check that the
oracle exits successfully and returns one well-formed Boolean verdict per
input in order; an absent oracle is a failure when the test is selected.

## Production source entrypoint

`source_link.rs::model_scope_valid` delegates to the same Rust source file as
`Scope::new`, with no copy of the predicate or storage dependencies in the
harness. Its source link can be compiled independently:

```sh
rustc --edition 2021 --crate-type lib verification/storage/source_link.rs \
  -o "${TMPDIR:-/tmp}/libteloxide_scope_source_link.rlib"
```

This checks linkage, not extraction or refinement. The older #627 proof
unfolded a different extracted function shape and depends on declared
standard-library semantics. Do not reuse its obligation status for this
predicate. The executable oracle and extraction proof are separate lanes.

The diagnostic extraction job targets `source_link.rs::model_scope_bytes_valid`
and follows the exact production byte predicate used by `Scope::new`.
The Lean refinement proof landed in [#874](https://github.com/Mar2ianen/teloxide-fork/pull/874).
It does not cover the Rust string-to-UTF-8 slice wrapper or `ScopedKey`. The standalone
harness can check compatibility with the earlier Rust predicate (including
the UTF-8 wrapper) without requiring the Lean toolchain:

```sh
rustc --edition 2021 --test verification/storage/source_link.rs \
  -o "${TMPDIR:-/tmp}/teloxide-scope-source-link-tests"
"${TMPDIR:-/tmp}/teloxide-scope-source-link-tests"
```
