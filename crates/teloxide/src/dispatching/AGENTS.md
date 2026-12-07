# Dispatching and handler routing

Inherit root and framework instructions. Dialogue/storage has its own nested policy.

- Own handler routing, update distribution, filter combinators, dependency injection, handler descriptions and dispatch lifecycle. Reuse dptree and canonical core `Update`/`Message` getters; do not implement parallel wire classification or scheduler.
- Preserve filter selection and injected values, handler precedence, per-key ordering/concurrency and delivery/shutdown semantics. Never treat a quarantined or unsupported update as successfully handled merely to silence an error.
- Preserve bounded work, backpressure, cancellation and error reporting. Do not perform unnecessary deep clones, spawn unbounded tasks or introduce hidden global locks. Avoid leaking update content through traces.
- Validate actual handler selection, injection, fallbacks and errors, including optional and unknown input, concurrency and cancellation. Compare public extension traits and observable routing against the released framework. Test feature-dependent behavior and real downstream examples.
- Formalize changed pure routing, selection or state-transition rules in Lean; do not imply that a pure policy proof proves async execution or dptree internals. Test the runtime boundary.

- When changing scheduling or partitioning, specify which updates conflict and verify that ordering keys protect the same shared state keys used by handlers/storage. Test missing keys and overlapping groups/users/chats where relevant; do not promise global ordering or introduce multi-key locks without authorized design. Keep independent keys concurrent under existing contracts.
