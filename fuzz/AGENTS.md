# Fuzzing and historical regression

Inherit root instructions. Follow [validation](../docs/development/testing.md) and [historical compatibility](../docs/development/compatibility.md).

- Own adversarial inputs, fuzz harnesses, reproducible corpus and semantic differential tests, not production behavior. Reuse existing cargo-fuzz/libFuzzer, Proptest and oracle infrastructure.
- Prefer checks of semantic invariants, not only crash freedom. Use raw bytes for wire-level duplicate keys/invalid JSON; never normalize away the bug under test. Exercise feature combinations and resource boundaries where relevant.
- Historical differential baseline is the applicable published release SHA for each affected crate, with PR base as supplemental attribution. Use independent builds and a stable comparison boundary. Do not rewrite the historical implementation or expected outputs to match candidate behavior.
- Every material divergence requires triage: regression, intended correction, authorized contract change, new behavior, or harness limitation. An old release is evidence, not absolute truth; unresolved divergence blocks readiness. Record input, versions/features, outputs, decision and independent contract evidence.
- Preserve/minimize regression seeds, use disposable corpus copies for mutation and keep tracked corpora free of secrets or production data without approval. Bound CI duration and resource consumption; report crashes, timeouts, divergences and unexecuted campaigns distinctly.
- Fuzzing does not replace required Lean verification. Exercise proof assumptions and unproved integration boundaries; do not claim a finite corpus proves a universal property.
