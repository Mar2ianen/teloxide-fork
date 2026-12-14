# Formal verification, CI and test infrastructure

Evidence: batch report [B9](../batches/B9-formal-ci-tests.md) at commit
`00e24f93`. The Lean gate itself was **NOT RUN** during this audit; numbers
below are lockfile/manifest claims cross-checked for internal consistency
and spot-verified by the coordinator (`sorry` grep, axiom declarations,
workflow permissions).

## Architecture

```mermaid
flowchart LR
    P[Production Rust helpers] -->|git symlinks, 27 files| X[Aeneas/Charon extraction<br/>lean-rust 0.5.0]
    X --> M[Generated Lean models<br/>LeanRustGen/Model]
    S[Independent Spec/*.lean] --> Pr[Proofs/*.lean<br/>refinement obligations]
    M --> Pr
    Pr --> A[AxiomAudit: #print axioms<br/>134 theorems]
    O[Executable oracle Spec.Utf16] -->|differential test| P
```

- `verification/utf16/lean` symlinks to `crates/teloxide-core/lean`
  (Lean `v4.35.0`, Aeneas rev pinned in `lakefile.toml`); the 27
  `verification/utf16/src/*.rs` files are git symlinks (mode `120000`) to
  production modules, re-verified in CI. Per-item SHA-256 hashes in
  `verification/utf16/lean-rust.lock` make any un-reextracted production edit
  fail the staleness check.
- 41 `#[lean_rust::model]` obligations, all `proved` in the lockfile; 134
  audited public theorems depend only on standard Lean axioms
  (`Classical.choice`, `Quot.sound`, `propext`) or subsets. `sorry` in Lean
  sources: **0** (coordinator grep). The 2 generated axioms in
  `External.lean` (`core.result.Result.ok`, `core.slice.Slice.binary_search_by_key`)
  enter no audited theorem's dependency set.
- Refinement boundaries are stated in-tree and must be quoted, not inflated:
  Serde parsing, `str::chars` boundary-table construction, HTTP/multipart,
  async/Tokio scheduling and storage atomicity are **outside** the proofs
  (assumed or tested separately). Several obligations prove only constant
  equalities (B9-D13).

## Contracts and invariants

- *Drift detection, not completeness*: the gate detects changes to the 27
  modelled helpers, never the absence of a model for new semantics (B9-D01,
  high). Describing the workflow as "enforcing the AGENTS.md Lean rule" is
  therefore inaccurate until a proof-impact check exists.
- CI trust boundary: all 10 workflows use `permissions: contents: read`,
  SHA-pinned actions, `persist-credentials: false`, no `secrets.*`, no
  `pull_request_target`. The Lake cache saves only on green pushes to `next`.
- `ci-pass` needs only `fmt`+`test`+`check-examples` (`ci.yml:49-52`); the
  formal gate is a separate check (B9-D02).

## Tests

67 integration files, ~1,500 unit tests, 8 `proptest!` blocks, 5 fuzz
targets (20–60 s CI budgets), 3 benches (no CI bench job). No live-Telegram
or secret-dependent tests in CI. Postgres/Redis tests are silently
`#[ignore]`d without `CI_POSTGRES`/`CI_REDIS` cfg (B9-D11).

## Defects

B9-D01…D13 — see [defect registry](../defects.md). Highest: D01 (formal-gate
completeness), D02 (`ci-pass` scope), D08 (hard-coded axiom-audit module list).
