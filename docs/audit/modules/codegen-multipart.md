# Codegen pipeline and multipart serialization

Evidence: batch [B4](../batches/B4-core-codegen-multipart.md) (batch PASS:
codegen 26, serde_multipart 26, schema_check 19, self_check 6 tests,
check-only mode, tree unchanged).

## Pipeline

```mermaid
flowchart LR
    H[Frozen Bot API 10.5 HTML<br/>SHA-256 pinned] --> DOM[tools/bot-api-dom]
    DOM --> IR[bot_api_ir.json<br/>194 methods, 426 objects]
    IR --> SO[schema_from_ir + schema_overrides.json]
    SO --> G[#[test] generators<br/>payloads/requester/forward/types-check]
    G -->|rustfmt subprocess| OUT[checked-in generated files]
    OUT -->|ensure_files_contents| CHK{stale?}
```

- Generation is test-driven: the whole `codegen` module is `#[cfg(test)]`;
  generators render text, run external `rustfmt` (`$RUSTFMT`), and compare
  against checked-in files. Default check-only; `TELOXIDE_CODEGEN_WRITE`
  (presence-based — B4-D08) switches to write mode.
- `serde_multipart` serializes payloads into form parts; attachments are
  collected by hand-written/macro traversal (`MultipartPayload`) in payload
  order after serialization initializes attach ids.

## Invariants and gaps

- Wire invariant (runbook): exactly one form part per `attach://` id —
  violated for post-init clones (B4-D03, pinned by test) and never verified
  at runtime (B4-D04).
- No size/count limits before materialization (B4-D02; same root as B1-D09).
- Schema-check blind spots are pinned as passing tests (B4-D05): string-enum
  loss, integer ranges, bool requiredness, union membership unchecked.
- `self_check` is a read-only runtime reconciliation (`getMe`/`getWebhookInfo`
  vs declared expectations), not a codegen check.

## Defects

B4-D01…D15 — see [defect registry](../defects.md). Review running.
