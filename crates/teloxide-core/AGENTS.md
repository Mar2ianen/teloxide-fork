# teloxide-core — Bot API and transport

Inherit the root [AGENTS.md](../../AGENTS.md). This crate owns Telegram Bot API bindings and low-level request/transport semantics. Follow the [Bot API](../../docs/development/bot-api.md), [wire](../../docs/development/wire.md), [compatibility](../../docs/development/compatibility.md) and [verification](../../docs/development/verification.md) runbooks.

## Ownership
- Own typed Telegram objects, IDs, wire codecs, payload generation, requester interfaces/adaptors, HTTP transport, multipart, errors and outbound scheduling.
- Keep core usable without `teloxide`, its dispatcher, dialogue storage, application handlers or proc macros. Never introduce a reverse runtime dependency.
- Shared Bot API semantics belong here; framework helpers consume these primitives rather than duplicate them. Do not move application policy into core merely because it can be generalized.
- generation input is the canonical JSON IR (`src/codegen/bot_api_ir.json`, reproduced by the DOM lane in `tools/bot-api-dom/`); `schema.ron` no longer exists; the legacy `custom_v2.json` mirror survives only as a historical snapshot for pinned drift comparisons. The exact target-version official contract remains authoritative. Regenerate requester/adaptor fan-out from sources.
- Preserve low-level access, optional feature behavior, stable/MSRV support, TLS selection and upstream compatibility. Do not make optional framework infrastructure mandatory.
- Reuse existing Serde, reqwest and Tokio APIs; no general-purpose replacement parser, transport stack, scheduler or dependency changes outside authorized scope.

## Validation
- Compare public API and behavior against the applicable `core-v*` published release SHA. Check framework reexports, feature forwarding and downstream consumers when core changes.
- For wire changes test actual emitted requests, malformed/unknown inputs and preservation promises. For stateful transport use deterministic integration tests and resource measurements.
- Prove changed pure wire/offset/ownership/scheduling rules in Lean with source-linked evidence; document external effects and test them separately.
- Read applicable nested instructions in `src/types`, `src/net`, `src/outbound`, `src/codegen`, `src/serde_multipart` and `lean`, including when only a caller is edited. Changes to requests, payloads, bot or adaptors also require the Bot API and wire runbooks.

## Feature and packaging boundary
- Apply the [engineering practices](../../docs/development/engineering-practices.md) for additive feature behavior, public API-level tests and package preflight. Compare core and facade users when features unify transitively. A new compile-time feature must not silently enable a new runtime policy. Keep known upstream exceptions documented and compare against release.
