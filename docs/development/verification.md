# Mandatory formal verification (Lean)

## Contribution model

Formal verification is a project acceptance requirement, not an optional substitute for tests.

| Contribution | Who supplies Lean evidence? | Merge requirement |
|---|---|---|
| Agent-authored production-code change (including substantial agent-generated code submitted by a human) | The coding agent | Relevant proofs and exact-candidate formal gate pass before the agent declares readiness. |
| Human-authored production-code change | The contributor may provide proofs voluntarily; otherwise a maintainer supplies them | Same final verification requirements before merge; missing proof work does not bar initial submission. |
| Documentation, comments, or genuinely non-semantic changes | Contributor records why no semantic proof obligation changes; maintainer reviews the impact | No fabricated theorem; applicable existing gates still pass and the maintainer confirms the disposition. |

Disclose material agent-generated production changes; using an agent for proofreading alone is not equivalent to delegating implementation. Do not infer authorship from writing style. Review evidence, not identities. The project welcomes human contributions without requiring prior Lean experience. The maintainer's proof work is a separate explicit task, not an automatic exemption or a promise of immediate turnaround.

For an agent changing production code, a semantic invariant must be formalized and proved, or preservation of applicable existing proved invariants established on the changed production source. If an effectful subsystem cannot be directly extracted, identify the pure semantic boundary and prove the relevant policy there, with integration evidence for external effects; state exactly what remains outside the proof. A change to proof-bearing production code must use a supported source-linked proof workflow. For an otherwise non-semantic change, show why the existing proof boundary is unchanged and rerun its gate. Agents must not grant themselves a waiver or replace formal verification with Rust tests, fuzzing, benchmarks or an informal argument. If an obligation cannot be expressed with available tooling, stop the affected work and present a minimal blocker for a maintainer decision; do not invent a parser/framework/extraction replacement.

External dependencies are explicit trust boundaries. Agents must prove their own semantic policies and relevant invariants under stated assumptions about those dependencies. A dependency's unsupported extraction does not by itself exempt the surrounding production logic from formal verification. Do not duplicate or reimplement external dependencies merely to make them extractable.

## Existing infrastructure: use, do not duplicate

The operational guide is [docs/testing.md](../testing.md), especially its UTF-16 verification and proof/evidence-boundary sections. Existing source-linked Aeneas infrastructure is under `verification/utf16/`, `crates/teloxide-core/lean/`, and the pinned `.github/workflows/utf16-verification.yml`. Use the actual pinned toolchain from the candidate's reviewed repository workflow, not a version guessed from an old report. The verification workspace is isolated from normal crate consumers; do not add Lean/Charon/Aeneas to the published runtime dependency graph. Extend the existing framework only in approved scope; ask before establishing a new model or subsystem. New verified domains must have production-source provenance and independent specifications, not copies of the implementation.

## Required proof workflow

1. State the observable contract, domain, assumptions, failure conditions and externally visible invariants before changing the implementation. Identify impacted existing obligations, specifications, boundary adapters and exact production files. Use the official target-version API contract where relevant.
2. Define an independent Lean specification and source-linked model of the actual production helper. Prefer proving the existing canonical implementation rather than creating a second Rust implementation for verification. A model that happens to compute the same result on a few examples is not a refinement proof.
3. Extract from the exact production source through the existing verified symlinks/source provenance; verify extraction mappings, obligation inventory and source hashes. A proof against a stale generated model does not certify the new Rust code.
4. Prove the required refinement/equivalence and relevant invariants; record theorem names, quantified domain, assumptions, proof boundaries and kernel-reported axiom dependencies. No `sorry`, `admit`, unapproved axioms, unreviewed assumption changes, weakened specs, test-only substitute implementation or manually edited generated model as primary source.
5. Run clean-checkout extraction/check, normalization, obligation and source-link checks, strict proved build and kernel axiom audit on the exact candidate. Keep generated output and lock reproducible. Run existing negative/mutation gates and independent executable Lean oracle differential tests where applicable. A missing `lake` or incompatible extraction tool is BLOCKED, never PASS.
6. Run corresponding Rust property/fuzz/integration and historical tests at the unproved boundaries (JSON grammar, string-to-code mapping, Serde integration, external transport, I/O, scheduler effects, etc.). A proof of dispatch does not establish wire parsing, preservation, liveness or absence of failures unless these are explicitly covered.

## Existing gate commands

Run in the existing pinned environment as specified by `.github/workflows/utf16-verification.yml` and [docs/testing.md](../testing.md); check their current instructions rather than using unpinned global tools. The established source-linked UTF-16 workspace uses commands of this form:

```sh
cd verification/utf16
cargo lean-rust extract
cargo lean-rust check
python3 ../../scripts/normalize_utf16_lean_generated.py
python3 ../../scripts/check_utf16_obligations.py lean-rust.lock
python3 ../../scripts/check_utf16_source_link.py ../..
LEAN_RUST_REQUIRE=proved cargo build --locked
python3 ../../scripts/check_utf16_lean_axioms.py
```

The actual CI workflow supplies the pinned Nix/toolchain environment and checks the final tree remains clean. Follow it, including existing executable oracle and negative formal gate checks. Do not claim these commands cover future domains merely because they currently cover UTF-16, actor selection or message classification; new domains require approved obligations and CI coverage.

## Evidence required on PR

Record source SHA, relevant files/source hashes, specification and theorem/obligation names, exact proof scope, permitted axioms with audit, extraction/check/strict build status, oracle and negative-gate evidence, and explicitly unproved boundaries with corresponding tests. Mark each PASS / FAIL / BLOCKED / SKIPPED / NOT RUN. The maintainer must review any non-semantic disposition or limitation; no agent self-exemption.

Human PRs with missing proofs may remain open for review. A maintainer takes ownership of proof completion in the contribution branch with permission, or in a separately reviewed integration branch. The final candidate that will merge must include the verified production/proof state and exact-head evidence; evidence from an earlier commit is not sufficient after semantic edits. Do not close a human PR merely because its author has not written Lean. No production change is merged without the required final formal evidence.

## References

- [Lean](https://lean-lang.org/) and [Lean reference](https://lean-lang.org/doc/reference/latest/).
- [Aeneas](https://github.com/AeneasVerif/aeneas).
- [Repository verification documentation](../testing.md).
