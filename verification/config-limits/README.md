# Configuration admission proof

Run from the repository root with Lean 4.35.0 and the pinned Rust compiler:

```sh
rustup toolchain install nightly-2026-04-01 --profile minimal
rustup target add --toolchain nightly-2026-04-01 i686-unknown-linux-gnu wasm32-unknown-emscripten
python3 verification/config-limits/check.py
```

The checker compiles the **production** `config_limits.rs` to optimized LLVM
IR through three thin wrappers. No copied implementation is used for the positive
proof. For Linux with 64-bit and 32-bit `usize`, and for Emscripten, Lean proves
the translated functions agree with the independent unsigned-integer spec for
every representable input:

- Dispatcher worker queues accept exactly `1..=max_permits`. The real caller
  supplies Tokio's target-specific maximum.
- Polling limits accept exactly `1..=100`.
- Polling timeouts accept whole-second values less than `2^32`; the caller
  uses `Duration::as_secs`, so a fractional tail does not increase whole seconds.

LLVM's wrapping addition and unsigned comparisons are modeled over `Nat` with
the actual width as modulus. The small trusted translator accepts only a
straight-line subset and rejects unsupported IR, including overflow flags.
This is translation validation for the pinned compiler and wrappers, not a
proof of LLVM, Tokio, or the end-to-end Rust application. The Lean audit allows
only the standard axioms, not `sorryAx` or native evaluation axioms.

Each target also compiles four temporary source mutations. The affected
refinement must fail, Lean must prove the concrete counterexample, and the
other two refinements must still pass. The production files are not changed.

The legacy panic API, fallible builders, fractional `Duration` conversion,
and HTTP 409 classification and display are covered separately by the Rust
tests; the LLVM proof does not cover those call sites or Telegram behavior.
The existing Aeneas/executable-oracle gate remains independent.
