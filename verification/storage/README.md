# Storage scope oracle

This executable Lean specification tests the public Rust `Scope::new`
admission rule. It compares UTF-8 bytes against the ASCII namespace grammar
independently of the Rust implementation. It covers the 128-byte boundary,
punctuation and ASCII sweeps, Unicode, exhaustive short inputs, and 2,000
deterministically generated cases. It does **not** prove refinement, cover
`ScopedKey`, or replace the existing Formal gate.

With the pinned Lean/Lake 4.35.0 on PATH (for example via elan), from the
repository root:

```sh
(cd verification/storage/oracle && lake build storageOracle)
TELOXIDE_STORAGE_LEAN_ORACLE="$PWD/verification/storage/oracle/.lake/build/bin/storageOracle" \
  cargo test --locked -p teloxide-storage --test scope_lean_differential -- --ignored
```

CI builds the oracle with the existing Formal job’s pinned toolchain. The oracle
needs no third-party Lean packages. The Rust test checks that the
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
unfolded an extracted indexed loop; the current predicate uses an iterator
and early return, so its extracted model and obligations must be regenerated
and verified before claiming that proof applies. This does not change the
existing oracle or Formal job.
