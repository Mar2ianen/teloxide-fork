# Lean specifications, generated models and proofs

Inherit root and core instructions. Follow [formal verification](../../../docs/development/verification.md) and [operational testing](../../../docs/testing.md).

- `Spec` defines independent semantics; `Proofs` establishes refinement/invariants; `LeanRustGen` is generated from linked production source. Do not hand-edit generated output as the primary fix.
- Use pinned source-linked extraction from the existing verification workspace. Preserve provenance, source hashes, obligation inventories and kernel axiom audit; do not move a theorem to an easier but unrelated model.
- No `sorry`, `admit`, unapproved axioms, weakened assumptions/specifications, fake negative tests or stale proof artifacts. Changes to proof trust boundaries require maintainer approval before implementation.
- Prove the relevant production helper or stated refinement, record exact theorem domains and unproved external effects. A proved policy is not proof of the complete parser, network or scheduler.
- Run clean-checkout extraction, normalization, strict obligations and axiom checks with the pinned workflow. Keep Lean dependencies outside published runtime crates. Agents own their proof obligations; maintainers complete missing proof work for human contributors.
