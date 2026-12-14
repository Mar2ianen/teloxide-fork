# Update listeners, REPL, sugar, utils, drafter

Evidence: batch [B6](../batches/B6-teloxide-listeners-utils.md) at `00e24f93`
(read-only audit; its tests were NOT RUN by the batch).

## Architecture

- `UpdateListener` (`update_listeners.rs:59-94`): `stop_token()` +
  `hint_allowed_updates()` over an `AsUpdateStream` supertrait. Implementations:
  `Polling<B>` (long polling via `Requester::get_updates`) and the axum webhook
  listener (a `StatefulListener` over a bounded `mpsc::ReceiverStream`, default 256).
- Polling acknowledgement watermark advances only when an update is *yielded* to
  the consumer, not when buffered; the initial drop is consumed before dispatch
  and re-armed only on explicit API reject; `allowed_updates` is retried until
  first success; stop is per-generation; shutdown issues
  `get_updates(limit=1, timeout=0)` acknowledgement.
- Webhook acknowledgement = enqueue into the bounded queue (401/400/422/503 by
  case); quarantine applies at exactly one valid `update_id`.
- REPLs are thin `Dispatcher` wrappers with ctrlc handling. Sugar adds blanket
  extension traits; its only stateful piece is Star-transaction pagination.
- Drafter: `DraftSink` → shared source (latest-wins `ReplacePreview` or accumulator)
  → single Tokio worker (mpsc capacity 16) → Telegram backend → limiter
  (in-process or core-outbound). Terminal ops are serialized commands on the worker.

```mermaid
sequenceDiagram
    participant TG as Telegram
    participant P as PollingStream / axum webhook
    participant D as Dispatcher
    participant H as Handler (+ optional Drafter worker)
    TG->>P: Update stream
    P->>D: Result&lt;Update, Err&gt; items
    D->>H: dispatch (errors to error handler, loop continues)
    H-->>D: done / error
    D->>P: stop token on shutdown, drain to None
```

## Contracts worth quoting

- Webhook secret check: `secret_header != secret` → 401 — but if the configured
  secret is `None`, the comparison passes for any request (B6-D01, medium;
  verified at `axum.rs:325-328`). Comparison is not constant-time (B6-D02, FIXME
  in source).
- `hint_allowed_updates` diverges: polling silently overwrites, webhooks ignore
  it entirely (B6-D07).
- Cancelling a dispatch future leaves `ShutdownToken` non-`Idle`; re-dispatch
  then panics (B6-D08, `utils/shutdown_token.rs:138-163`).

## Defects

B6-D01…D13 — see [defect registry](../defects.md). No `unsafe` in scope
(crate-level `#![forbid(unsafe_code)]`).
