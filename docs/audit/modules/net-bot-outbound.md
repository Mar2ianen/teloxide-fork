# Transport (`net`), `Bot` client and outbound scheduler

Evidence: batch [B3](../batches/B3-core-net-bot-outbound.md) at `00e24f93`
(19,774 lines read; tests inventoried by grep, NOT RUN by the batch). No
`unsafe` in scope (crate `#![forbid(unsafe_code)]`).

## Architecture

Four layers (details + diagrams in B3):

1. **Transport**: cloneable `Bot` handle (`Arc<str>` token, `Arc<Url>`,
   `reqwest::Client`); generated `Requester` impl in `bot/api.rs` builds
   `JsonRequest`/`MultipartRequest`; responses read whole into `String` and
   parsed as untagged `TelegramResponse<T>` inside `stacker::maybe_grow`
   (2 MiB red zone / 8 MiB growth); `Vec<Update>` parsed per-update for
   quarantine. No transport retry: any 5xx sleeps a fixed 10 s, then the body
   is read anyway.
2. **Pure scheduler** (`outbound/scheduler.rs`): deterministic time-parameterized
   state machine over jobs with scope/class/priority/weight; admission checks
   window reservations, penalties and rolling windows; a blocked candidate
   reserves its first blocking window and later consumers park FIFO behind it;
   aging boosts effective priority (+1 per quantum, capped).
3. **Actor**: Tokio task owning scheduler state; bounded acquire channel
   (fail-fast `QueueFull`) plus unbounded lifecycle channel so synchronous
   `Drop` completions never block; cancellation linearized via shared
   `Arc<AtomicU8>` token.
4. **Adaptor + outbox**: `Outbound<R>` wraps any `Requester`, acquires a permit,
   calls `permit.start()` before constructing the inner request, completes
   exactly once; never retries. Durable outbox: lease-fenced `OutboxStore`,
   at-least-once delivery documented, no exactly-once claim anywhere.

```mermaid
stateDiagram-v2
    [*] --> ReadyCandidate: enqueue immediate
    ReadyCandidate --> GrantedInFlight: grant_ready (budget debited)
    ReadyCandidate --> Blocked: window/penalty blocks
    ReadyCandidate --> ReservedParked: active reservation on window
    Blocked --> ReadyCandidate: promote / refund re-arm
    ReservedParked --> ReadyCandidate: promote_reservations (one head per tick)
    GrantedInFlight --> Completed: Success / Failed / RetryAfter
    GrantedInFlight --> BudgetRefunded: NoRequest completion only
```

## Key contracts

- One enqueue ⇒ at most one permit; FIFO within effective priority and strictly
  FIFO inside an ordering lane. Rolling budget debited at grant, refunded only
  on explicit `NoRequest`; permit drop reports `CancelledAfterGrant`, no refund.
- Scheduler never retries; retry policy is the caller's. `RetryAfter` deadline
  anchored at `penalty_observed_at + duration` so late processing cannot extend
  a freeze.
- `is_api_error()` is true only for definite server answers
  (`Api`/`RetryAfter`/`MigrateToChatId`) — the documented guard against replaying
  ambiguous network failures. B3-D07: `OutboundRequestError` drops this.

## Defects

B3-D01…D17 (1 high, 6 medium, 10 low) — see [defect registry](../defects.md).
Headline: **B3-D01** — parked jobs can stall indefinitely while the actor sleeps
~365 days (mechanism spot-verified by coordinator at `scheduler.rs:1362-1366`,
`BLOCKED_FOREVER_DELAY` at `scheduler.rs:41`); **B3-D02** — reservation
succession violates FIFO, with the wrong order (`[0,1,3,2]`) currently pinned
by a test.
