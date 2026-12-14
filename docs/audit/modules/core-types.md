# teloxide-core types — Bot API object model

Evidence: batch [B1](../batches/B1-core-types.md) (237 files read; batch ran
`cargo test -p teloxide-core --lib -- types::` → 405 passed, 1 ignored).
Coordinator re-verified key probes on `60ef6e74` (29 tagged-enum files,
Unknown in 4; `tme_url` unwrap present). Independent review running.

## Architecture

- 464 structs / 82 enums mirror the Bot API 10.5 object graph. Most types are
  codegen-derived from the canonical JSON IR
  (`codegen/bot_api_ir.json`); policies (UTF-16 offsets, wire dispatch,
  unique-key JSON) are hand-written.
- Serialization: derived serde with `skip_serializing_none`; manual dispatch
  (`MessageKind`/`UpdateKind`/`MediaKind`) buffers via `UniqueJsonValue`
  (duplicate-key rejecting) then `serde_json::from_value`.
- UTF-16 entity offsets are handled correctly (scalar-boundary aware parsers,
  checked/lossy variants, oracle + property tests; Lean-proved under
  `strictlyIncreasing` precondition — see [formal-ci.md](formal-ci.md)).

```mermaid
flowchart LR
    IR[bot_api_ir.json] --> CG[codegen tests]
    CG --> T[types/** structs+enums]
    W[wire JSON] --> UQ[UniqueJsonValue dispatch]
    UQ --> MK[MessageKind]
    UQ --> UK[UpdateKind]
    UK -->|unknown tag| ER[Error(Value) preserved]
    T --> S[serde out]
```

## Key contracts and gaps

- Unknown-data handling has four inconsistent tiers (B1-D01…D03): only
  `MessageEntityKind` has an `#[serde(other)]` fallback among 35 tagged enums;
  unknown fields are dropped by derived structs; duplicate-key rejection is
  path-dependent.
- Numeric ranges: strict for `Percentage`/`Rgb`, doc-only elsewhere (B1-D04)
  — opposite failure modes for incoming server data.
- `InputFile` shared-reader path buffers unboundedly (B1-D09 = B4-D02 root);
  attach-id instability across pre-init clones (B1-D10, cf. B4-D03).

## Defects

B1-D01…D23 — see [defect registry](../defects.md); dossiers being backfilled
in `candidates.md`. No `unsafe` in scope.
