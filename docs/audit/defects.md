# Defect registry

Status flow: `open` → `triaged` → `fixed` (with reproducer + tests + Lean
evidence per root AGENTS.md) | `registered` (documented, deferred with
justification) | `wontfix` (documented rationale). Severity is assigned by
the discovering batch and confirmed by coordinator review. No defect is
recorded without `file:line` evidence. Aggregation from batch reports
B1–B9 is in progress.

| ID | Severity | Batch | Evidence | Summary | Status |
|---|---|---|---|---|---|
| — | — | — | — | Awaiting batch reports B1–B9 | open |

## Coordinator-confirmed facts (spot checks, 2026-12-14)

- `crates/teloxide-core/src/lib.rs:79` and `crates/teloxide/src/lib.rs:129`:
  `#![forbid(unsafe_code)]` in both main crates — any `unsafe` elsewhere in
  the workspace is outside this guarantee and must be audited per crate (B8).
- `crates/teloxide-core/src/lib.rs:80`: `missing_docs` deny is commented out
  (`//#![deny(missing_docs)]`) — public API documentation completeness is not
  compiler-enforced in core. Candidate defect (low/documentation).
- Main checkout `~/Projects/teloxide-fork` has 47 uncommitted modified files
  (2,301 insertions) unrelated to this audit — preserved untouched; audit
  runs from clean worktree at `00e24f93`.
