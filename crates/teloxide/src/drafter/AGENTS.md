# Drafter: optional application runtime layer

Inherit root and framework instructions. Read core outbound policy for changes that cross delivery boundaries.

- Own draft/update orchestration, its state machine, backend abstraction, source lifecycle and draft-specific limiter/observer behavior. Reuse the canonical core outbound layer for request delivery; do not create a competing transport scheduler or retry mechanism.
- Preserve draft ordering, finalization, cancellation, terminal states, error propagation and bounded pending work. Do not introduce hidden network calls, indefinite loops or new global caches.
- Distinguish draft-local transitions from confirmed Telegram effects. Do not assume a timed-out request had no effect or retry non-idempotent operations blindly.
- Keep this layer opt-in via existing feature boundaries. No drafter-specific semantics in core without authorized cross-crate design.
- Test the actual state machine with fake clock/backend, limiter boundaries, event order, failures, cancellation, shutdown and interaction with outbound. Compare released public behavior and benchmark relevant resource costs.
- Prove changed pure state/limiter/transition invariants in Lean; runtime and delivery effects need separate integration evidence.
