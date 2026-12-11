# Async runtime audit

This is an advisory audit, independent of the required CI checks. The
workflow uses the same pinned nightly as CI and does not add runtime
dependencies or change the public API.

Run the textual inventory locally with `bash tools/audit-async-candidates.sh`.
Use the workflow's Clippy commands for compiler-backed diagnostics.
Do not interpret an empty inventory or a clean Clippy run as evidence
that the concurrency invariants hold.

## Review checklist

| Risk | Required evidence beyond the inventory |
| --- | --- |
| Blocking in async | Trace the call to its execution context; verify offloading and bounded blocking concurrency. |
| Lock order inversion | Build a lock acquisition graph, including calls across functions and guards live across awaits. Model any uncertain ordering with Loom or deterministic concurrent tests. |
| Unbounded spawn | Identify the admission limit and how permits are retained until tasks finish; test overload and shutdown. |
| Detached tasks | Establish task ownership, join/abort behavior, error handling and shutdown behavior. Intentional background tasks need an explicit lifecycle contract. |
| Cancellation-unsafe select | Identify losing branches and partially completed operations; verify cancellation/restart at each suspension boundary with deterministic tests. |
| Unbounded queues | Identify all producers, consumers, capacity/backpressure and overload behavior; test stalled consumers and verify bounded memory or explicitly documented policy. |

For runtime investigations, instrument a representative downstream
application using [Tokio Console](https://github.com/tokio-rs/console)
and inspect self-wakes, lost-waker, never-yielded and large-future
warnings. Console observes executed tasks, not all possible schedules.
Use [Loom](https://github.com/tokio-rs/loom) for small models using
Loom synchronization primitives and `tokio-test` or Tokio's paused
clock for deterministic async behavior where appropriate.

## Follow-up compiler lint design

The candidate inventory is deliberately not a replacement for a typed
HIR/MIR pass. A custom implementation must resolve call targets rather
than match names, distinguish sync/async execution contexts, track
guards and task handles across control flow, and account for macro
expansion. Cancellation and queue bounds require explicit API contracts
or interprocedural evidence. Report unknown cases separately; do not
classify a missing proof as a confirmed defect.

Each new lint needs positive and negative fixtures (including aliases,
macros, intentional detach/offload, bounded admission and safe
cancellation), a pinned toolchain and a reproducible run before it can
be made a required check.
