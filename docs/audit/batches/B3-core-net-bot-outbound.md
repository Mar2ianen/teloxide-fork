# B3 — teloxide-core transport, Bot API client, outbound scheduler, errors

## Scope

Commit audited: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58` (verified with `git rev-parse HEAD` in the audit worktree).

Files fully read (19,774 lines including the two scoped `AGENTS.md` files):

- `crates/teloxide-core/src/net.rs` (193 lines), `net/download.rs` (165), `net/request.rs` (655), `net/telegram_response.rs` (74)
- `crates/teloxide-core/src/bot.rs` (394), `bot/api.rs` (2,508), `bot/download.rs` (145)
- `crates/teloxide-core/src/outbound/mod.rs` (36), `types.rs` (685), `classify.rs` (179), `observability.rs` (44), `scheduler.rs` (5,528), `scheduler/window.rs` (208), `actor.rs` (2,717), `adaptor.rs` (2,825), `outbox.rs` (1,957)
- `crates/teloxide-core/src/errors.rs` (1,229), `util.rs` (62), `lib.rs` (137), `prelude.rs` (9)

Tests in the scoped files and adjacent test area were inventoried by `grep` (not executed in this read-only audit). No files other than this report were edited.

Method: full source read of the scope, targeted `grep` for `unsafe`, `unwrap`/`expect`/`panic!`/`unreachable!`, channels/atomics/spawn/locks, `clone()`, unbounded channels, `temp_dir`, TODO/FIXME and test counts. Crate features were taken from `crates/teloxide-core/Cargo.toml`.

## Architecture

### Transport (`Bot` + `net`)

`Bot` is a cheaply cloneable handle: `Arc<str>` token, `Arc<Url>` API URL, and a `reqwest::Client` (`bot.rs:56-61`). `bot/api.rs` is the generated `Requester` implementation for `Bot`: every Telegram method constructs either a `JsonRequest<P>` or a `MultipartRequest<P>` wrapping a cloned `Bot` and a payload (`bot/api.rs:18-2472`). Two extra inherent methods, `edit_message_rich_text{,_inline}`, construct requests directly (`bot/api.rs:2474-2508`).

On `send()`, `Bot::execute_json` validates and serializes the payload to `Vec<u8>` eagerly, then `net::request_json` POSTs to `{api_url}/bot{token}/{method}` with `Inline` trimmed from the method name; `Bot::execute_multipart{,_ref}` instead renders a `reqwest::multipart::Form` (`bot.rs:247-351`, `net/request.rs:24-100`). Responses are read whole into a `String`, then parsed inside `stacker::maybe_grow` (2 MiB red zone / 8 MiB growth) as the untagged `TelegramResponse<T>` envelope (`net/telegram_response.rs:9-47`), except `Vec<Update>`, which is parsed per-update so one malformed update is quarantined instead of failing the batch (`net/request.rs:162-232`). There is no retry in the transport: `response_text` sleeps a fixed 10 s on any 5xx status and then reads the body anyway (`net/request.rs:20,135-140`).

Default client: connect timeout 5 s, total timeout 17 s, `tcp_nodelay` on (`net.rs:83-88`); `Bot::new`/`Bot::from_env` panic if client construction or env parsing fails (`bot.rs:71-157`). Downloads have two paths: HTTP streaming via `reqwest` chunks / `bytes_stream`, and a local-file copy when the API URL host is exactly `localhost`/`127.0.0.1`/`::1` and the `getFile` path is absolute (`bot/download.rs:28-92`, `net/download.rs:106-165`).

### Outbound scheduler

Four layers:

1. **Pure scheduler** (`scheduler.rs`, `scheduler/window.rs`): a deterministic, time-parameterized state machine. Jobs carry scope (global/chat/resource), class, priority `u8`, and weight. Admission checks, in order, active window reservations, global/class-global penalties and rolling windows, resource penalties, and chat/class-chat penalties and windows (`scheduler.rs:1780-1861`). Rolling windows debit at grant time and are refunded only on an explicit `NoRequest` completion (`scheduler/window.rs:12-55`, `scheduler.rs:2001-2039`). A blocked top candidate reserves its first blocking window; later consumers of that window are parked in a FIFO queue to prevent starvation by lighter traffic (`scheduler.rs:1596-1633`). Aging raises effective priority by 1 per quantum, capped at `max_boost`; construction requires `max_boost` to span the full priority range (`types.rs:446-461`, `scheduler.rs:442-454`).
2. **Actor** (`actor.rs`): a Tokio task owning `SchedulerState`. New acquires enter through a bounded mpsc channel of capacity `queue_capacity` (`try_send`, fail-fast `QueueFull`); cancel/complete/penalize/limits/snapshot/shutdown use a separate unbounded lifecycle channel so synchronous `Drop` completions never block (`actor.rs:9-21,231-257,391-442`). Cancellation before acceptance is linearized with an `Arc<AtomicU8>` token state shared between the acquire future and the actor (`actor.rs:121-133`). The actor drains up to 64 lifecycle commands, runs one admission pass, then sleeps until `next_deadline` (`actor.rs:990-994,1274-1371`).
3. **Adaptor** (`adaptor.rs`): `Outbound<R>` wraps any `Requester`; `ScheduledRequest` computes the hint from the final payload at send time (scope/class/priority/weight, with per-request overrides), acquires a permit, calls `permit.start()`, only then constructs/polls the inner request, and completes the permit with `Success` / explicit-scope `RetryAfter` / `Failed` under a completion barrier (`adaptor.rs:321-480`). The scheduler/adaptor never retry; retry policy stays with the caller.
4. **Durable outbox** (`outbox.rs`): `OutboxStore` trait (enqueue/claim/renew/begin-attempt/complete/reschedule/fail) with lease fencing by worker+token, an application `OutboxExecutor`, and a bounded worker (`FuturesUnordered`, max `max_in_flight`) that renews leases via a heartbeat while driving scheduler waits, store ops, and the executor (`outbox.rs:212-504`). Transient failures use exponential backoff capped at `transient_backoff_max`; `RetryAfter` reschedules after the reported duration; scheduler-unavailable failures reschedule after `scheduler_retry_delay` (`outbox.rs:526-674`). Delivery is documented at-least-once (`outbox.rs:9-12`). `InMemoryOutboxStore` is the reference/test store (`outbox.rs:677-1022`).

```mermaid
sequenceDiagram
    participant C as Caller
    participant A as ScheduledRequest/Outbound
    participant H as OutboundQueueHandle
    participant ACT as OutboundActor
    participant S as SchedulerState
    participant B as Bot::execute_*
    participant T as Telegram (reqwest)

    C->>A: send()/send_ref()
    A->>A: outbound_hint() on final payload + overrides
    A->>H: try_send Enqueue (bounded channel)
    H-->>ACT: OutboundCommand::Enqueue
    ACT->>S: enqueue (weight/coalesce/capacity checks)
    ACT->>C: acceptance oneshot (JobId)
    ACT->>S: grant_ready(now)
    S-->>ACT: Vec~Grant~
    ACT-->>C: OutboundPermit via waiter oneshot
    C->>ACT: Start (permit.start)
    C->>B: inner request send (post-grant only)
    B->>T: POST {api}/bot{token}/{method}
    T-->>B: HTTP response (5xx: sleep 10s, then read body)
    B->>B: deserialize TelegramResponse / quarantine bad updates
    B-->>C: Result~T, RequestError~
    C->>ACT: Complete (complete_and_await barrier)
    ACT->>S: complete (lane release, NoRequest refund, RetryAfter penalty)
    S-->>ACT: applied
    ACT-->>C: ack
```

```mermaid
stateDiagram-v2
    [*] --> PendingDelayed: enqueue with not_before
    [*] --> ReadyCandidate: enqueue immediate
    PendingDelayed --> ReadyCandidate: promote_delayed at deadline
    ReadyCandidate --> GrantedInFlight: grant_ready Pass (window debited)
    ReadyCandidate --> Blocked: window/penalty blocks (may reserve window)
    ReadyCandidate --> ReservedParked: active reservation on a window
    Blocked --> ReadyCandidate: promote_blocked / refund re-arm / set_limits
    ReservedParked --> ReadyCandidate: promote_reservations (one head per tick)
    Blocked --> BlockedForever: zero-capacity window (permanent node)
    GrantedInFlight --> LaneReleasedRunning: OrderedStart start()
    GrantedInFlight --> Completed: complete Success/Failed/RetryAfter
    GrantedInFlight --> Completed: permit dropped (CancelledAfterGrant)
    GrantedInFlight --> BudgetRefunded: complete NoRequest
    PendingDelayed --> CancelledOrSuperseded: cancel / latest-wins replace
    ReadyCandidate --> CancelledOrSuperseded: cancel / latest-wins replace
    Blocked --> CancelledOrSuperseded: cancel (reservation released)
    ReservedParked --> CancelledOrSuperseded: cancel
```

### Errors

`RequestError` has 8 variants: `Validation`, `Api(ApiError)`, `MigrateToChatId`, `RetryAfter`, `Network(Arc<reqwest::Error>)`, `InvalidJson{source, raw}`, `Io(Arc<io::Error>)`, `Serialization` (`errors.rs:12-62`). `Network` values created through `From<reqwest::Error>` pass through `hide_token`, which rewrites the token segment of the URL to `token:redacted` or drops the URL entirely (`errors.rs:899-965`). `InvalidJson` redacts the raw body from `Display`/`Debug`/`source()` but retains it in a public field (`errors.rs:41-49,64-130`). `ApiError` is an `#[non_exhaustive]` string-matched enum with ~70 known descriptions plus `Unknown(String)` (`errors.rs:273-871`). `AsResponseParameters::is_api_error()` is true only for `Api`/`RetryAfter`/`MigrateToChatId` — i.e. a definite server answer — which is the documented guard against replaying ambiguous network failures (`errors.rs:163-201`).

### Features / targets

`reqwest` is used with `default-features = false` and features `json`, `stream`, `multipart`; TLS comes from `native-tls` (default) or `rustls`/`rustls-native-roots` (`Cargo.toml:20-68`). There is no `unsafe` in scope: the crate has `#![forbid(unsafe_code)]` (`lib.rs:79`) and `grep unsafe` over the scoped tree finds only that line. The `workers` feature (Emscripten) switches the client builder to host-Fetch (no connect timeout, per-request 17 s timeout), wraps execution in `spawn_local` under `tokio::time::timeout`, and uses `bytes_stream` for downloads (`net.rs:82-101`, `net/request.rs:102-133`, `net/download.rs:153-154`). The outbound module has no target `cfg` at all; its only OS-resource use is a `std::thread` for the observer consumer (`actor.rs:1183-1205`).

## Contracts & invariants

- One enqueue yields at most one permit; FIFO within an effective priority and strictly FIFO inside an ordering lane regardless of priority (`scheduler.rs:7-13`).
- Rolling-window budget is debited at grant and refunded only on explicit `NoRequest` (`scheduler.rs:15-16`, `scheduler/window.rs:12-13`); dropping a permit reports `CancelledAfterGrant` and does not refund (`actor.rs:947-960`).
- The scheduler records `RetryAfter` penalties (scope explicit in the completion) and never retries requests itself (`scheduler.rs:17-19`, `types.rs:415-444`).
- A job whose weight exceeds any positive applicable window is rejected at enqueue; a zero-capacity window is an explicit pause until `set_limits` (`scheduler.rs:24-25,566-621`).
- `queue_capacity` bounds pending jobs; a latest-wins replacement that does not grow the backlog is admitted even at capacity, inherits queue position and (for ready jobs) scheduling age (`scheduler.rs:659-665,672-682`).
- A `RetryAfter` deadline is anchored at `penalty_observed_at + duration`, so late actor processing cannot extend a freeze (`scheduler.rs:1955-1961`, `actor.rs:168-181`).
- Cancellation is linearized by the shared token state: `PENDING`/`ACCEPTED` → `CANCELLED` races actor acceptance, and a grant delivered to a dropped acquire future self-completes as cancelled (`actor.rs:121-133,401-442,709-723,1222-1241`).
- The adaptor executes the inner request only after the grant, marks `start()` before constructing/polling it, and completes the permit exactly once on every path (`adaptor.rs:395-404,463-480`).
- A malformed `getUpdates` item is quarantined only when it has exactly one trustworthy `update_id`; otherwise the whole response fails closed (`net/request.rs:218-231`).
- Outbox leases fence on worker+token; stores must check current expiry independently and never compare the whole lease struct (`outbox.rs:63-75`). `begin_attempt` increments the attempt counter immediately before the executor runs; claim/scheduler retries do not (`outbox.rs:244-252,566-588`).
- Observer callbacks run on a dedicated thread behind a bounded (256) channel; a slow observer drops events and a panic is isolated and logged (`observability.rs:5-36`, `actor.rs:1022-1026,1188-1202`).
- `Bot::set_api_url` rejects cannot-be-a-base URLs at configuration time so `method_url`/`file_url` path-segment appends cannot panic per request (`bot.rs:204-211`, `net.rs:103-132`).

## Defects

### B3-D01 — Parked (reserved) jobs can stall indefinitely in an idle queue

- Severity: **High**
- Evidence: `scheduler.rs:1366-1408` (`promote_reservations` pops exactly one parked head per reservation per tick), `scheduler.rs:1442-1471` (`rearm_reservations` sets `reservation.until = until.max(now)`, which is `now` when the next parked head already fits), `scheduler.rs:2350-2359` (`next_deadline` considers a reservation only when `until > now` and otherwise returns `ExternalEvent`), `actor.rs:1250-1272` (single admission pass per wake, then parks the timer ~365 days on `ExternalEvent`).
- Fact: with the reservation expired, one head promoted and granted, further parked heads that fit the residual window are left in the reservation queue with `until == now`; `next_deadline` reports `ExternalEvent`, so nothing wakes the actor. The affected jobs are granted only when an unrelated enqueue/completion/limits command arrives. Concrete trace: global window 10/60 s filled by 9 weight-1 grants; a weight-2 job blocks and reserves the window; two weight-1 jobs park behind it; at expiry the first parked job and the owner grant (residual capacity remains), leaving the second parked job admissible but unscheduled forever in an idle queue.
- Recommendation: make `next_deadline` return `SchedulerWakeup::Immediate` when a reservation with `until <= now` still has a live queued head, or loop `grant_ready` in the actor until the wakeup is `At`/`ExternalEvent`. Add an actor-level regression test with the trace above and no completing permits.

### B3-D02 — FIFO within an effective priority is violated by reservation succession

- Severity: **Medium**
- Evidence: the documented invariant is “FIFO within the same effective priority” at `scheduler.rs:10`; the pinned production trace at `scheduler.rs:5381-5430` asserts grants `[0, 1, 3, 2]` against the oracle’s `[0, 1, 2, 3]`. Mechanism: `promote_reservations` promotes the parked head, the promoted head is re-parked behind later entries when the rearmed hold is active (`scheduler.rs:1618-1632`), i.e. job 2 is re-queued behind job 3.
- Recommendation: preserve parked-queue order across promotion (promoted head keeps front position until granted or cancelled), fix `bounded_model_reservation_succession_inverts_fifo` to assert the documented order, or explicitly amend the contract in `scheduler.rs:7-32` and `types.rs:13-17` if the inversion is accepted.

### B3-D03 — Actor panics are swallowed silently; extreme durations can overflow `Instant`

- Severity: **Medium**
- Evidence: the whole actor loop runs under `catch_unwind` with no logging of the panic payload (`actor.rs:1278-1371`); contrast the observer thread, which logs (`actor.rs:1191-1202`). Panic sources reachable from public config: `at + self.window` with an unbounded user window (`scheduler/window.rs:85-97`), `penalty_observed_at + duration` (`scheduler.rs:2040-2044`), `self.now() + duration` in penalize handling (`actor.rs:1162-1165`), `now + BLOCKED_FOREVER_DELAY` (`scheduler.rs:1616`), and `ready_at + Duration::from_nanos(...)` after truncating `quantum.as_nanos()` to `u64` (`scheduler.rs:1027-1029`). Construction validation checks only non-zero window/quantum (`scheduler.rs:426-454`). Internal invariants are also enforced with `expect(...)` throughout the scheduler (e.g. `scheduler.rs:706,998,1154,1677,1875-1880`) and a lane-mode mismatch is only a `debug_assert` (`scheduler.rs:1184`).
- Impact: a misconfigured huge window/quantum/duration kills the queue task; waiters resolve `Closed` with no diagnostic anywhere, and permits in flight lose their completions silently.
- Recommendation: bound-check durations/windows at construction and `set_limits` (reject overflow-prone values), use `checked_add`/`saturating` arithmetic for deadlines, promote the lane-mode check to a hard error, and `log::error!` the panic payload in the actor’s `catch_unwind` handler before returning.

### B3-D04 — HTTP responses are materialized unbounded into memory

- Severity: **Medium**
- Evidence: `response_text` calls `response.text().await?` with no size bound (`net/request.rs:135-140`); the full `String` is retained through deserialization and, on parse failure, moved into `InvalidJson.raw: Box<str>` (`net/request.rs:153-160`, `errors.rs:41-49`).
- Impact: a large or hostile response (compromised proxy/custom local API server) is fully buffered before any limit applies; the retained raw body also makes `RequestError: Clone` deep-copy the body.
- Recommendation: pre-check `Content-Length` and read the body through a bounded reader that errors above a configured cap; truncate or hash `InvalidJson.raw` instead of retaining the whole body.

### B3-D05 — Any 5xx response sleeps 10 s before its body is read; HTTP status and `error_code` are otherwise discarded

- Severity: **Medium**
- Evidence: `DELAY_ON_SERVER_ERROR = 10s` applied in `response_text` before `response.text()` (`net/request.rs:20,135-140`); no retry follows the sleep. The Telegram `error_code` field is commented out and ignored (`net/telegram_response.rs:28-32`), and when `parameters` are present the `ApiError` description is dropped entirely in favour of `RetryAfter`/`MigrateToChatId` (`net/telegram_response.rs:40-44`). On the workers path the sleep also consumes the 17 s request budget (`net/request.rs:119-125`).
- Impact: definitive 5xx error envelopes are delayed by 10 s while the connection is held; cancelling during the sleep discards an already-received response head, so the caller sees a cancellation instead of a definite server answer. Proxy HTML errors surface only as `InvalidJson`.
- Recommendation: remove the fixed sleep (or apply it only where a documented Telegram behaviour requires it), and preserve status/`error_code` at least in sanitized diagnostics.

### B3-D06 — The 17 s default total timeout governs downloads/uploads/long-polls; per-payload `timeout_hint` is plumbed and then discarded

- Severity: **Medium**
- Evidence: default client total timeout 17 s (`net.rs:83-88`); `Bot::execute_*` computes and passes `payload.timeout_hint()` (`bot.rs:259-285,299-317,332-350`); both `net::request_json` and `net::request_multipart` bind it as `_timeout_hint` and state it is intentionally not applied (`net/request.rs:30,52-59,68,92-99`). The contract test area pins client-timeout-governs behaviour (`crates/teloxide-core/tests/timeout_hint_contract.rs:2,78-186`).
- Impact: with a default `Bot`, any operation whose transfer itself exceeds 17 s (large upload/download, `getUpdates` long-poll above 17 s) fails with a network timeout even though the payload asked for a longer hint; the hint parameter is dead plumbing through three call sites.
- Recommendation: apply `max(client_timeout, hint)` per request (at minimum for downloads and `getUpdates`), or remove the hint plumbing and document that custom clients are mandatory for long transfers/long-polls.

### B3-D07 — `OutboundRequestError` loses the error source chain and the `is_api_error` safety classification

- Severity: **Medium**
- Evidence: `source()` returns `None` for `Inner` (`adaptor.rs:81-92`, documented as a `'static`-bound trade-off); the `AsResponseParameters` impl forwards `response_parameters()` but does not override `is_api_error`, so the trait default `false` applies (`adaptor.rs:94-103`, `errors.rs:170-172`), unlike `RequestError` which reports definite server answers (`errors.rs:189-192`).
- Impact: downstream retry logic using `is_api_error()` (whose purpose — never replay a lost response to a destructive request, `errors.rs:166-169`) cannot distinguish a safe-to-retry API rejection from an ambiguous network failure when the request went through `Outbound`; `std::error::Error` chains/`anyhow` lose the inner error entirely.
- Recommendation: override `is_api_error()` to delegate to the inner error, and provide a `source()` impl for the `E: 'static` case (split impl blocks).

### B3-D08 — Backpressure bound is weaker than documented: unbounded lifecycle channel and up to 2× queue capacity of pending work

- Severity: **Low**
- Evidence: lifecycle commands use `mpsc::unbounded_channel()` (`actor.rs:256-257`) while the enqueue channel capacity and the scheduler backlog are each `queue_capacity` (`actor.rs:256`, `scheduler.rs:663-665`); public `penalize`/`snapshot`/`limits`/`shutdown` send into the unbounded channel without admission (`actor.rs:501-524`). Drop-based permit completions genuinely need a non-blocking path (`actor.rs:947-960`), but one-shot commands do not.
- Impact: up to ~2× `queue_capacity` pending jobs can exist transiently (channel + scheduler), and a caller looping `penalize`/`snapshot` grows actor memory without bound (actor drains at most 64 lifecycle commands per iteration, `actor.rs:994,1302-1315`).
- Recommendation: use a bounded lifecycle channel for request/response commands (or `try_send` with drop for fire-and-forget), keeping completions on their own bounded-by-permits path; document the effective pending bound as channel + backlog.

### B3-D09 — `InMemoryOutboxStore` retains every record forever and scans/sorts all records per claim

- Severity: **Low**
- Evidence: records and the idempotency index are plain `HashMap`s with no eviction (`outbox.rs:686-694`); `claim_due` resets expired leases by scanning all records, collects and sorts all due ids, and clones key/payload/metadata per claimed record (`outbox.rs:859-920`). The store is documented for “deterministic tests, examples and small applications” (`outbox.rs:677-679`).
- Recommendation: state an explicit retention bound in the docs (or add optional eviction of terminal records), and index pending records by `available_at` instead of a full scan+sort per poll.

### B3-D10 — Outbox scheduler-unavailable reschedules have no attempt budget (indefinite redelivery loop)

- Severity: **Low**
- Evidence: `QueueFull`/`Closed`/`Superseded` acquire failures go to `retry_or_fail` with `attempt_before_start` (`outbox.rs:529-563`); exhaustion is checked only against the delivery `attempt` counter, which is incremented solely by `begin_attempt` (`outbox.rs:566-581,640-663`). `claim_count` increments per claim and is never checked for exhaustion (`outbox.rs:899`). `run_until` loops claim→reschedule at `poll_interval + scheduler_retry_delay` cadence (`outbox.rs:481-504`).
- Impact: a record that can never be admitted (e.g. permanently closed/full queue) is reclaimed and rescheduled forever; only the configurable delay bounds the churn.
- Recommendation: count consecutive scheduler-unavailable reschedules (or check `claim_count`) against a dead-letter threshold, or document that operators must retire poison records manually.

### B3-D11 — Token redaction has gaps outside the `From<reqwest::Error>` path

- Severity: **Low**
- Evidence: sanitization happens only in the two `From` impls and the `Bot` download-stream wrapper (`errors.rs:899-915`, `bot/download.rs:58`); the public free function `net::download_file_stream` returns raw `reqwest::Result<Bytes>` items whose errors carry the token URL (`net/download.rs:145-165`, re-exported at `net.rs:6`). The `Network` variants are public and constructible with unsanitized errors despite the “must not be created except by the From impl” note (`errors.rs:32-33,152-161`). `hide_token` itself has no tests in scope (`grep hide_token` finds only the four production uses).
- Recommendation: run the stream items through `hide_token` inside `net::download_file_stream`, seal or document the `Network` constructors, and add unit tests for `hide_token` (prefixed API URLs, short/nonstandard secrets, file URLs).

### B3-D12 — Error-source loss at the outbox worker boundary

- Severity: **Low**
- Evidence: `OutboxWorkerError<E>` implements `Display` by interpolating the store error but the manual `Error` impl provides no `source()` (`outbox.rs:328-343`).
- Recommendation: override `source()` to return the store error when `E: Error + 'static`.

### B3-D13 — Local Bot API downloads are inconsistent between `download_file` and `download_file_stream`; network path never flushes the destination

- Severity: **Low**
- Evidence: the loopback/local branch exists only in `Download::download_file` (`bot/download.rs:28-44`); `download_file_stream` always goes through HTTP `file_url` (`bot/download.rs:50-60`). The local `copy_file` flushes the destination (`bot/download.rs:90`), but neither network loop flushes (`net/download.rs:119-137`).
- Recommendation: implement the local branch for the streaming API as well (chunked file read), and flush (or document that callers must flush) after the network loops.

### B3-D14 — Hot-path clones and allocations in the adaptor/scheduler/envelope

- Severity: **Low**
- Evidence: `ScheduledRequest::send_ref` deep-clones the whole request (payload included, e.g. in-memory media bytes) into the plan (`adaptor.rs:337-352`), and `ScheduledRequest::clone` clones it again (`adaptor.rs:172-185`); `applicable_windows` allocates a `Vec<WindowRef>` per candidate admission (`scheduler.rs:1423-1437`); `pop_candidate` clones the scope per pop (`scheduler.rs:1675,1713`); every request formats a fresh `bot{token}` string and clones the URL (`net.rs:106-116`, `bot.rs:277-281`); the untagged `TelegramResponse` envelope buffers response content before converting (`net/telegram_response.rs:9-18`); the actor clones each completion for observation (`actor.rs:1145-1157`).
- Recommendation: share the request plan via `Arc` for `send_ref`, use a small/iterated window list instead of a `Vec`, parse the envelope by peeking `ok` without untagged buffering, and reuse the formatted token segment per `Bot`.

### B3-D15 — Workers-target assumptions are enforced nowhere in types

- Severity: **Low**
- Evidence: the workers execution path calls `tokio::task::spawn_local`, which panics outside a `LocalSet`; the requirement is only a code comment (`net/request.rs:107-133`). The outbound module has no target `cfg`; the observer consumer is an OS thread whose spawn failure is only logged once, after which events are silently dropped (`actor.rs:1183-1205`). The `workers` feature itself adds only `tokio/rt` (`Cargo.toml:25-26`).
- Recommendation: document the `LocalSet` requirement on the public request traits, cfg-gate the observer thread to a no-op/local for emscripten, and add a compile check for the workers configuration in CI.

### B3-D16 — Public constructors panic on environment/TLS/proxy failures (documented, but no fallible alternative)

- Severity: **Low**
- Evidence: `Bot::new` expects client creation (`bot.rs:75`), `from_env*` expects token/API-URL parsing (`bot.rs:140-157,354-356`), `client_from_env` expects proxy parsing and client build (`net.rs:48-60`), and `default_reqwest_settings().build()` failure (e.g. no TLS backend feature selected) is therefore a panic. All are listed under “# Panics” doc sections (`bot.rs:68-70,113-116`, `net.rs:35-37`).
- Recommendation: add fallible `try_new`/`from_env` variants returning the underlying error; keep panicking constructors as wrappers.

### B3-D17 — `RetryAfter` penalties always follow the request scope (documented temporary policy)

- Severity: **Low**
- Evidence: `retry_after_scope` returns `metadata.scope.clone()` and ignores the error, with a comment describing the policy as “explicit and temporary” (`adaptor.rs:509-522`); the wire type carries only seconds, no scope (`net/telegram_response.rs:40-42`).
- Impact: a flood rejection that is actually global in scope penalizes only the originating chat, so other scopes keep sending into the same limit.
- Recommendation: decide the policy explicitly per class (e.g. promote message-send classes to global on repeated global-limit signals) against Telegram’s documented flood semantics, or keep and document the limitation in `Outbound`’s public docs.

## Test coverage

Static counts from `grep` over the scoped files (tests were inventoried, not executed):

| Area | Unit tests in file |
|---|---|
| `outbound/scheduler.rs` | 101 `#[test]` (incl. bounded-model oracle) |
| `outbound/actor.rs` | 40 `#[tokio::test]` |
| `outbound/adaptor.rs` | 11 `#[test]` + 22 `#[tokio::test]` |
| `outbound/outbox.rs` | 18 `#[tokio::test]` |
| `outbound/classify.rs` | 1 `#[test]` (exhaustive ephemeral matrix) |
| `net/request.rs` | 17 `#[test]` |
| `net/telegram_response.rs` | 2 `#[test]` |
| `net.rs` | 4 `#[test]` |
| `bot.rs` | 1 `#[test]` + 1 `#[tokio::test]` |
| `bot/download.rs` | 1 `#[test]` + 1 `#[tokio::test]` |
| `errors.rs` | 2 `#[test]` (one ~70-case `ApiError` table; one `InvalidJson` redaction test) |
| `util.rs`, `bot/api.rs` | 0 in-file tests |

Strengths (from reading the tests): the pure scheduler is exercised deterministically (explicit `Instant` parameters) including a bounded reference-model comparison up to depth 6 (`scheduler.rs:4963-5528`) and lease-model comparison for the outbox (`outbox.rs:1628-1956`); the actor tests use paused Tokio time and pin cancellation-before-acceptance, buffered-grant drops, drained-lifecycle wakeups, observer panic isolation and slow-observer behaviour (`actor.rs:1594-2717`); the adaptor tests pin deferred inner-`send_ref` construction and post-grant execution with poll counting (`adaptor.rs:1870-1913,2345-2381`); response decoding covers malformed-update quarantine, duplicate-key rejection, and stack growth (`net/request.rs:346-561`).

Gaps found by inspection/grep:

- No in-scope tests for `response_text`/`execute_for_text`: the 10 s 5xx sleep, HTTP-status handling, oversized bodies, and cancellation during the sleep are untested (`grep` finds no references outside `net/request.rs` itself).
- No in-scope tests for `hide_token` (see B3-D11) and none for `client_from_env`/proxy parsing (`net.rs:40-61`).
- No HTTP-level download tests in scope: `download_file`/`download_file_stream` over a real socket are untested (only the local-loopback copy path is, `bot/download.rs:117-144`); those tests also use `std::env::temp_dir()` (`bot/download.rs:100,127`).
- The bounded depth-6 model enumeration deliberately excludes the ≥3-pending subdomain where the FIFO divergence lives (`scheduler.rs:5454-5463`), and the diverging trace is pinned as current behaviour instead of failing (B3-D02).
- The two scheduler stress tests are `#[ignore]`d manual runs (`scheduler.rs:4208,4426`), so the linear-drain claims have no CI coverage.
- No workers/emscripten-cfg tests in scope for `spawn_local`, the per-request timeout, or `DownloadSend` (`net/request.rs:107-133`, `net/download.rs:16-26`), and no tests at all in `util.rs` (its helpers are only covered indirectly via `types` tests outside this batch).
- Adjacent integration coverage exists outside the unit files: `tests/timeout_hint_contract.rs` (7 tests pinning client-timeout-governs) was inventoried by grep; no outbound-specific integration test files were found under `crates/teloxide-core/tests/` (only classification assertions in `bot_api_10_4_integration.rs:146-151`).

## Open questions

1. Is the reservation-succession FIFO inversion (B3-D02) an accepted contract change or a bug to fix? The test at `scheduler.rs:5391-5430` currently pins the inverted order as production behaviour.
2. What is Telegram’s actual scope for `parameters.retry_after` (per-chat vs global), and should the adaptor policy in B3-D17 promote some classes to a global penalty?
3. For a local Bot API server, does the `%2F`-encoded `file_path` produced by `file_url` (`net.rs:121-132`) match what tdlib’s server expects, and is the missing local branch in `download_file_stream` (B3-D13) a known limitation?
4. What happens downstream when both `native-tls` and `rustls` features are enabled on `teloxide-core` through feature unification (`Cargo.toml:28-32`)? Not verifiable from the scoped sources alone.
5. Is the unbounded lifecycle channel (B3-D08) an accepted trade-off for all public fire-and-forget commands (`penalize`, `snapshot`), or should only permit completions be unbounded?
6. Is retaining `InvalidJson.raw` as a public field an intended diagnostics API despite its clone cost and log-leak potential if callers print it directly (`errors.rs:41-49`)?
7. Cross-batch: the scoped code retains a two-phase enqueue solely for a `ThrottleCompat` layer (`actor.rs:313-319`) and legacy `Throttle` chat-kind window semantics (`types.rs:463-479`). Confirmation is needed from the adaptors/`teloxide` batches that no second scheduler or duplicate outbox/lease implementation exists in `teloxide`/`teloxide-storage`, and that `Throttle` fully delegates to this scheduler.
