# Payloads, requests and adaptors (teloxide-core)

Evidence: batch [B2](../batches/B2-core-payloads-requests.md) (batch PASS:
filtered lib tests 49 passed; codegen-drift tests 4 passed; integration
`adaptor_forwarding_equivalence`/`cache_me_invalidation`/`cache_me_concurrent`/
`keyboard_style_validation`/`timeout_hint_contract` — 34 passed).

## Architecture

```mermaid
flowchart LR
    P[Payload structs<br/>205 methods] --> R[Request trait<br/>JsonRequest / MultipartRequest]
    R --> B[Bot Requester impl<br/>bot/api.rs generated]
    B --> A[Adaptors: CacheMe / Throttle / Trace / Erased / DefaultParseMode]
    A --> N[net transport]
    V[Validate trait<br/>24/205 payloads hooked] -.-> R
```

- Payloads are codegen-derived (`payloads/**`), each implementing `Payload`
  with a `ResponseType`; `Bot::method()` assoc types choose JSON vs multipart
  encoding. Adaptors wrap any `Requester` and forward the full method surface.
- Validation (`requests/validation.rs`) is hook-based: only ephemeral/rich/
  draft/inline families carry schema hooks today (B2-D04).

## Key contracts and gaps

- **B2-D01 (high)**: two payloads declared `MultipartPayload` but `Bot` mapped
  them to JSON — dangling `attach://`. On `60ef6e74` ReplaceStickerInSet is
  fixed; EditEphemeralMessageMedia remains JSON (coordinator-verified).
- `send_ref` no-copy contract violated by `DefaultParseMode` cloning (B2-D02,
  reverified present).
- `ErasedRequester` triple-enumerates 205 methods and is never Send/Sync
  (B2-D06).

## Defects

B2-D01…D14 — see [candidate dossiers](../candidates.md). Review running.
