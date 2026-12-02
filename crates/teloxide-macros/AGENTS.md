# teloxide-macros — procedural macros

Inherit the root [AGENTS.md](../../AGENTS.md). This is a proc-macro crate: compile-time command syntax, attributes, validation, diagnostics and code emission. Follow [compatibility](../../docs/development/compatibility.md) and [verification](../../docs/development/verification.md).

## Ownership and restrictions
- Own syntax-to-generated-code transformation, not runtime command dispatch or Bot API transport. Runtime parsing/command contracts belong to `teloxide` and must be coordinated there.
- Use existing `syn`, `quote`, `proc-macro2` and `heck`; do not write a competing Rust lexer/parser or add a runtime dependency on framework/core.
- Preserve documented attribute grammar, precedence, naming/rename rules, generated paths, trait implementations, generic bounds and diagnostics. Do not silently accept ambiguous or invalid inputs.
- Preserve hygiene: test name collisions, shadowing, import independence and supported crate paths. Do not inject surprising runtime work, hidden dependencies or environment/network access into expansion.
- Generated code must be deterministic and valid at the workspace MSRV. Keep runtime semantics in their owning crate where possible; avoid copying implementations into generated code.

## Validation
- Compare public macro surface and actual expansion/compilation behavior against the applicable `macros-v*` published release SHA; rustdoc API diff alone cannot establish macro compatibility.
- Exercise valid invocations, compile-fail cases, errors/spans where contractually relevant, generic and rename cases, and real downstream command examples using existing test tooling. Prefer semantic expansion comparison over whitespace snapshots.
- Formalize changed pure grammar/precedence/rename/expansion-policy invariants in Lean and connect them to production code. Rust parser/compiler, token hygiene and compilation outside the proof require explicit boundary evidence. Unsupported proof tooling is a blocker for agents, not permission to invent it.

- Use existing compile-pass/compile-fail and diagnostic fixtures; `trybuild` is a candidate only if the existing harness is insufficient and a dev-dependency is approved. Verify downstream imports/reexports, names/spans where meaningful, MSRV and actual expansion compilation. Review each changed expected diagnostic; no automatic blanket snapshot blessing.
