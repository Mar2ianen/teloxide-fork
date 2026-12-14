# B6 Audit — Teloxide framework: update listeners, REPLs, sugar, utils, drafter

HEAD: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58` (verified with `git rev-parse HEAD`).
Method: source reading only; no tests were executed in this audit (see Test coverage).

## Scope

Files read in full:

- `crates/teloxide/src/update_listeners.rs`
- `crates/teloxide/src/update_listeners/polling.rs` (621 lines)
- `crates/teloxide/src/update_listeners/polling/subscription.rs`
- `crates/teloxide/src/update_listeners/stateful_listener.rs`
- `crates/teloxide/src/update_listeners/webhooks.rs`
- `crates/teloxide/src/update_listeners/webhooks/axum.rs` (764 lines incl. unit tests)
- `crates/teloxide/src/update_listeners/webhooks/axum_lifecycle_tests.rs`
- `crates/teloxide/src/repls.rs`, `repls/repl.rs`, `repls/commands_repl.rs`,
  `repls/preamble.md`, `repls/stopping.md`, `repls/caution.md`
- `crates/teloxide/src/sugar.rs`, `sugar/bot.rs`, `sugar/request.rs`,
  `sugar/bot/star_transactions.rs`, `sugar/bot/star_transactions/offset.rs`
- `crates/teloxide/src/utils.rs`, `utils/command.rs`, `utils/command/help_username.rs`,
  `utils/rich_text.rs`, `utils/shutdown_token.rs`
- `crates/teloxide/src/utils/time/mod.rs`, `model.rs`, `policy.rs`, `normalize.rs`,
  `token.rs`, `error.rs`, `bindings.rs`; `utils/time/markdown.rs` production code
  (lines 1–1985) plus its test inventory (lines 1987–2699)
- `crates/teloxide/src/lib.rs`, `prelude.rs`, `Cargo.toml`
- Supporting files needed to trace contracts: `backoff.rs`, `stop.rs`

Drafter (`crates/teloxide/src/drafter/**`), read in full except backend bodies in
`telegram.rs` (2,622 lines), where `classify_request_error` (1–400), representative
backend sections (1590–2229), the public outline and test list were read and the
remaining per-backend `update/commit/finish/abort` bodies were skimmed via outline:

- `drafter/mod.rs`, `config.rs`, `error.rs`, `backend.rs`, `source.rs`, `limiter.rs`,
  `observer.rs`, `outbound.rs`, `machine.rs` (production 1–1372),
  `machine/terminal.rs` (full), `telegram.rs` (partial, see above), `drafter/AGENTS.md`

Integration tests read in full:

- `crates/teloxide/tests/polling_generations.rs`
- `crates/teloxide/tests/polling_allowed_updates.rs`
- `crates/teloxide/tests/polling_timeout_location.rs`
- `crates/teloxide/tests/webhook_axum_shutdown.rs`
- `crates/teloxide/tests/webhook_axum_receiver.rs`
- `crates/teloxide/tests/star_transaction_pagination.rs`

Also grep-verified across the audit scope: `unwrap`/`expect`/`panic!`/`TODO`/`FIXME`/
`unsafe`, `DefaultBodyLimit`, test counts per file, `as_offset` in
`teloxide-core/src/types/update.rs:704`, and the dispatcher call sites that consume
these listeners (`dispatching/dispatcher.rs:547-630`, used only for flow context;
dispatching internals are batch B5's scope).

Nested instructions consulted: root `AGENTS.md`, `crates/teloxide/AGENTS.md`,
`update_listeners/AGENTS.md`, `drafter/AGENTS.md` (and, for cross-boundary reads,
`dispatching/AGENTS.md`, `teloxide-core` and `types` `AGENTS.md`).

No `unsafe` blocks exist in the audited files; the crate forbids them
(`crates/teloxide/src/lib.rs:129` — `#![forbid(unsafe_code)]`).

## Architecture

### Component map

- `UpdateListener` (`update_listeners.rs:59-94`) is the common trait: `stop_token()` +
  optional `hint_allowed_updates()` (`AsUpdateStream` supertrait yields
  `Stream<Item = Result<Update, Err>>`). Two implementations:
  - `Polling<B>` (`polling.rs:295`) — long polling via `Requester::get_updates`.
  - Axum webhook listener (`webhooks/axum.rs:305-404`) — a `StatefulListener` over a
    bounded `tokio::sync::mpsc::ReceiverStream`.
- `StatefulListener` (`stateful_listener.rs:18-92`) adapts a state tuple + closures into
  an `UpdateListener`. Webhooks use it with `tuple_first_mut` to work around the
  non-higher-ranked closure limitation (`webhooks.rs:205-217`).
- Stop plumbing: `StopToken`/`StopFlag` (`stop.rs:19-58`) are an
  `AbortHandle`/`Abortable<Pending>` pair from `futures`. `Polling` stores one pair per
  stream generation and re-initializes it lazily (`polling.rs:343-350`).
- `Dispatcher` (out of scope, flow context): calls `hint_allowed_updates`, then
  `stop_token()`, then `as_stream()` once (`dispatcher.rs:562-568,585`); per item it
  either processes the update or passes listener errors to the configured error handler
  and continues the loop (`dispatcher.rs:632-661`). On shutdown it stops the token and
  drains the stream to `None` (`dispatcher.rs:595-608`).
- REPLs (`repls/repl.rs`, `repls/commands_repl.rs`) are thin wrappers: build a
  `Dispatcher` with a message/command filter and `enable_ctrlc_handler()`, default
  non-message updates to a no-op (`repl.rs:119-129`, `commands_repl.rs:135-150`).
- Sugar (`sugar/bot.rs`, `sugar/request.rs`) adds blanket extension traits over
  `Requester` / payload setter traits; the only stateful piece is Star-transaction
  pagination (`sugar/bot/star_transactions.rs:20-42`).
- `utils/command.rs` defines `BotCommands` (derive provided by `teloxide-macros`
  under the `macros` feature), `parse_command*`, and help rendering.
  `utils/time/**` is the semantic rich-text/time renderer (Markdown/HTML/LLM dialects
  → `RichNode` → Telegram rich message), feature-gated (see Features).
  `utils/shutdown_token.rs` is the dispatcher's lifecycle state machine.
- Drafter (`drafter/mod.rs:1-18`): sync producer handle `DraftSink` → shared source
  (`ReplacePreview` latest-wins or `AccumulatorSource`) → single Tokio worker driven
  by an `mpsc` command channel (capacity 16, `machine.rs:1148`) → `DrafterBackend`
  (Telegram backends in `telegram.rs`) → limiter (`InProcessRateLimiter` or
  `DrafterOutboundLimiter` over the core outbound queue). Terminal operations
  (`commit_segment`/`finish`/`abort`) are serialized commands on the same worker.

### Polling + webhook flow

```mermaid
sequenceDiagram
    participant D as Dispatcher / REPL
    participant P as PollingStream
    participant T as Telegram Bot API (get_updates)
    participant W as Axum webhook handler
    participant Q as Bounded mpsc queue (default 256)
    participant WK as Drafter worker (optional, per handler)

    Note over D,P: Polling setup
    D->>P: hint_allowed_updates(types)
    D->>P: stop_token() then as_stream()
    alt drop_pending_updates set
        P->>T: get_updates(offset=-1, limit=1, timeout=0)
        Note over P: initial_drop_done consumed BEFORE dispatch (polling.rs:571-572)
        T-->>P: last pending update or []
        P->>P: watermark = last.id+1 (only on success, polling.rs:499-500)
    end
    loop long poll
        P->>T: get_updates(offset=watermark, timeout, limit, allowed_updates?)
        T-->>P: updates[] or error / RetryAfter
        alt error
            P-->>D: Err(err) via stream item
            Note over P: sleep(backoff(error_count)) or RetryAfter delay<br/>before next request (polling.rs:523-536)
        else success, no drop
            P-->>D: buffered updates, one per poll<br/>watermark advances ONLY on yield (polling.rs:454-456)
            Note over P: allowed_updates cleared after first success<br/>(subscription.rs:4-10)
        end
    end
    opt shutdown (stop_token.stop())
        D->>P: stop flag set
        P->>P: drop in-flight request, drain buffer first
        P->>T: get_updates(offset=watermark, limit=1, timeout=0) — ack
        T-->>P: ok (discarded) or error
        P-->>D: None (or one Err then None if ack fails, polling.rs:482-489)
    end

    Note over W,Q: Webhook setup (axum / axum_to_router)
    W->>T: bind socket first, then set_webhook(url, secret_token, ...)
    alt secret token
        Note over W: generated 32 chars if None (webhooks.rs:129-131,155,173-187)
    end
    loop per delivery
        T->>W: POST path, header X-Telegram-Bot-Api-Secret-Token, JSON body
        W->>W: validate header format (400) and secret equality (401) (axum.rs:320-328,473-495)
        W->>W: serde_json decode Update; on failure quarantine if exactly<br/>one valid update_id (axum.rs:341-362,419-423)
        alt queue accepts
            W->>Q: try_send(Ok(update))
            W-->>T: 200 OK — ack means ENQUEUED, not processed (axum.rs:269-280)
            Q-->>D: Update via ReceiverStream
        else queue full / closed / stopped / unquarantinable
            W-->>T: 503 (full/closed/stopped) or 422 (unquarantinable)
        end
    end
    opt shutdown (stop_token.stop(), axum() path only)
        W->>W: graceful-shutdown future resolves
        W->>T: delete_webhook() (axum.rs:217-225)
    end

    Note over D,WK: Handler-side (both transports)
    D->>WK: handler pushes previews via DraftSink (sync, latest-wins)
    WK->>WK: coalesce/min-interval gate, limiter permit, backend request
    WK-->>D: flush/commit/finish/abort result via oneshot reply
```

### Features / targets (Cargo.toml)

| Feature | Effect in scope | Notes |
|---|---|---|
| `webhooks` (`Cargo.toml:47`) | `rand`; enables `update_listeners::webhooks` module (Options type) | see B6-D13/Open questions: without `webhooks-axum` no listener is constructed from it |
| `webhooks-axum` (`:48`) | `webhooks` + `axum`/`tower`/`tower-http`; enables `webhooks::axum::*` | `TcpListener::bind` requires a Tokio network runtime |
| `ctrlc_handler` (`:83`) | `tokio/signal`; gates `repls` module (`lib.rs:149-150`), `repl*` re-exports (`lib.rs:140-141`), `CommandReplExt` in prelude (`prelude.rs:11-12`) | functions in `repls/repl.rs:52,107` are individually `#[cfg]`-gated as well |
| `drafter` (`:36`) | `tokio/{sync,time,macros}`; gates `pub mod drafter` (`lib.rs:145-146`) | Telegram backends reuse core outbound queue; no extra deps |
| `rich-text` (`:44`) | `dep:jiff`; enables `utils::rich_text` and the Markdown/HTML pipeline in `utils::time` | `time-rendering` (`:45`) is an alias implying `rich-text`; `utils::time` compiles under `any(time-rendering, rich-text)` (`utils.rs:10-11`) |
| `star-transaction-stream` (`:38`) | error-reporting `try_iter_star_transactions`; legacy silent stream always compiled | — |
| `full` (`:102-124`) | includes `webhooks`, `webhooks-axum`, `drafter`, `rich-text` | — |
| `workers` / Emscripten (`:23-24,157-161`) | swaps `tokio` `rt-multi-thread` → `rt` on Emscripten | no `cfg(wasm)`/`cfg(target_arch)` anywhere in the audited listener/utils files; `TcpListener`, `tokio::signal`, `tokio::fs` assumptions make plain wasm32 targets unverified in this scope (Open questions) |

## Contracts & invariants

### Polling (`polling.rs`, `polling/subscription.rs`)

1. **Offset = last *issued* update id + 1.** The parent `Polling` holds
   `last_issued_offset` (init `0`, `polling.rs:154,307`). It advances only when an
   update is yielded to the consumer (`:455`) or discarded by a successful initial
   drop (`:500`), never when a batch is merely buffered (`:303-306`). `as_offset()`
   is `id as i64 + 1` and cannot wrap for `u32` ids (core `update.rs:704-706`, tested
   `update.rs:972-975`). Consequence, documented `:231-238`: dropping a stream
   generation re-delivers buffered-but-unissued updates (at-least-once); processing +
   Telegram acknowledgement are not atomic, so exactly-once is not promised.
2. **Initial drop is consume-before-dispatch.** `drop_pending_updates` sends one
   `get_updates(offset=-1, limit=1, timeout=0)` (`:565`). `initial_drop_done` is set
   before `Request::send` (`:568-573`, helper `subscription.rs:12-27`), so cancellation
   or stream drop cannot re-arm it; only an explicit API rejection re-arms
   (`:508-515`), and only onward success advances the watermark through the dropped
   batch's last update (`:494-501`). Unknown outcomes (transport loss) resume with
   ordinary requests — pending updates *may* then be delivered instead of dropped
   (`:100-109` doc).
3. **Allowed updates repeat until success.** The configured/hinted list is sent on
   every request until a non-stopping success clears it
   (`subscription.rs:1-10`, `polling.rs:476-480`); an explicit empty list is sent as
   `[]`, distinct from omitted (`tests/polling_allowed_updates.rs:118-130`).
   Errors do not prove whether Telegram applied the setting (`polling.rs:89-91`).
4. **Stop generations are isolated (#214).** `as_stream` consumes the prepared
   flag/token pair; `stop_token()` after consumption prepares a fresh pair
   (`:335-350,391-397`). A token from an earlier generation cannot stop a later
   stream; callers must re-obtain the token per generation (`:416-423`).
5. **Shutdown acknowledgement.** On stop: buffered updates are drained first, the
   in-flight request is dropped, then one `get_updates(watermark, limit=1,
   timeout=0)` discards its result (`:459-469,551-563,482-483`). If that ack request
   errors, the stream yields exactly one `Err` then `None` (`force_stop`,
   `:484-489`, preventing an infinite retry loop). Shutdown takes precedence over
   the initial drop (`:549-566`).
6. **Errors are yielded, then delayed.** A failed request returns `Err` as a stream
   item immediately and schedules the delay for the *next* poll:
   `RetryAfter` delay verbatim with `error_count` reset (`:523-527`), otherwise the
   configured backoff strategy with a saturating counter (`:528-534`; default
   exponential 1s…64s cap, `backoff.rs:11-14`). Success resets `error_count` (`:492`).
   The dispatcher logs listener errors and keeps polling (`dispatcher.rs:639-661`).
7. **Timeout conversion is whole-seconds and validated early.**
   `PollingBuilder::timeout` and `build()` panic (via `#[track_caller]`) if whole
   seconds exceed `u32::MAX` (`:46-65,139-144,181-189`); `as_stream` saturates
   defensively (`:411-413`). Sub-second parts are truncated on the wire (tested,
   `tests/polling_generations.rs:407-446`).
8. `polling_default` (10s timeout) first deletes any configured webhook; failures to
   read/delete it are log-only and polling proceeds (`:170-210`).
9. `UpdateListener` contract (`update_listeners.rs:65-93`): `stop()` need not act
   immediately; buffered items may still be yielded. Default
   `hint_allowed_updates` is a no-op.

### Webhooks (`webhooks.rs`, `webhooks/axum.rs`)

10. **Acknowledgement = accepted into the bounded in-memory queue**, never
    "processed" or durable (`axum.rs:269-280`). Queue capacity is explicit and
    validated `1..=Semaphore::MAX_PERMITS` before binding/registering
    (`axum.rs:20-25,88,212,317`); default 256 (`:18`). Full queue → `503`, closed
    receiver → `503`, stop flag set → `503` + sender closed (`:330-378`).
11. **Secret check order:** header format validated by the extractor (invalid → `400`,
    `:473-495`); missing/wrong secret → `401` (`:325-328`); body extraction errors are
    rejected by Axum before the handler (`:279-280` doc). A configured/generated
    secret is 32 chars from a 64-char alphabet (`webhooks.rs:171-187`); user secrets
    must be 1–256 chars of `[A-Za-z0-9_-]` (`:116-120,189-203`). Header is *removed*
    from request parts (`axum.rs:482-484`).
12. **Malformed-update quarantine mirrors core:** typed-decode failure with exactly
    one valid `update_id` is enqueued as `UpdateKind::Malformed` (raw preserved);
    otherwise `422` and nothing is enqueued (`axum.rs:341-362,416-423`). Parse-error
    summaries deliberately omit the payload (`:406-414`). Unknown-kind updates get
    their raw `update_id` stripped on rehydration to avoid duplication (`:425-434`).
13. **Lifecycle ordering:** `axum()` binds before `set_webhook`, so a bind failure
    panics before registration and leaves Telegram untouched (`axum.rs:91-98`);
    failed/cancelled registration releases the bound socket (`axum.rs:47-54` doc,
    lifecycle tests). Stop runs `delete_webhook` through the graceful-shutdown future
    (`:217-225`); `axum_to_router` returns that future to the caller.
14. `hint_allowed_updates` is unsupported for webhooks (B6-D07); `Options` has no
    `allowed_updates` field and `setup_webhook` sends none (`webhooks.rs:148-169`).

### REPLs, sugar, utils

15. REPLs (`repl.rs:107-130`): `Update::filter_message()` only; all other update kinds
    hit a no-op default handler (issue #557) — they are still *consumed* from the
    listener (polling offset / webhook ack) and then discarded. Docs state all
    handler/listener errors are logged (`preamble.md:7`). Ctrl-C stopping is via the
    dispatcher's ctrlc handler (`stopping.md`).
16. Sugar pagination (`star_transactions.rs:20-42`): offset advances by page length
    with checked `u32` addition (`offset.rs:1-6`); empty page ends the stream;
    error/overflow is yielded once after the page's items, then termination, no
    retry. Legacy `iter_star_transactions` drops the error item (`bot.rs:218-220`).
    `reply_to`/`disable_link_preview` *replace* the previous setter values
    (`request.rs:14-45`, overwrite asserted `request.rs:189-242`).
17. `ShutdownToken` (`shutdown_token.rs`): admission/join/completion are one locked
    transition (`:51-70,153-168`); `shutdown()` futures are level-triggered and
    survive late polling (`:79-95`); completion counts are canonical, the watch
    channel is only a wake-up mirror (`:188-201`). A cancelled dispatch task leaves
    the future pending by design (`:43-47`) — see B6-D08 for the restart consequence.
18. Command parsing (`command.rs:483-510`): literal prefix, immediate non-empty
    command token, single non-empty `@bot_name` suffix matched ASCII
    case-insensitively; help username from `get_me` replaces/clears any previous one
    (`help_username.rs:1-7`, `command.rs:418-425`).
19. Time/rich-text (`utils/time/**`): one captured `now` per render anchors bare
    clocks (`normalize.rs:82-101`); DST gap/fold resolution is explicitly
    best-effort (`:92-95`); literal link schemes are allowlisted under the default
    policy (`markdown.rs:759-799`); developer policies error on unknown alias/emoji/
    invalid time, LLM policies keep literals with diagnostics (`policy.rs:37-61`).

### Drafter

20. Producer side is synchronous and non-blocking (`DraftSink::update/push`,
    `machine.rs:45-61`); source gates are `Running → Transition → Closed`, and
    `close` wins over segment reopen so a stop during a transition cannot resurrect
    the source (`source.rs:48-59,141-150,233-242`, tested `source.rs:285-345`).
    Latest-wins: only the newest snapshot per revision is sent; superseded revisions
    are reported as coalesced (`machine.rs:617-637,672-696`).
21. Worker serialization: one backend, one limiter permit chain per operation;
    terminal ops retry **only** `RetryAfter` (bounded by `terminal_retry_budget`),
    never transient/ambiguous failures — timeouts/deadlines surface as
    `DeliveryCertainty::Unknown`, rejected-as-invalid payloads as `NotAttempted`
    (`error.rs:82-106`, `terminal.rs:170-192,246-250`). Commit with
    `InvalidPayload` keeps the worker alive with the source un-closed so a corrected
    payload can be submitted (`terminal.rs:190-192,364-372`); finish/abort are
    terminal and take the backend (`terminal.rs:714,854`).
22. Dropping a `Drafter` aborts the worker with no async cleanup — a status preview
    may be orphaned in Telegram (`machine.rs:1032-1040,1299-1312`).
23. Config validation at spawn rejects zero durations, `retry_initial > retry_max`,
    and expiring-backend schedules (request timeout must be < refresh < 30s TTL)
    (`config.rs:45-77`); observers/metrics receive payload-free events only
    (`observer.rs:13-36,99-144`; observer panics are caught, `machine.rs:308-326`).
24. Telegram error classification is shared: `RetryAfter`→RetryAfter/Rejected,
    `Network|Io|InvalidJson`→Transient{retry_safe = op not in
    {PreviewFirstSend, SegmentCommit, Final}}/Unknown,
    `Validation|Serialization`→InvalidPayload/NotAttempted,
    `Api|MigrateToChatId`→Permanent/Rejected (`telegram.rs:28-74`);
    `MessageNotModified` is converted to success at edit call sites
    (`telegram.rs:76-78,625,1603-1606,1643-1650,1669-1671`).

## Defects

Severity scale: Medium = remotely triggerable security/data-loss footgun;
Low = bounded incorrectness, panic path, or robustness/maintainability issue with
limited blast radius; Info = hygiene only. No High defects were found.

### B6-D01 — Webhook endpoint is unauthenticated when `secret_token` is `None` (axum_no_setup path)
- Severity: **Medium**
- Evidence: `crates/teloxide/src/update_listeners/webhooks/axum.rs:325-328` — the
  check `secret_header.0.as_deref() != secret.as_deref().map(str::as_bytes)` passes
  when both sides are `None`; `:388-392` stores `options.secret_token` verbatim;
  the `axum_no_setup` doc example itself uses `secret_token: None` (`:253-261`).
  Only the setup paths generate a secret (`webhooks.rs:129-131,155`); `axum_no_setup`
  does not. `Options` docs warn the URL "should be kept private"
  (`webhooks.rs:19-21`), but the public URL is routinely visible (reverse-proxy
  config, logs, `setWebhook` registration).
- Impact: anyone who can reach the server and knows/guesses the path can POST forged
  updates that are acked `200` and dispatched as genuine.
- Recommendation: log a prominent warning (or require an explicit opt-in constructor)
  when `axum_no_setup*` runs with `secret_token: None`; state the trust boundary in
  the `axum_no_setup` docs next to the example.

### B6-D02 — Secret comparison is not constant-time
- Severity: **Low**
- Evidence: `crates/teloxide/src/update_listeners/webhooks/axum.rs:325-326` —
  `// FIXME: use constant time comparison here` above a plain `!=` on byte slices.
- Impact: local-network timing oracle against the secret; mitigated by high-entropy
  secrets (32 chars × 64 alphabet, `webhooks.rs:173-187`) and network jitter, hence Low.
- Recommendation: constant-time equality (e.g. compare fixed-size hashes of both sides).

### B6-D03 — Webhook body size limit is implicit (framework default), undocumented and untested
- Severity: **Low**
- Evidence: handler takes a full `String` body (`axum.rs:320-324`); the router sets no
  `DefaultBodyLimit` layer (`:385-392`). A repo-wide search finds no
  `DefaultBodyLimit`/413 handling in `crates/teloxide/src`. The bound therefore comes
  from Axum 0.8's default 2 MiB for `Bytes`/`String` extractors (pinned
  `axum 0.8.9`, `Cargo.lock:240-242`; default documented in axum-core's
  `DefaultBodyLimit`). Docs mention extraction errors generically (`axum.rs:279-280`)
  but never the size.
- Impact: (a) a user merging the router under an app-level
  `DefaultBodyLimit::disable()` silently removes the bound — the full body is
  buffered per concurrent connection before the queue bound applies (`:368`);
  (b) a legitimate Telegram update >2 MiB would be rejected pre-handler (`413`)
  forever (poison redelivery), with no teloxide-side signal.
- Recommendation: set an explicit, documented limit constant on the webhook router
  and add tests for at-limit (200) and over-limit (413) bodies.

### B6-D04 — `axum()` server runs in a detached spawned task that panics on serve error; delete-on-stop can be lost
- Severity: **Low**
- Evidence: `crates/teloxide/src/update_listeners/webhooks/axum.rs:115-121` —
  `tokio::spawn(async move { axum::serve(...).with_graceful_shutdown(stop_flag).await
  .inspect_err(|_| stop_token.stop()).expect("Axum server error") })`, JoinHandle
  discarded. The `delete_webhook` call lives inside the graceful-shutdown future
  (`:217-225`); if `serve` errors, that future is dropped with the server, so the
  `inspect_err` stop may never poll the delete.
- Impact: a post-startup serve failure (e.g. listener socket error) is visible only
  as a task panic print; the application keeps running with a dead listener, and the
  webhook may stay registered at Telegram.
- Recommendation: retain/surface the server task outcome (log + stop token), avoid
  `expect` in the spawned task, and run `delete_webhook` from a place that is polled
  even when serve fails.

### B6-D05 — `PollingBuilder::limit` validation is bypassable via public fields
- Severity: **Low**
- Evidence: all builder fields are `pub` (`polling.rs:32-39`); the setter asserts
  `1..=100` (`:74-78`); `build()` re-validates only `timeout` (`:139-144`).
  `builder.limit = Some(0)` (or >100) therefore reaches Telegram, producing an API
  error loop instead of a call-site panic. The timeout path was already fixed for
  exactly this direct-assignment bypass (`:57-60`, `tests/polling_timeout_location.rs`).
- Recommendation: validate `limit` in `build()` the same way (track_caller panic).

### B6-D06 — `webhooks::Options` public fields bypass secret/range/path validation
- Severity: **Low**
- Evidence: fields are `pub` (`webhooks.rs:8-61`); `secret_token()` validates via
  `check_secret` (`:116-120`) but direct field assignment does not; `max_connections`
  setter performs no 1–100 range check (`:98-100`) and the value is sent verbatim
  (`:162`); `path` setter checks nothing (`:82-84`) and `axum.rs:386` passes
  `&options.path` to `Router::route`, which panics on a path not starting with `/`.
- Impact: invalid secret → webhook registered with a token Telegram rejects or that
  can never match; invalid path in `axum_no_setup*` → panic at startup.
- Recommendation: validate in the `axum_*` entry points (and `setup_webhook`) with
  the same `#[track_caller]` panic contract used for queue capacity, or document
  that pub fields are unchecked.

### B6-D07 — `hint_allowed_updates` semantics diverge: polling silently overwrites, webhooks ignore it entirely
- Severity: **Low**
- Evidence: `polling.rs:399-403` — `// TODO: ... warn if there already were different
  allowed updates` above an unconditional overwrite; `axum.rs:396` —
  `// FIXME: this should support hint_allowed_updates()` with
  `StatefulListener::new` (no hint closure, `stateful_listener.rs:41-46,87-91`);
  `setup_webhook` sends no `allowed_updates` (`webhooks.rs:148-169`) and `Options`
  has no such field.
- Impact: webhook bots receive every Telegram update type (bandwidth/privacy cost,
  filtering only downstream); a second differing hint on polling silently replaces
  the first mid-flight with no signal.
- Recommendation: add `allowed_updates` to webhook `Options`/`set_webhook`, and warn
  or merge on conflicting polling re-hints.

### B6-D08 — Cancelling a dispatch future leaves `ShutdownToken` non-idle; re-dispatch panics
- Severity: **Low**
- Evidence: `utils/shutdown_token.rs:135-147` — `start_dispatching()` panics unless
  phase is `Idle`; `done()` is only called at the end of the dispatcher loop
  (`dispatching/dispatcher.rs:583,629`, cross-boundary flow evidence). The shutdown
  future's hang-after-cancel behaviour is documented (`shutdown_token.rs:43-47`), but
  the restart panic is not. No RAII guard resets the phase on drop.
- Impact: abort/timeout-drop the dispatch future, then call `dispatch()` again on the
  same `Dispatcher` → panic inside `start_listening`.
- Recommendation: reset to `Idle` via a drop guard around the dispatch cycle, or
  return a typed error instead of panicking; document the reuse contract.

### B6-D09 — Drafter terminal commit/finish logic is near-duplicated (≈375 lines each, plus 3 cleanup variants)
- Severity: **Low** (maintainability; divergence risk, no known wrong behaviour)
- Evidence: `drafter/machine/terminal.rs:21-396` (`handle_commit`) vs `:398-736`
  (`handle_finish`) repeat permit acquisition, `RetryAfter` retry loop, timeout/
  deadline disposition and cleanup; cleanup blocks repeat again at `:251-328`,
  `:620-701`, `:753-797`. The one intentional divergence (commit's `InvalidPayload`
  keeps the worker alive, `:190-192,364-372`; finish closes the source at `:404`) is
  exactly the kind of difference a copy-paste edit can lose.
- Recommendation: extract one parameterized terminal loop (operation, payload,
  error-mapper, `InvalidPayload` policy) used by commit and finish.

### B6-D10 — Drafter mutex-poison cascade; panic contracts for user callbacks undocumented
- Severity: **Low**
- Evidence: every source access is `.lock().expect("... poisoned")`
  (`source.rs:100,115,120,124,128,135,142,153,157` and accumulator twin
  `:192-249`); user accumulator code runs under that lock (`:198,208`), so a panic in
  `apply`/`snapshot` poisons it and every later synchronous `DraftSink` push panics
  in the producer thread. Same pattern in `limiter.rs:268,287,330` and generation
  mutex `machine.rs:304,1079,1102,1307`. Observer panics *are* contained
  (`machine.rs:308-326`), but `DraftAccumulator` (`source.rs:8-15`) and
  `DrafterBackend` (`backend.rs:45-51`) state no panic-free requirement (snapshot
  docs only require bounded/non-blocking, `source.rs:37-42`). A backend panic kills
  the worker task; producers keep accepting updates into a source nobody drains
  until a terminal call returns `WorkerStopped*`.
- Recommendation: document "must not panic" on both traits, and consider poison
  recovery (`into_inner()`) where state invariants are simple assignments.

### B6-D11 — Drafter preview snapshot is taken (and cloned) twice per attempt; user `snapshot()` may run twice with possibly different results
- Severity: **Low**
- Evidence: `machine.rs:585-591` snapshots before permit acquisition for the
  no-op check; after acquiring the permit it snapshots again (`:619`) and re-checks
  no-op on the second preview (`:627-630`). `ReplacePreview::snapshot` clones the
  preview under lock (`source.rs:114-117`), so the common path clones twice.
- Impact: wasted clone per preview; for accumulator sources, a non-deterministic or
  expensive `snapshot()` (docs warn to keep it bounded, `source.rs:37-42`) is
  evaluated twice and the no-op decision (first snapshot) can disagree with the
  payload actually sent (second snapshot).
- Recommendation: reuse the first snapshot when the revision is unchanged after
  permit acquisition; re-snapshot only if `current_revision` moved.

### B6-D12 — `InProcessRateLimiter`: unbounded waiter list, O(n) rescans, yield-spin priority path, silent permit fallback
- Severity: **Low**
- Evidence: `limiter.rs:272` pushes a waiter per `acquire` (removed only on grant or
  guard drop, `:212-222,300`); each loop iteration rescans all waiters twice
  (`:288-298`); the priority-yield branch busy-loops via `yield_now` (`:320-322`);
  if the waiter entry is missing, `acquire` returns `Ok(DrafterPermit::new())`
  without reserving any interval budget (`:289-291`) — the trait's
  `Closed`/`QueueFull`/`Superseded` errors (`:54-59`) are never produced by this
  implementation. Priority blocking also applies across unrelated chats (no key
  filter at `:293-298`), which is intentional for the global budget but can starve
  low-priority previews under continuous finals for other chats.
- Recommendation: bound the waiter queue (return `QueueFull`), park on `Notify`
  instead of yielding, and map a missing waiter to `Superseded`.

### B6-D13 — Duplicated helpers and dead indirection (utils/time, sugar, webhook feature surface)
- Severity: **Info**
- Evidence:
  - `has_uri_scheme` implemented twice with identical logic:
    `utils/time/model.rs:26-38` (used by `classify_link_target`) and
    `utils/time/markdown.rs:1899-1912` (used by `resolve_link`); divergence would
    make classification and resolution disagree.
  - `escape_html` duplicated: `utils/time/token.rs:156-158` and
    `utils/time/markdown.rs:1983-1985`.
  - `ParsedMainMarkdown`/`ParsedLlmMarkdown`/`ParsedHtml` triplicate fields and
    methods: `markdown.rs:25-47,241-382`; `RenderedMessage` stores the compiled
    payload three times (`markdown.rs:50-57,509-516`), and
    `StandardMarkdownFormatter::render` clones the source three times (`:227-238`).
  - `utils/command/help_username.rs:1-7`: one-expression wrapper that ignores its
    `_previous` argument — harmless, but a named policy with no second use site.
  - `DraftSink::update` and `DraftSink::push` are the same function exposed under
    both names regardless of source type (`machine.rs:52-61`).
  - Feature surface: `webhooks` without `webhooks-axum` compiles `Options` and
    helpers (`webhooks.rs:140-217`, incl. now-unused `tuple_first_mut` outside axum)
    but offers no way to construct a listener from them (`Cargo.toml:47-48`,
    `update_listeners.rs:29-30`, `webhooks.rs:134-141`).
- Recommendation: single implementations in the owning file; consider removing or
  gating the unused-when-no-axum helpers.

### Other observed panics (inventoried, not defects)
- Documented, call-site panics by design: polling timeout/limit setters
  (`polling.rs:62-79,182-189`), webhook secret setter (`webhooks.rs:116-120`),
  queue-capacity validation (`axum.rs:20-25`), bind failure (`axum.rs:96`).
- Internal invariants: `PollingStream` flag `take().unwrap()` is safe because
  `reinit_stop_flag_if_needed` runs first (`polling.rs:416-423`); drafter
  `backend.expect(...)` sites (`machine/terminal.rs:47,106,111,…`) hold because the
  worker is single-threaded and only terminal handlers take the backend; two
  `unreachable!()`s in `markdown.rs:760-762,1430` are guarded by their checks.
- Test-only `unwrap`s are pervasive in `*_tests.rs` and `tests/` — expected.
- TODO/FIXME inventory in scope: `polling.rs:400`, `webhooks.rs:143` (warp TODO),
  `axum.rs:325` (= B6-D02), `axum.rs:396` (= B6-D07).

## Test coverage

No tests were run for this audit (read-only task); counts below are from source
inspection. `cargo test` execution is NOT RUN / BLOCKED by task scope, not by
local failure.

| Area | Tests present | Gaps |
|---|---|---|
| Polling stream | `tests/polling_generations.rs` — 10 integration tests against a scripted local HTTP server: watermark resume across generations, old-token isolation, stop-before-first-poll, initial-drop success/API-error-retry/ambiguous-loss/cancelled-drop/no-response-replay, forgotten unpolled stream, timeout wire truncation. `tests/polling_allowed_updates.rs` — 5 (repeat-until-ack, explicit-empty, omitted, drop-ack, stopping-preserves-pending). `tests/polling_timeout_location.rs` — 1 (panic location). Unit: timeout rejection ×2 + `polling_is_send` (`polling.rs:595-621`); backoff pure fn (`backoff.rs:16-32`). | `RetryAfter` delay path (`polling.rs:523-527`) and exponential progression *through the stream* are untested (integration tests pin backoff to ZERO); configured normal `limit` on the wire is never asserted (only graceful/drop `limit=1`); shutdown-ack API-error path (`:484-489`) untested; `delete_webhook_if_setup` (`:191-210`) untested; malformed/`UpdateKind::Error` batches through polling untested (fixtures use unknown-kind updates); stop during backoff sleep untested. |
| Webhooks/axum | Unit (`axum.rs:497-764`) — 8: router merge with app state + wrong-secret 401, quarantine-with-id 200, quarantine-after-drop 503, unquarantinable matrix 422 (missing/dup/mistyped id, non-object, non-JSON), capacity bounds, queue-full ordering + retry-after-slot-frees, raw-update restore, parse-error log redaction. Lifecycle (`axum_lifecycle_tests.rs`) — 6: bind-before-register, capacity-before-register, failed/cancelled registration releases port, register+delete on stop, real HTTP delivery. Integration — `webhook_axum_shutdown.rs` 2 (graceful stop with refuses-after-close; delete exactly once), `webhook_axum_receiver.rs` 2 (closed receiver 503 no-panic regression; unknown kind delivered until stop, then 503). | No oversized-body/413 test, no invalid-UTF-8 test, no missing-secret-header (vs wrong-secret) test, no malformed-format secret header (400) test, no test that `secret_token: None` accepts unauthenticated posts, no wrong-method/wrong-path test, no assertion on `setWebhook` payload fields (secret/certificate/max_connections) — lifecycle mock records only path+bind state, no `delete_webhook` failure test, no serve-error test (B6-D04), `TraceLayer` header logging unexamined. |
| REPLs | 1 test total: `repl_is_send` (`repl.rs:132-139`). | No behavioural test: handler routing, non-message discard, listener-error logging, ctrlc path, `CommandReplExt` (0 tests) — all unverified at this layer (dispatcher underneath is covered by B5's batch, not here). |
| Sugar | `request.rs` — 5 (reply_to, multipart reply_to, trace-adaptor variants, disable-link-preview incl. overwrite matrix). Star pagination integration (`tests/star_transaction_pagination.rs`) — 3 (short pages to empty, fallible error-once, legacy stop-on-error) + offset pure test (`star_transactions.rs:44-58`). | `BotMessagesExt` message-manipulation methods (forward/edit/pin/…) have no tests; macro-listed payloads beyond SendMessage/SendDocument are compile-checked only (each impl's trait bound is verified at compile time, behaviour is not). |
| utils/command | Unit 2 (`command.rs:586-654`) + extensive doctests + integration suites (`tests/command.rs`, `command_header_boundaries.rs`, `command_split_missing.rs`, `bot_commands_*.rs`). | `ParseError` is not `#[non_exhaustive]` (`command.rs:312-335`) — compat risk noted, untested by design. |
| utils/shutdown_token | 10 tests (`shutdown_token.rs:234-490`): late waiter, admission/completion interleavings, multi-waiter, restart-needs-new-completion, idle rejection, level-triggered `wait_for_changes` ×3, 4-thread concurrency stress. | Closed-watch-channel branches (`:87-93,127-131`) are unreachable by construction and untested; B6-D08 restart-after-cancel path has no test (and would panic). |
| utils/time | `markdown.rs` — 37 tests (main/LLM/HTML dialects, DST gap/fold, policies, bindings, redaction-adjacent rendering); `token.rs` — 1. | No direct unit tests for `model.rs` parsers, `normalize.rs`, `policy.rs` constructors, `bindings.rs` alias validation, or `error.rs:line_column` — coverage is indirect via markdown tests; no depth/fuzz test for nested-link recursion (`markdown.rs:909,1412,605` — first-delimiter semantics appear to bound depth, unproven). |
| Drafter | ~61 unit tests: `machine.rs` ≈35 (fake backends/limiters, paused-time tokio: coalescing, preview retry/disable, RetryAfter terminal retry, timeouts/deadlines, caller cancellation, InvalidPayload commit-keeps-alive, cleanup, observer-panic containment, generation stop), `telegram.rs` 12 (local HTTP mock backends, classification table, policy modes), `source.rs` 4 (close-wins-over-reopen), `limiter.rs` 5 (priority, per-chat penalty, pruning), `outbound.rs` 5 (permit/context accounting, admission-not-timed-out, RetryAfter penalty). | `observer.rs` metrics collector: 0 tests; `DraftConfig::validate` branches (`config.rs:45-77`): no direct tests; `DraftId::next` wrap (`backend.rs:209-217`): untested; backend-panic/poison paths (B6-D10) untested; double-snapshot behaviour (B6-D11) untested. |

## Open questions

1. **Body limit interplay:** does an app-level `DefaultBodyLimit::disable()` on a
   merged router actually override the webhook route's implicit 2 MiB default in
   Axum 0.8.9, and what is Telegram's maximum legitimate update size? (B6-D03)
2. **TraceLayer secret exposure:** `axum.rs:387` adds `TraceLayer::new_for_http()`;
   confirm tower-http 0.6 defaults do not log request headers (the secret header is
   removed from parts by the extractor at `:482-484`, but span creation may precede
   extraction).
3. **Webhooks-only feature intent:** is `webhooks` without `webhooks-axum` a
   supported configuration (manual `setWebhook` + `get_or_gen_secret_token`), or
   dead surface? (B6-D13)
4. **Polling ID monotonicity:** watermark logic assumes Telegram returns strictly
   increasing ids per batch; a non-monotonic batch would move `last_issued_offset`
   backwards (`polling.rs:455`). Server behaviour is trusted but unstated.
5. **Empty `allowed_updates=[]` server semantics** are asserted on the wire by tests
   (`polling_allowed_updates.rs:118-130`) but Telegram's interpretation is not
   documented in-tree.
6. **Webhook listener reuse:** `axum_no_setup` embeds one `ReceiverStream` in
   listener state (`axum.rs:394-401`); whether a second `as_stream()` generation
   after dropping the first is supported is unstated (polling explicitly supports
   generations; webhooks do not say).
7. **Rich-text recursion depth:** `scan`/`scan_html`/`render_fragment`/
   `collect_link_*`/`shift_node_ranges` recurse on link labels
   (`markdown.rs:605,909,1412,991-997`) with no depth cap; first-delimiter parsing
   (`:1642,1401`) seems to bound real depth, but no test or proof pins this for
   adversarial LLM/HTML input.
8. **Drafter snapshot determinism:** B6-D11 assumes user `snapshot()` may be
   non-deterministic; the trait contract (`source.rs:37-43`) requires bounded and
   non-blocking but is silent on determinism/idempotence.
9. **Star pagination restart semantics:** dropping the stream mid-pagination loses
   the offset (state lives in the unfold, `star_transactions.rs:23`); duplicates on
   re-creation from 0 are inherent but undocumented. A server that ignores `offset`
   would loop forever — accepted trust assumption?
10. **`set_reaction` sugar signature** (`sugar/bot.rs:53-54,172-174`) takes no
    reactions argument, unlike sibling methods that forward all mandatory
    parameters; callers must chain `.reaction(...)`. Intentional builder-passthrough
    or oversight?
11. **Wasm targets:** no `cfg(wasm*)` gating in scope while `axum` binds
    `TcpListener` and `ctrlc_handler` needs `tokio/signal`; which (if any) wasm
    targets are claimed supported for `webhooks-axum`/`ctrlc_handler` features?
12. **`StatefulListener` generic naming** in the `AsUpdateStream` impl
    (`stateful_listener.rs:60`) swaps `Sf`/`Hauf` parameter names versus the struct
    definition (`:18`); harmless because that impl does not use the stop-token
    field, but worth confirming intent during any refactor touching this type.
