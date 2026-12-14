# Teloxide Fork — architectural audit documentation

Bilingual (EN/RU) audit documentation for the whole workspace. Russian versions
live next to English ones with the `.ru.md` suffix and are semantically
equivalent.

Baseline commit: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58` (branch
`docs/architecture-audit-ru-en`, worktree `teloxide-audit-wt`). The main
checkout carries unrelated uncommitted work and is never touched by this
audit; rebase/regenerate the inventory when the baseline moves.

## Index

| Document | EN | RU |
|---|---|---|
| Audit coverage registry (commit-pinned) | [registry.md](registry.md) | [registry.ru.md](registry.ru.md) |
| Workspace architecture & dependency map | [architecture.md](architecture.md) | [architecture.ru.md](architecture.ru.md) |
| Module inventory (generated, 713 files) | [inventory.md](inventory.md) | — (generated) |
| Global invariants catalog | [invariants.md](invariants.md) | [invariants.ru.md](invariants.ru.md) |
| Feature/target compatibility matrix | [feature-target-matrix.md](feature-target-matrix.md) | [feature-target-matrix.ru.md](feature-target-matrix.ru.md) |
| Defect registry | [defects.md](defects.md) | [defects.ru.md](defects.ru.md) |
| ADR index | [adr/README.md](adr/README.md) | [adr/README.md](adr/README.md) |
| Batch audit reports (evidence) | `batches/B1…B9` | — (evidence, EN) |
| Per-subsystem module docs | `modules/` | `modules/*.ru.md` |

Method: nine read-only audit batches (B1–B9) with disjoint scopes run in
parallel; the coordinator spot-reads code against batch claims and records
defects only with `file:line` evidence. Production-code fixes follow the
repository Lean-verification rule (see root `AGENTS.md`): no fix lands without
formal evidence or an explicitly recorded maintainer decision. Unit of
progress is a *verified module*, not a file or line count.
