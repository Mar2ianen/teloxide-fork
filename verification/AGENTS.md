# Source-linked verification infrastructure

Inherit root instructions and follow [formal verification](../docs/development/verification.md). `utf16/` is the current isolated verification workspace, including extraction and independent Lean oracle.

- Own proof tooling integration, source links, independent oracles, reproducible extraction and evidence. Production algorithms remain in their owning crate, not copied into a verification-only Rust implementation.
- Keep toolchain versions, source mappings, expected obligations and axiom baselines explicit and reviewable. Do not bypass negative gates or weaken expected proofs to make a candidate pass.
- Derive evidence from exact production source/HEAD. Validate links and source hashes; regenerate and compare outputs under the pinned workflow. Keep proof tool dependencies isolated from consumers.
- Independent specifications/oracles must not simply call the candidate algorithm. Compare semantic results, minimize divergence inputs and preserve reproducible evidence.
- New extraction domains or infrastructure require prior approval. Unsupported tooling is a reported blocker, not authorization for a second implementation. Follow agent/human responsibility and proof-boundary rules at root.
