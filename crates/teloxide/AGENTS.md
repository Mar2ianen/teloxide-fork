# teloxide — application framework

Inherit the root [AGENTS.md](../../AGENTS.md). This crate owns application-facing orchestration above `teloxide-core`. Read [wire](../../docs/development/wire.md), [compatibility](../../docs/development/compatibility.md) and [verification](../../docs/development/verification.md).

## Ownership
- Own dispatching, filters, handlers, dialogue/storage, polling and webhooks, command ergonomics, rich-text rendering, drafter, REPLs and lifecycle utilities.
- Consume canonical core types, getters, Bot API requests and outbound scheduler; do not shadow or vendor their behavior. A core defect belongs to core, even if discovered in framework code.
- Keep high-level conveniences optional; do not force storage, rendering, webhooks or other runtime facilities on consumers that do not enable them.
- Preserve the semantics of public reexports, Cargo feature forwarding and documented compatibility aliases. Check `teloxide-macros` generated code as a downstream consumer.
- Use existing dptree, Tokio and storage abstractions; avoid parallel handler engines, retry layers and caches without approval. Applications own their business rules.

## Validation
- Compare public API and observable behavior against the applicable `v*` published release SHA, including reexports, enabled features and examples. Test actual framework behavior, not only core types.
- Test cancellation, graceful shutdown, ordering, delivery, backpressure, storage failures, rendering and error boundaries when affected. Use fake transport/clock where existing facilities permit; real DB tests for backend-specific semantics.
- Prove changed pure policies and transitions in Lean; separate proof assumptions from external effects and verify those effects with integration tests.
- Read applicable nested instructions in `src/dispatching`, `src/dispatching/dialogue`, `src/update_listeners`, `src/drafter`, and `../teloxide-renderer/src/render`. Consult core instructions when modifying cross-crate contracts.

## Public framework behavior
- Test through the public facade, including actual handler/filter/command execution and emitted requests. Apply the [engineering practices](../../docs/development/engineering-practices.md) to deterministic test scenarios, supported feature combinations and public examples; do not create a second runtime or a full fake Telegram without authorization.
