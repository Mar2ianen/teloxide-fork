# Dispatching — Dispatcher, handlers, dialogue lifecycle

Evidence: batch [B5](../batches/B5-teloxide-dispatching.md) at `00e24f93`
(batch ran dispatching lib tests — 42 passed/1 ignored, 49 with `macros`,
33 dispatcher tests with `update-queue-limit`, 7 with `tracing`, and
dialogue/dialogue_atomic integration tests — all PASS). Independent review
running against the rebased base `60ef6e74`.

## Architecture

```mermaid
sequenceDiagram
    participant L as UpdateListener
    participant D as Dispatcher loop
    participant W as Per-key worker
    participant H as Handler (dptree)
    participant S as Dialogue storage
    L->>D: Update stream
    D->>W: enqueue by distribution key (per-key FIFO)
    W->>H: invoke with DependencyMap injection
    H->>S: load/save dialogue (enter/get_or_default)
    H-->>W: Ok / Err / panic
    W-->>D: completion -> error policy if Err
    Note over D: shutdown: stop token -> drain -> Idle
```

Lifecycle state machine (`ShutdownToken`): `Idle → Running → ShuttingDown →
Idle`. Contracts found by B5: per-key FIFO by distribution key, at-most-once
per admission without dedupe, backpressure via bounded worker queues, panic
containment in handlers, graceful shutdown via stop token + drain.

## Key risks (verified in source by batch; spot-checks by coordinator)

- **B5-D01 (high)**: total concurrency unbounded by default
  (`for_each_concurrent(None)` at `dispatcher.rs:1176` on `60ef6e74`); the
  global bound is the opt-in `update-queue-limit` feature, not in `full`.
- **B5-D04 / B6-D08**: cancelling the dispatch future bricks the Dispatcher
  (token never returns to Idle; re-dispatch panics) and leaks detached workers.
- **B5-D03**: no handler timeout and no shutdown grace bound — one stuck
  handler stalls its key, then the loop, then shutdown.
- **B5-D07**: ordering guarantees silently require the custom distribution key
  to match the dialogue key.

## Features

`update-queue-limit` (opt-in global bound), `macros` (BotCommands integration),
`ctrlc_handler`, `tracing`, storage features forwarded to teloxide-storage.
B5-D16: cloudflare/turso storage features exist without teloxide re-exports.

## Defects

B5-D01…D18 — see [candidate dossiers](../candidates.md) (class, repro,
contract, fix proposals, impact per candidate).
