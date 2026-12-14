# Global invariants catalog

Each invariant lists its enforcement point. Status: `verified` (read in code
by coordinator or batch + spot-check), `pending` (awaiting B1–B9 detail).

| # | Invariant | Enforcement | Status |
|---|---|---|---|
| G1 | No `unsafe` in `teloxide-core` / `teloxide` crates | `#![forbid(unsafe_code)]` at core lib.rs:79, teloxide lib.rs:129 | verified |
| G2 | Core has no reverse dependency on framework (dispatcher/dialogue/macros) | core AGENTS.md ownership; crate graph in architecture.md | verified (manifest level) |
| G3 | Codegen input is canonical JSON IR `codegen/bot_api_ir.json`; `schema.ron` deleted | core AGENTS.md; B4 checks tree | pending B4 |
| G4 | MSRV = rust-version 1.94 (workspace.package) | root Cargo.toml | verified |
| G5 | Official Telegram Bot API 10.5 docs are authoritative over local schemas | root AGENTS.md; ll. lib.rs headers | verified (policy) |
| G6 | `teloxide` reexports `teloxide_core::*` without shadowing | teloxide lib.rs:157 | verified |
| G7 | Resource limits enforced before materialization (queues/retries/recursion bounded) | policy; per-site evidence pending | pending B3/B5/B6 |
| G8 | UTF-16 code-unit offsets for message entities | B1 (message_entity) + Lean differential tests | pending B1/B9 |
| G9 | Storage V2 CAS atomicity per backend | B7 matrix | pending B7 |
| G10 | Lean proofs are source-linked (Aeneas); no `sorry`/unapproved axioms as evidence | B9 static audit + coordinator grep: `sorry` = 0 hits in lean tree; 2 generated axioms in `External.lean` enter no audited dependency; 41/41 obligations `proved`, 134 theorems on standard axioms only. Gate re-run itself NOT RUN in this audit | verified (static); gate run pending |
| G11 | Multipart attachment ownership traced end-to-end | B2/B4 | pending |
| G12 | Secrets never logged/fixtured; PR code gets no production credentials | B9: all 10 workflows `contents: read`, SHA-pinned actions, no `pull_request_target`, no secrets (coordinator grep confirmed workflow set + absence of pull_request_target) | verified (static) |
