# Architecture Decision Records (audit reconstruction)

Decisions below are reconstructed from code/manifests at `00e24f93` and the
runbooks in `docs/development/`; each ADR cites its evidence. Status values:
`accepted` (evidence in tree), `pending-batch` (awaiting B1–B9 confirmation).

| ADR | Decision | Evidence | Status |
|---|---|---|---|
| ADR-001 | Two-layer split: `teloxide-core` (Bot API/transport) under `teloxide` (framework); core forbids unsafe and has no reverse dep | core lib.rs:79, teloxide lib.rs:129/157; core AGENTS.md | accepted |
| ADR-002 | Codegen from canonical JSON IR (`bot_api_ir.json`), DOM lane reproduces it; `schema.ron` removed | core AGENTS.md; B4 verifies tree | pending B4 |
| ADR-003 | Storage V2 CAS/lease contracts alongside legacy dialogue storage; per-driver weak feature forwards, legacy `sqlx` alias preserved | teloxide-storage/Cargo.toml; B7 | pending B7 |
| ADR-004 | Outbound scheduling built into core; `teloxide/outbound` kept as empty compat alias | teloxide/Cargo.toml `outbound = []`; B3 | pending B3 |
| ADR-005 | Handler engine = dptree filter/dependency-injection chains; no parallel engine | teloxide lib.rs docs; B5 | pending B5 |
| ADR-006 | Lean/Aeneas source-linked proofs gate agent production changes; green tests ≠ proof | root AGENTS.md; B9 | pending B9 |
| ADR-007 | Experimental Workers/Emscripten path behind `workers` feature; native remains primary | core/teloxide Cargo.toml; B9 | pending B9 |
| ADR-008 | `next` integration branch, `master` release branch; tags immutable, versions per-crate independent | root AGENTS.md; release runbook | accepted |
