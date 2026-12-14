# B5 — teloxide dispatching audit

Repository: Teloxide Fork, worktree `/home/chechulin/Projects/teloxide-audit-wt`,
HEAD `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`. Read-only audit; the only
file written by this batch is this report.

## Scope

In scope (read in full):

| Area | Files |
|---|---|
| Dispatching module root | `crates/teloxide/src/dispatching.rs` (247 lines) |
| Dispatcher | `crates/teloxide/src/dispatching/dispatcher.rs` (3061 lines, incl. ~1680 lines of unit tests) |
| Distribution key | `crates/teloxide/src/dispatching/distribution.rs` (9 lines) |
| Worker ownership (Emscripten) | `crates/teloxide/src/dispatching/workers_owner.rs` (48 lines) |
| Handler description / allowed updates | `crates/teloxide/src/dispatching/handler_description.rs` (229 lines) |
| `Update`/`Message` filter extensions | `crates/teloxide/src/dispatching/filter_ext.rs` (223 lines) |
| Handler extensions (command filters, dialogue entry) | `crates/teloxide/src/dispatching/handler_ext.rs` (509 lines) |
| Tracing wrapper | `crates/teloxide/src/dispatching/tracing.rs` (350 lines) |
| Typed reply filter | `crates/teloxide/src/dispatching/reply_to_message.rs` (36 lines) |
| Command cleanup helper | `crates/teloxide/src/dispatching/command_cleanup.rs` (200 lines) |
| Dialogue | `crates/teloxide/src/dispatching/dialogue.rs` (1082 lines), `dialogue/storage.rs` (23), `dialogue/get_chat_id.rs` (45), `dialogue/get_or_default.rs` (39) |
| Stop token/flag | `crates/teloxide/src/stop.rs` (94 lines) |
| Backoff | `crates/teloxide/src/backoff.rs` (32 lines) |
| Error handlers | `crates/teloxide/src/error_handlers.rs` (214 lines) |
| Nested instructions | `dispatching/AGENTS.md`, `dispatching/dialogue/AGENTS.md` |

Adjacent code read only where the in-scope contract cannot be understood
without it (not audited as B5-owned): `ShutdownToken` implementation in
`crates/teloxide/src/utils/shutdown_token.rs` (re-exported at
`dispatching.rs:232`), the polling listener's use of backoff/stop
(`crates/teloxide/src/update_listeners/polling.rs:523-546`), `dptree`
0.5.1 `DependencyMap` (clone/get semantics), and
`crates/teloxide/Cargo.toml` feature definitions. Dialogue storage
backends themselves live in `teloxide-storage`
(`dialogue/storage.rs:1-11`); only the re-export surface and the
`teloxide` integration tests are B5 scope.

Tests read in full: `crates/teloxide/tests/dialogue.rs`,
`dialogue_atomic.rs` (+ `tests/atomic_dialogue/mod.rs`),
`dialogue_contract_model.rs` (+ `tests/dialogue_contract/mod.rs`),
`di_reply_collision.rs`, `sqlite.rs`, `redis.rs`, `postgres.rs`,
`trace_storage.rs`, and the unit tests inside the source files above.

Out of scope: update listeners (polling/webhook internals, another
batch), `teloxide-storage` backend implementations, `dptree` internals,
`teloxide-core` types.

## Architecture

### Components

- **`DispatcherBuilder` → `Dispatcher`** (`dispatcher.rs:44-419`).
  The builder holds the bot client `R`, user `DependencyMap`, the
  `Arc<UpdateHandler<Err>>` (a `dptree::Handler<'static, Result<(), Err>,
  DpHandlerDescription>`, `dispatcher.rs:447`), three distinct error
  policies (handler `error_handler`, `worker_error_handler`, and the
  default/unhandled handler), a distribution function
  `fn(&Update) -> Option<Key>`, `worker_queue_size` (default 64,
  `dispatcher.rs:462`), and the optional global `update-queue-limit`
  semaphore. `build()` runs `dptree::type_check` against dependencies
  plus `R`, `Update`, `Me` (`dispatcher.rs:329-337`) and panics on
  mismatch (documented, `dispatcher.rs:310-312`).
- **Dispatch loop** (`start_listening`, `dispatcher.rs:573-630`): one
  sequential loop owned by `&mut self`. It selects between the
  level-triggered shutdown observation and `stream.next()`
  (`dispatcher.rs:613-616`), calls `process_update` inline, and runs
  idle-worker cleanup at the top of every iteration.
- **Keyed workers**: `HashMap<Key, Worker>` (`dispatcher.rs:409`). Each
  worker is a spawned task draining a bounded MPSC channel
  (`worker_queue_size`, default 64) strictly sequentially
  (`spawn_worker`, `dispatcher.rs:1056-1111`). Spawned on demand per
  distribution key (`dispatcher.rs:791-796`), removed from the map while
  a send is in flight and put back afterwards (`dispatcher.rs:805-817`).
- **Default worker**: a single worker for `None` keys
  (`dispatcher.rs:411`), implemented as
  `ReceiverStream::for_each_concurrent(None, …)`
  (`dispatcher.rs:1121-1149`) — unbounded handler concurrency, buffered
  only by the 64-slot channel that the stream keeps draining into
  futures.
- **Worker task spawn**: `tokio::spawn` normally;
  `tokio::task::spawn_local` only on
  `target_os = "emscripten"` with feature `workers`, where the handle
  is wrapped so that dropping it aborts the task
  (`dispatcher.rs:989-1054`, `workers_owner.rs:14-20`). On all other
  targets dropping a `JoinHandle` detaches the task.
- **Per-update execution** (`handle_update`, `dispatcher.rs:1154-1174`):
  clone the shared `DependencyMap`, insert the `Update`, run
  `handler.dispatch(deps)`. Exit codes: `Break(Ok)` → nothing;
  `Break(Err)` → `error_handler`; `Continue` → `default_handler`.
  The whole future is wrapped in `catch_unwind`
  (`handle_update_catching_panics`, `dispatcher.rs:1178-1207`); a panic
  is reported as `WorkerError::HandlerPanicked` through
  `worker_error_handler`, itself wrapped panic-safe
  (`report_worker_error`, `dispatcher.rs:1212-1229`).
- **Global queue limit** (feature `update-queue-limit`): an owned
  semaphore permit travels inside the channel item
  (`UpdateWithPermit`, `dispatcher.rs:431-435`), acquired before
  queueing (`dispatcher.rs:719-732`) and released when the update stops
  being queued/running. Without the feature the channel item is exactly
  the bare `Update`. The limit is explicitly *not* a memory cap
  (batch buffered in the listener, one pulled-but-unadmitted update,
  idle workers — `dispatcher.rs:159-170`).
- **Shutdown plumbing**: two different mechanisms.
  `stop.rs` (`mk_stop_token`, lines 11-17) pairs an `AbortHandle` token
  with an `Abortable<Pending<Infallible>>` flag; used by listeners
  (polling/webhook) so the dispatcher can stop the *source*.
  `ShutdownToken` (`utils/shutdown_token.rs`, re-exported at
  `dispatching.rs:232`) is the dispatcher lifecycle state machine
  (below). Ctrl-C, when enabled, spawns an unstored task that loops on
  `tokio::signal::ctrl_c()` and calls `token.shutdown()`
  (`dispatcher.rs:959-977`).
- **Dialogue integration**: `dialogue::enter` (`dialogue.rs:365-385`)
  is two `dptree` filters: extract `ChatId` via `GetChatId`
  (`dialogue/get_chat_id.rs:11-45`), then resolve the stored state via
  the staged `resolve_enter_dialogue` (`dialogue.rs:430-519`):
  `observe_dialogue` → present returns it; absent/undecodable goes
  through `recover_dialogue` (conditional, backend-provided) with a
  legacy single-upsert fallback only for a genuine miss on a backend
  reporting `Unsupported`. Storage types are re-exported from
  `teloxide-storage` (`dialogue/storage.rs:8-23`); the V2 surface is
  deliberately not re-exported there.
- **Filters**: `UpdateFilterExt`/`MessageFilterExt` are sealed traits
  generating `filter_map` handlers over core getters
  (`filter_ext.rs:15-223`), each `Update` filter carrying a
  `DpHandlerDescription::of(AllowedUpdate::…)` so the dispatcher can
  hint allowed updates to the listener (`dispatcher.rs:562-565`).
  `filter_command`/`filter_mention_command` (`handler_ext.rs:143-191`)
  parse via `BotCommands` against the bot's primary username, retrying
  once with an active alias on `WrongBotName` (`parse_for_me`,
  `handler_ext.rs:105-121`); the mention variant calls the parser up to
  three times per message (documented, `handler_ext.rs:159-163`).
- **Tracing wrapper** (`tracing.rs:35-68`, feature `tracing`): the span
  factory runs before the wrapped handler's filters, carries the
  factory's DI obligations prepended to the inner signature, and
  preserves the inner `DpHandlerDescription`.
- **Backoff** (`backoff.rs:11-14`): `min(error_count, 6)` exponent,
  1s…64s cap, no jitter. Consumed only by the polling listener, which
  resets the count on success/`Retry-After` and increments after
  computing the delay (`polling.rs:492,523-534`).

### Sequence: one update, normal and failure paths

```mermaid
sequenceDiagram
    participant Main as user main / dispatch()
    participant Disp as Dispatcher loop (&mut self)
    participant Listener as UpdateListener stream
    participant W as keyed worker task OR default worker
    participant H as dptree handler tree
    participant EH as error policies

    Main->>Disp: try_dispatch_with_listener(...)
    Disp->>Disp: get_me().await, insert Me + Bot into deps (dispatcher.rs:558-560)
    Disp->>Listener: hint_allowed_updates(handler.description())
    Disp->>Disp: state.start_dispatching() -> Running (dispatcher.rs:583)
    loop each iteration
        Disp->>Disp: remove_inactive_workers_if_needed()
        Disp->>Disp: select(wait_for_changes, stream.next())
        Listener-->>Disp: Ok(Update)
        Disp->>Disp: process_update: listener Err -> listener error handler (catch_unwind)
        Disp->>Disp: Malformed/Error kind -> log + drop (no permit, no handler)
        Disp->>Disp: distribution_f(&upd) under catch_unwind; panic -> log + drop
        opt feature update-queue-limit
            Disp->>Disp: acquire_owned().await (backpressure; blocks loop)
        end
        Disp->>W: tx.send(item).await  (worker removed from map meanwhile)
        alt send fails (channel closed / worker dead)
            Disp->>Disp: await_worker_termination(old handle)
            Disp->>W: spawn fresh worker, retry send exactly once
            alt retry also fails
                Disp->>EH: WorkerError::UpdateUndeliverable { update, first, retry }
            else retry ok
                Disp->>EH: WorkerError::WorkerTerminated { first }
            end
        end
        W->>H: handle_update_catching_panics: clone deps, insert Update, dispatch(deps)
        alt Break(Ok)
            H-->>W: done
        else Break(Err)
            W->>EH: error_handler.handle_error(err)
        else Continue
            W->>EH: default_handler(update)  (default: warn-log full update)
        else panic anywhere in chain
            W->>EH: WorkerError::HandlerPanicked { update_id, message }
        end
    end
    Main->>Disp: ShutdownToken::shutdown() -> Running becomes ShuttingDown
    Disp->>Listener: stop_token.stop() (stop.rs AbortHandle)
    loop drain remaining stream
        Disp->>W: process_update for each remaining update
    end
    Disp->>W: drop all tx, await all worker handles (FuturesUnordered)
    Disp->>Disp: state.done() -> Idle, completions += 1 if was ShuttingDown
```

### State machine: dispatcher lifecycle

Canonical state lives in `ShutdownToken`/`DispatcherState`
(`utils/shutdown_token.rs:188-232`): a `Mutex<Lifecycle{phase,
completions}>` plus a `watch` version used only to wake observers.
Transitions (admission, join, completion) are each a single lock
transition (`shutdown_token.rs:51-71,153-170`).

```mermaid
stateDiagram-v2
    [*] --> Idle: Dispatcher::new (build)
    Idle --> Running: start_dispatching() in start_listening<br/>(panics if not Idle)
    Running --> ShuttingDown: ShutdownToken::shutdown()<br/>admission, target = completions+1
    ShuttingDown --> ShuttingDown: shutdown() joins in-flight<br/>same target
    Running --> Idle: stream ends (None) -> done()<br/>completions unchanged
    ShuttingDown --> Idle: listener stopped + stream drained<br/>+ workers drained -> done(), completions += 1<br/>all waiters (incl. late) resolve
    Idle --> Running: dispatcher restarted (dispatch again)
    Idle --> Idle: shutdown() while idle -> Err(IdleShutdownError)
```

Worker sub-lifecycle (per key): `spawned (is_waiting=true)` →
`recv item (is_waiting=false, ActiveWorkerGuard +1)` → `processing` →
`is_waiting=true` → loop. Termination is classified from the
`JoinHandle` result as `Finished | Panicked{message} | Cancelled`
(`dispatcher.rs:1360-1368`). Keyed-worker cleanup closes the channel of
workers that look idle (`tx.capacity() == queue_size && is_waiting`,
Relaxed loads) and awaits them (`dispatcher.rs:884-924`); abnormal
results there are reported via `worker_error_handler`, while abnormal
terminations during final shutdown are only logged
(`dispatcher.rs:940-944`, documented at `dispatcher.rs:96-97`).

Dialogue `enter` sub-state-machine (`dialogue.rs:430-519`):
`observe` → `Present` (continue) | `Absent` → conditional recover →
`Recovered`/`Existing` (continue) / `Unsupported` → single legacy
upsert → continue or error-path; `Undecodable` → only in explicit
`"default"` env mode conditional recover, otherwise error-path with
the row preserved; any transport/decode `Err` → error-path
(log-and-skip for unset/`"panic"`/`"default"`, panic for any other env
value), never a blind retry write after an ambiguous failure.

### Features and targets

| Feature / target | Effect in scope | Evidence |
|---|---|---|
| `ctrlc_handler` (in default features) | Ctrl-C spawned task; `enable_ctrlc_handler()` | `Cargo.toml:21,83`; `dispatcher.rs:127-131,959-977` |
| `update-queue-limit` | `Option<OwnedSemaphorePermit>` in every channel item (+16 B pinned by test); `update_queue_limit()` builder; **not** in `full` | `Cargo.toml:40,102-124`; `dispatcher.rs:54-55,198-205,2904-2912` |
| `atomic-dialogue-storage` | `Dialogue::get_or_default_atomic`, `insert_if_absent`, `AtomicInitError`; gates `AtomicStorage` re-export. Does **not** switch `dialogue::enter` to the atomic path | `Cargo.toml:73`; `dialogue.rs:274-331`; `dialogue/storage.rs:13-14` |
| `sqlite-storage-{nativetls,rustls}`, `postgres-storage-{…}`, `redis-storage` | Re-export `SqliteStorage`/`PostgresStorage`/`RedisStorage` (+ errors) from `teloxide-storage` | `Cargo.toml:54-70`; `dialogue/storage.rs:16-23` |
| `cloudflare-sqlite-storage`, `turso-storage` | Forwarded to `teloxide-storage` in `Cargo.toml`, but **no re-export** exists under `crates/teloxide/src` and neither is in `full` | `Cargo.toml:25,71,102-124`; grep over `crates/teloxide/src` |
| `typed-reply-filter` | `filter_reply_to_message_typed` + `ReplyToMessage` wrapper type (avoids `Message` DI collision) | `Cargo.toml:32`; `dispatching.rs:226-227,240-241`; `reply_to_message.rs:28-36` |
| `command-cleanup` | `cleanup_command_on_success` helper | `Cargo.toml:81`; `dispatching.rs:219-220,246-247` |
| `tracing` | `UpdateHandlerTracingExt::instrument_with{,_async}` | `Cargo.toml:85`; `dispatching.rs:229-230,243-244` |
| `workers` + `target_os="emscripten"` | `spawn_local`, abort-on-drop worker handle; Tokio built with `rt` only (vs `rt-multi-thread` elsewhere) | `Cargo.toml:24,157-161`; `dispatcher.rs:989-1054` |
| `macros` | Only gates `BotCommands` derive used by `filter_command` tests/examples; not required by dispatching code itself | `handler_ext.rs:194` test cfg |

## Contracts & invariants

Delivery / ordering (from code, not comments alone):

1. **Per-key FIFO, sequential completion.** One dispatch loop sends to
   a key's channel in stream order and the keyed worker drains its
   channel one item at a time (`dispatcher.rs:1072-1107`), so same-key
   handlers start *and finish* in admission order. Different keys run
   concurrently. `None`-key updates have **no order guarantee**
   (completion order is scheduler-dependent; the limit test asserts
   only the processed set, `dispatcher.rs:2069-2074`).
2. **Default key = chat id** (`distribution.rs:7-9`), which coincides
   with the dialogue storage key for `Upd = Update`
   (`get_chat_id.rs:23-27`, `dialogue.rs:373-376`). Nothing type-links
   a custom distribution function to the dialogue key (see B5-D07).
3. **At-most-once per admission; no dedupe; limited retry.** A handler
   runs at most once for an accepted channel send. The only retry is
   transport-level: if `send` fails because the worker died, exactly
   one retry to a fresh worker (`dispatcher.rs:736-776`); a second
   failure reports `UpdateUndeliverable` and drops the update.
   Handler `Err`, handler panic, dialogue-enter failure,
   distribution-function panic, and malformed/error kinds are never
   retried. If the *listener* redelivers an `UpdateId` (offset not
   committed), the handler runs again — there is no seen-ID dedupe in
   the dispatcher.
4. **Backpressure boundaries.** Per-worker bound is only the channel
   (default 64). Total in-flight is unbounded by default (B5-D01);
   with `update-queue-limit` the bound counts queued + running across
   all workers, and acquiring blocks the dispatch loop (hence the
   source) — including during graceful shutdown, which waits for the
   pending admission to complete first (`dispatcher.rs:172-175`).
5. **Panic containment (requires `panic="unwind"`, documented at
   `dispatcher.rs:103-105`).** Contained boundaries: handler chain
   incl. `error_handler`/`default_handler`
   (`dispatcher.rs:1194-1197`), `worker_error_handler` invocations
   (`dispatcher.rs:1219-1220`), listener error handler incl.
   synchronous panics before the future is returned
   (`dispatcher.rs:647-651`), distribution function
   (`dispatcher.rs:688`). Unknown panic payloads are intentionally
   leaked via `mem::forget` instead of risking a double panic in the
   payload destructor (`dispatcher.rs:1263-1268`).
6. **Shutdown is level-triggered and graceful.** A stop recorded
   before the loop polls the stream still wins (canonical state check
   before `stream.next()`, `dispatcher.rs:591-608`); already-admitted
   updates always drain (drop all senders, await handles,
   `dispatcher.rs:928-948`). An admitted `shutdown()` future resolves
   when its cycle completes, even if first polled afterwards
   (`utils/shutdown_token.rs:48-96`); if the dispatch task itself is
   cancelled first, the future stays pending forever (documented
   there, lines 43-47 — see B5-D04). Workers are drained, never
   aborted, on the normal shutdown path.
7. **No `unsafe`** anywhere in scope (grep: zero hits).
   Concurrency primitives: one `std::Mutex` inside `ShutdownToken`
   (short sections, poison → `expect` panic,
   `utils/shutdown_token.rs:57,137,160-161`), `AtomicBool`/`AtomicU32`
   with `Relaxed` ordering for worker activity metrics
   (`dispatcher.rs:1073,1106,1238-1248`), Tokio MPSC, one optional
   semaphore. No lock is held across an `.await` in production code in
   scope.
8. **Dialogue invariants**: success is reported only after the backend
   confirms the write (`dialogue.rs:240,255`); `enter` never
   blind-overwrites after a read/recovery failure and constructs
   `D::default()` only on a miss in `"default"` mode, never on a hit
   (`dialogue.rs:458-470`); error logs carry the stage only, never the
   storage error payload (`dialogue.rs:521-530`); unconditional
   `update`/`reset`/`exit` are last-write-wins with no version check,
   and `exit` on a missing key surfaces the backend's
   not-found error (`dialogue.rs:259-270`; backends' tests assert
   `DialogueNotFound`, e.g. `tests/sqlite.rs:95-99`).
9. **Stop token**: `stop()` is idempotent; clones of the flag observe
   it (`stop.rs:33-48`, tested `stop.rs:82-93`). Dropping the token
   without stopping leaves the flag pending forever.
10. **Backoff**: monotonic 1,2,4,…,64,64… with `error_count.min(6)`
    (`backoff.rs:11-14`); the polling listener resets on success and
    on `Retry-After` (`polling.rs:492,523-526`).

## Defects

Severity: **High** = can lose updates / exhaust resources by default;
**Medium** = loses updates or correctness under plausible conditions;
**Low** = robustness, observability, or maintainability.

### B5-D01 — High — Total concurrency and worker count are unbounded by default

- **Evidence**: default worker uses `for_each_concurrent(None, …)`
  (`dispatcher.rs:1121`); one worker task is spawned per distribution
  key on demand (`dispatcher.rs:791-796`); the docs themselves state
  the total is unbounded and the per-worker bound "does not cap the
  total" (`dispatcher.rs:148-152`). The bounding feature
  `update-queue-limit` is opt-in, off by default, and absent from
  `full` (`Cargo.toml:40,102-124`). A test pins the unbounded
  behaviour as current contract (`dispatcher.rs:1988-2022`,
  `update_concurrency_is_unbounded_without_a_global_limit`).
- **Impact**: a fast source (webhook burst, batched polling) plus slow
  handlers grows tasks/futures without limit; distinct-key floods
  also accumulate idle workers (see B5-D09).
- **Recommendation**: give the default worker a bounded concurrency
  (e.g. a `for_each_concurrent(Some(n))` default or an internal
  semaphore) and/or include a sane `update_queue_limit` in `full`;
  document the residual unbounded paths in `WorkerQueueSize` docs.
  Any default change is breaking and needs its own approval — minimum
  step is surfacing the existing knob in `full`/docs was already
  considered and rejected there (`dispatcher.rs:144-147`), so record
  that decision explicitly in the builder docs.

### B5-D02 — Medium — Updates buffered in a dead worker's channel are silently lost (and can be overtaken)

- **Evidence**: once `tx.send(item).await` succeeds the update is
  considered delivered (`dispatcher.rs:805-817`). If the worker task
  is then aborted (runtime shutdown, external abort, panic outside
  the containment boundary), its receiver is dropped together with
  the queued items. The next update for that key hits the closed
  channel and triggers respawn + single retry of *that* update
  (`dispatcher.rs:736-750`), which is then processed normally —
  while the older buffered updates were already dropped with the
  receiver. Only the triggering update's retry/termination is
  reported; lost buffered updates are never enumerated. Tests cover buffered survival across *handler*
  panics (contained, `dispatcher.rs:1704-1742`) and respawn of an
  *idle* aborted worker (`dispatcher.rs:1630-1671`), but not buffered
  items at abort time.
- **Recommendation**: when a worker task terminates abnormally, if
  obtainable report how many queued items were dropped; otherwise
  document the at-most-once-on-abort semantics in
  `WorkerTermination` docs and add a buffered-at-abort test pinning
  the chosen behaviour.

### B5-D03 — Medium — No handler timeout or shutdown grace bound: one stuck handler stalls its key, then the loop, then shutdown

- **Evidence**: keyed worker awaits `handle_update_catching_panics`
  with no timeout (`dispatcher.rs:1094-1104`); the dispatch loop
  awaits `process_update` (hence the channel send,
  `dispatcher.rs:805`) without racing the shutdown observation — the
  `select` only wraps `stream.next()` (`dispatcher.rs:613-621`).
  Final shutdown awaits every worker handle unconditionally
  (`dispatcher.rs:936-947`). A handler blocked on an event that only
  a later update could produce deadlocks the key (and, with the
  global limit exhausted, the whole dispatcher) by construction.
- **Recommendation**: optional per-update timeout and a two-phase
  shutdown (grace period, then abort) as builder options; at minimum
  document that graceful shutdown has no upper bound and that
  handlers must be cancellation-safe/self-limiting.

### B5-D04 — Medium — Cancelling the dispatch future bricks the `Dispatcher` and leaks detached workers

- **Evidence**: `start_dispatching()` runs at loop entry
  (`dispatcher.rs:583`) and `done()` only at normal loop exit
  (`dispatcher.rs:629`); there is no `Drop` impl for `Dispatcher`
  (grep: none) to reset the phase. If the future owning `&mut self`
  is dropped mid-cycle (e.g. `tokio::time::timeout` around
  `dispatch_with_listener`), the `ShutdownToken` stays `Running`
  forever: an accepted `shutdown()` future never resolves
  (`utils/shutdown_token.rs:43-47` documents this for the waiter),
  and re-entering dispatch panics with "Dispatching is already
  running" (`utils/shutdown_token.rs:135-143`). Keyed/default worker
  `JoinHandle`s are dropped detached on non-Emscripten targets
  (`dispatcher.rs:1045-1054`), so tasks keep running with channels
  whose senders live in the still-owned `Dispatcher` map. The
  Emscripten path aborts on drop (`dispatcher.rs:1029-1034`) and its
  requirement is documented (`dispatcher.rs:541-546`) — the host
  path has no equivalent note.
- **Recommendation**: an RAII guard in `start_listening` that calls
  `done()`/aborts worker handles on drop, or explicitly document
  "a `Dispatcher` whose dispatch future was cancelled must be
  dropped, never reused" on `try_dispatch_with_listener`, plus a
  cancellation test.

### B5-D05 — Medium — Default logging handlers emit full update payloads

- **Evidence**: the default unhandled handler is
  `log::warn!("Unhandled update: {upd:?}")` (`dispatcher.rs:468-471`);
  the default `worker_error_handler` is `LoggingErrorHandler`, which
  formats the error with `{:?}` (`error_handlers.rs:210-211`), and
  `WorkerError::UpdateUndeliverable` derives `Debug` over
  `Box<Update>` (`dispatcher.rs:1297-1326`), so an undeliverable
  update's full contents (message text, etc.) reach the logs. This
  contradicts the deliberate redaction elsewhere in the same file:
  malformed updates log only id + byte count
  (`dispatcher.rs:664-672`) and dialogue failures log only the stage
  (`dialogue.rs:521-530`). Note updates dropped by a dialogue storage
  failure also surface here as generic "unhandled" (B5-D06).
- **Recommendation**: default handlers should log update id/kind and
  lengths only; give `WorkerError` a manual redacting `Debug` (its
  `Display` already uses only the id, `dispatcher.rs:1340-1345`).

### B5-D06 — Medium — Several drop paths bypass the error policies, masking causes as "unhandled"

- **Evidence**: (a) a panicking distribution function drops the
  update with a log line only — neither `error_handler` nor
  `worker_error_handler` sees it (`dispatcher.rs:688-702`), unlike
  handler panics which are reported (`dispatcher.rs:1199-1206`);
  (b) malformed/error updates are quarantined with a log only
  (`dispatcher.rs:663-686`); (c) a dialogue storage failure makes
  `enter` return `None` (chain `Continue`,
  `dialogue.rs:377-384`), so the update reaches `default_handler` as
  an ordinary unhandled update (`dispatcher.rs:1169-1172`) unless a
  fallback branch picks it up — the storage cause is invisible to
  the configured policies/metrics.
- **Recommendation**: route (a) and (b) through `worker_error_handler`
  as new non-exhaustive `WorkerError` variants, and consider a typed
  signal for dialogue-enter rejection (or document prominently that
  `enter` failures are indistinguishable from unhandled updates).

### B5-D07 — Medium — Ordering guarantee silently depends on the custom distribution key matching the dialogue key

- **Evidence**: the default key is the chat id
  (`distribution.rs:7-9`) and the docs note it pairs with dialogues
  (`dispatcher.rs:239-244`), but `distribution_function` accepts any
  `fn(&Update) -> Option<Key>` (`dispatcher.rs:272-276`) with no
  stated obligation to refine the storage key. With `None` keys, a
  user-id key, or a `GetChatId` impl that disagrees with
  `Update::chat()` (e.g. `Upd = Message` for an update whose chat
  differs, or a manually constructed `Dialogue` for a replied-to
  message's chat), concurrent handlers perform unconditional
  last-write-wins `Dialogue::update` calls (`dialogue.rs:250-270`)
  and can lose transitions. This is exactly the hazard the nested
  `AGENTS.md` files warn about; the code carries no runtime or
  type-level guard.
- **Recommendation**: state the contract in `distribution_function`
  docs ("keys must partition at least as finely as every dialogue
  chat id the handlers touch; `None` disables dialogue ordering"),
  and add an integration test: custom `None` distribution + two
  concurrent same-chat enables demonstrating the lost update, so the
  contract is pinned.

### B5-D08 — Low — `worker_queue_size(0)` (or huge) is accepted, then panics inside the dispatch loop

- **Evidence**: the setter stores any `usize` unchecked
  (`dispatcher.rs:137-139`); worker spawn calls
  `tokio::sync::mpsc::channel(queue_size)` (`dispatcher.rs:1065,1117`)
  — Tokio's bounded channel panics on capacity 0. The spawn happens
  on the dispatch-loop task (`dispatcher.rs:792-793,799`), outside
  every `catch_unwind`, so the first update for a key kills the
  dispatch task and the update. Contrast the validated
  `update_queue_limit` (`dispatcher.rs:199-205`).
- **Recommendation**: assert `size >= 1` (and a sane upper bound) in
  the setter or `build()`, mirroring `update_queue_limit`, with a
  `should_panic` test.

### B5-D09 — Low — Idle-worker retention is governed by a monotonic historical peak; cleanup uses stale-prone heuristics and awaits sequentially in the loop

- **Evidence**: `max_number_of_active_workers` only ever grows
  (`fetch_max`, `dispatcher.rs:1239-1241`) and cleanup runs only when
  `workers.len() > max` (`dispatcher.rs:872-881`), so up to the
  historical peak of idle workers (each with a 64-slot channel) are
  retained indefinitely. Eligibility is `tx.capacity() == queue_size
  && is_waiting` under `Relaxed` loads (`dispatcher.rs:888-891`,
  `1073,1106`); the code itself notes the window where a worker has
  received an item but not yet stored `is_waiting=false`
  (`dispatcher.rs:907-909`) — in that case the sequential `await` of
  handles (`dispatcher.rs:906-923`) stalls the dispatch loop until
  that handler finishes. The default worker is never idle-cleaned
  (its `is_waiting` is a constant `true`, `dispatcher.rs:1151`) and
  never feeds the active counter.
- **Recommendation**: evict by idle TTL/last-use rather than peak
  concurrency, join removed handles concurrently
  (`FuturesUnordered`, as final shutdown already does), and use
  `Acquire`/`Release` (or channel `is_closed`/len) for the waiting
  flag if the race is to be closed rather than tolerated.

### B5-D10 — Low — Public `Dialogue::get_or_default` can return a different value than it stored

- **Evidence**: documented at `dialogue.rs:200-208`: the public
  method constructs the stored default and then a *second* fresh
  default to return (`dialogue.rs:222`), so a nondeterministic
  `Default` yields stored ≠ returned. `dialogue::enter` avoids this
  via the clone-aware `fresh_policy` (`dialogue/get_or_default.rs:25-27`,
  used at `dialogue.rs:470`), but the public API keeps the trap; the
  integration tests pin the safe behaviour only for `enter`
  (`tests/dialogue.rs:364-415`).
- **Recommendation**: converge the public method on the same
  clone-aware policy (requires an `D: Clone` bound — breaking) or
  deprecate it in favour of `get` + `update`; at minimum cross-link
  the two docs.

### B5-D11 — Medium — `enter` atomicity is backend-dependent; the `Unsupported` fallback is non-atomic on miss and stuck-forever on undecodable data

- **Evidence**: on a genuine miss with a plain `Storage` backend
  (`recover_dialogue` → `Unsupported`), `enter` falls back to a
  single unconditional upsert, documented non-atomic
  (`dialogue.rs:425-428,479-495`): two concurrent initializers (other
  processes, or same process under a custom distribution — B5-D07)
  can each return their own candidate while the last write wins.
  On an undecodable row with `Unsupported`, `enter` can never repair
  it via the framework (`dialogue.rs:496-503`). The
  `atomic-dialogue-storage` feature does not change `enter`'s path
  (it only adds `Dialogue` methods, `dialogue.rs:274-331`), so
  enabling it does not by itself make `enter` atomic. Which shipped
  backends override `recover_dialogue` lives in `teloxide-storage`
  (out of B5 scope) and is not stated at the `enter` call site.
- **Recommendation**: publish a per-backend matrix (conditional
  recover supported?) in the `enter` docs; consider routing
  `AtomicStorage` backends through `get_or_default_atomic` when the
  trait bounds allow, or state plainly that they are independent
  mechanisms.

### B5-D12 — Low — Panics in `error_handler`/`default_handler` are misreported as handler panics

- **Evidence**: `handle_update` runs handler dispatch, the
  `error_handler` await, and the `default_handler` await inside one
  future (`dispatcher.rs:1166-1172`) under one `catch_unwind`
  (`dispatcher.rs:1194-1197`); every panic becomes
  `WorkerError::HandlerPanicked { update_id, … }`
  (`dispatcher.rs:1201-1205`). A panicking user error policy is
  thereby indistinguishable from a panicking endpoint in metrics.
- **Recommendation**: catch the outer dispatch and the two policy
  invocations separately, or add a `source` field to
  `HandlerPanicked`.

### B5-D13 — Low — Ctrl-C task is leaked per built dispatcher and can die silently

- **Evidence**: `setup_ctrlc_handler_inner` spawns a task whose
  handle is discarded (`dispatcher.rs:961-976`); it loops forever
  holding a `ShutdownToken` clone, so every `enable_ctrlc_handler()`
  build (including restarts of the same `Dispatcher`) leaves a
  permanent task behind. `tokio::signal::ctrl_c().await.expect(…)`
  (`dispatcher.rs:963`) panics inside that unobserved task if signal
  registration fails, silently disabling Ctrl-C.
- **Recommendation**: tie the task's lifetime to the `Dispatcher`
  (store an `AbortHandle`, abort on drop/`done()`), log instead of
  `expect`, and consider exiting the loop after a successful
  shutdown instead of waiting for a second signal.
  (Also note: a second Ctrl-C during graceful shutdown only *joins*
  the in-flight shutdown — there is no force-abort path.)

### B5-D14 — Low — Bootstrap panics and silent dependency overwrites

- **Evidence**: `dispatch_with_listener` `.expect()`s the
  `get_me` result away (`dispatcher.rs:528-531`), discarding the
  `RequestError` that `try_dispatch_with_listener` returns
  (`dispatcher.rs:558`); the `dispatch_with_listener` docs
  (`dispatcher.rs:515-518`) do not mention the panic. Both paths
  unconditionally overwrite any user-supplied `Me`/bot dependency
  ("FIXME: there should be a way to check if dependency is already
  inserted", `dispatcher.rs:557-560`), including on every restart.
- **Recommendation**: document the panic on `dispatch_with_listener`
  (or deprecate it toward `try_`), and warn-or-error when the
  dependencies already contain `Me`/`R`.

### B5-D15 — Low — Per-update `DependencyMap` clone; per-iteration watch subscription; filter value clones

- **Evidence**: every update clones the whole `DependencyMap`
  (`dispatcher.rs:1163`; dptree's map is a `BTreeMap<TypeId,
  Dependency>` whose clone allocates per entry — verified in the
  dptree 0.5.1 source) and each worker spawn clones it again
  (`worker_deps`, `dispatcher.rs:855-863`). The `Update` itself is
  *not* deep-cloned by the dispatcher (moved into the channel, then
  Arc-wrapped by `insert`, `dispatcher.rs:1164`), but injected
  handler parameters are cloned by dptree, and `MessageFilterExt`
  closures clone extracted values (`filter_ext.rs:69,74`). The loop
  also creates a fresh `wait_for_changes` future (watch subscribe +
  mutex lock) per iteration (`dispatcher.rs:613`). No benchmark in
  scope quantifies this; it is an O(#deps) allocation per update.
- **Recommendation**: measure first (per repo policy); if it matters,
  the fix belongs upstream in dptree (persistent/COW map) — record
  the per-update clone as a known cost in the `handle_update` docs
  meanwhile.

### B5-D16 — Low — Stale docs and dead surface

- **Evidence**: `stack_size()` is a deprecated no-op retained in the
  builder (`dispatcher.rs:207-214`); a bare TODO for webhook
  message responses (`dispatcher.rs:443-444`); `HandlerExt::
  enter_dialogue` docs describe the old env semantics — "`panic`
  will return the initial behaviour" (`handler_ext.rs:53-56`) —
  whereas `"panic"` is now an alias of unset/log-and-skip
  (`dialogue.rs:147,351-352`); `dialogue::enter` docs still call
  conditional recovery "a follow-up" (`dialogue.rs:347-348`) though
  it is implemented (`dialogue.rs:418-429`); `filter_ext.rs` carries
  file-level `allow(deprecated)`/`allow(clippy::…)` plus two FIXME
  macro limitations (`filter_ext.rs:1-3,61-63,81-82`);
  `DefaultKey` is public but has no constructor/accessor/`From`
  (opaque, `distribution.rs:3-9`), so downstream code can neither
  build nor inspect the default key type it must name in signatures;
  `cloudflare-sqlite-storage`/`turso-storage` features forward to
  `teloxide-storage` with no re-export through `teloxide`
  (`Cargo.toml:25,71`, `dialogue/storage.rs:8-23`).
- **Recommendation**: doc sweep for the two env-behaviour texts;
  either re-export the Cloudflare/Turso storages through
  `dialogue::storage` or remove/mark the forwarding features;
  consider `impl From<ChatId> for DefaultKey` plus an accessor.

### B5-D17 — Low — Backoff has no jitter; retries are synchronized across pollers

- **Evidence**: `exponential_backoff_strategy` is a pure capped
  exponential (`backoff.rs:11-14`); the polling listener sleeps
  exactly the returned duration (`polling.rs:529-536`). Every
  poller that failed together retries together (thundering herd on
  recovery), and after a `Retry-After` the counter resets, so the
  pattern can repeat immediately (`polling.rs:523-526`).
- **Recommendation**: add optional jitter (e.g. full-jitter variant
  strategy) without changing the existing default's timings
  silently; document that custom strategies receive the pre-reset
  count semantics of `polling.rs:529-530`.

### B5-D18 — Low — `LoggingErrorHandler` logs eagerly, before its future is polled

- **Evidence**: `handle_error` executes `log::error!(…)` synchronously
  and only then returns `Box::pin(async {})`
  (`error_handlers.rs:210-213`), unlike the lazy-future contract the
  trait advertises (`#[must_use = "Futures are lazy…"]`,
  `error_handlers.rs:11-12`). Dropping the returned future (e.g. a
  caller that builds `on_error(..)` futures without awaiting) still
  emits the log; in the dispatcher all policies are awaited, so this
  is an API-consistency wart, not a dispatcher bug.
- **Recommendation**: move the log inside the async block, or
  document the eager logging.

## Test coverage

Local verification (this worktree, `TMPDIR` pointed at
`target/tmp` because `/tmp` is quota-limited on this machine):

- `cargo test -p teloxide --lib dispatching` — **PASS** (42 passed,
  1 ignored: the macros-gated placeholder in `handler_description.rs`).
- `cargo test -p teloxide --lib --features macros -- dispatching::`
  — **PASS** (49 passed, 0 ignored).
- `cargo test -p teloxide --lib --features update-queue-limit
  dispatching::dispatcher` — **PASS** (33 passed).
- `cargo test -p teloxide --lib --features tracing
  dispatching::tracing` — **PASS** (7 passed).
- `cargo test -p teloxide --features macros
  --features atomic-dialogue-storage --test dialogue --test
  dialogue_atomic` — **PASS** (7 + 3 passed).

Coverage by area (all in-tree, read during this audit):

- **Dispatcher panic containment** (`dispatcher.rs:1585-1935`):
  keyed worker survives repeated handler panics on the same task and
  reports each (`handler_panic_is_contained…`); buffered updates
  survive a blocking-then-panicking handler in order; default-worker
  panic does not cancel siblings; panicking
  `worker_error_handler` contained in all three contexts (keyed,
  default siblings, dispatcher during retry); `panic_any` payload
  with a panicking destructor contained and leaked safely; active
  worker counter balanced after abort; synchronous-panic listener
  error handler and panicking distribution function contained;
  termination classification (`Panicked` message / `Cancelled` /
  `Finished`) unit-tested.
- **Worker lifecycle**: dead idle worker respawned with exactly one
  retry and `WorkerTerminated{Cancelled}` reported
  (`dispatcher.rs:1630-1671`); both-workers-dead →
  `UpdateUndeliverable` with the update preserved
  (`dispatcher.rs:2248-2273`, test-only `dead_worker_factory`);
  idle cleanup reports nothing (`dispatcher.rs:1674-1701`); shutdown
  with a dead worker does not panic and reports nothing through the
  policy (log-only path, `dispatcher.rs:1785-1808`).
- **Lifecycle integration** (mock Bot API over real HTTP):
  full shutdown → restart processes the next cycle's update with
  late-polled shutdown futures resolving (`dispatcher.rs:2601-2691`);
  an always-ready listener cannot starve shutdown and no admitted
  update is lost or duplicated (contiguous ID assertion,
  `dispatcher.rs:2752-2804`).
- **Queue limit** (`update-queue-limit` cfg): bounds concurrency at
  2 across 5 gated updates; permit released on handler panic, on
  undeliverable update, on worker cancellation (queued + running),
  and not leaked by a cancelled admission; queued+running counted
  together on one key; builder panics at 0 and above
  `Semaphore::MAX_PERMITS`, accepts the max; 16-byte permit-option
  size pinned; public-listener backpressure test proves via the
  test-only admission counter + `getUpdates` request count that the
  loop neither polls the source nor loses the shutdown while
  suspended (`dispatcher.rs:2024-3060`). Unbounded-by-default
  behaviour explicitly pinned (`dispatcher.rs:1988-2022`).
- **Dialogue `enter` staging** (`dialogue.rs:577-1082`): scripted
  `FakeStorage` with barrier gates proves — transient read error
  never overwrites valid state; decode error with/without recovery
  support; recovery only in `"default"` mode, never in log-and-skip
  or panic modes; recovery `Existing` returns the repaired value;
  recovery errors and ambiguous initial-insert commits are never
  blindly retried over a competitor (three deterministic race
  tests); missing-row insert failure and recovery-conflict paths;
  transport error in log-and-skip writes nothing; no `D::default()`
  construction and no env consultation on a hit; failure messages
  name the stage and never contain the error payload. Env truth
  table pinned as a pure function (`dialogue.rs:552-575`).
- **`tests/dialogue.rs`**: env scenarios run in child processes with
  a fail-closed sentinel (unset / `"panic"` / `"default"`-decode /
  `"default"`-marker-log-redaction / `"default"`-unrecoverable /
  bogus-panics); nondeterministic-`Default` stored==returned and
  exactly-one-default construction for `enter`; write-error
  propagation; lazy `get_or_default`/`enter` on hits
  (panicking-`Default` probe types).
- **Atomic dialogue**: `tests/dialogue_atomic.rs` — InMem and
  erased `TraceStorage` contract, barrier-synchronised competing
  initializers with distinct per-contender defaults (task-local),
  unpolled-future cancellation writes nothing, and a controlled
  storage pinning exact read/insert counts for read-error,
  insert-error, lost-to-winner, and removed-after-conflict
  scenarios (no retries, no overwrites). Shared helpers in
  `tests/atomic_dialogue/mod.rs`.
- **Storage contract models**: `tests/dialogue_contract/mod.rs`
  drives a deterministic LCG reference model (4 keys × 5 values,
  ~300 ops, checked after every op) plus the atomic variant and an
  8-racer single-winner race; `dialogue_contract_model.rs` runs it
  on InMem (2 seeds) and SQLite (model + restart persistence +
  serializer-failure-preserves-prior-state + failed-atomic-insert).
  `tests/sqlite.rs` additionally runs JSON/Bincode/Cbor, the
  absent-remove error, and cross-pool atomicity with an undecodable
  row preserved byte-for-byte; `tests/redis.rs`/`tests/postgres.rs`
  mirror this but are `#[ignore]` unless `CI_REDIS`/`CI_POSTGRES`
  is set, so they do not run locally by default.
- **Filters/DI**: `handler_ext.rs` tests (macros cfg) pin
  `filter_command`/`filter_mention_command` against primary +
  active-alias usernames, missing primary, custom prefix/separator
  grammar, and the exact `BotCommands::parse` call sequence for
  custom parsers; `handler_description.rs` pins the
  discussion-648 allowed-updates merge and widget-kind
  subscription; `tracing.rs` pins signature/obligation/description
  preservation, factory-before-filter ordering, and future-drop
  (cancellation) behaviour of both probes; `di_reply_collision.rs`
  pins typed-reply injection under a distinct type, external-reply
  exclusion, legacy collision behaviour, and tracing interplay;
  `command_cleanup.rs` tests use a local TCP mock to pin
  delete-once-on-applied (even when deletion fails) and
  no-request for `NoChange`/error/ephemeral.
- **`stop.rs`/`backoff.rs`**: stop idempotence, clone visibility,
  pending→ready polling; backoff values at counts 1/5/42.

Gaps found:

1. `handler_description.rs:152-214`: the full-set test's reference
   vector omits 8 kinds (guest/managed/subscription/business×4/
   stopped-generation) that appear only in the unreachable match
   arms, so deleting those kinds from `Kind::full_set()`
   (`handler_description.rs:64-94`) would not fail this test.
2. No test for `worker_queue_size(0)` (B5-D08), for dispatch-future
   cancellation bricking/leaking (B5-D04), for buffered updates in a
   channel whose worker is aborted (B5-D02), or for shutdown racing
   a handler that never returns (B5-D03 — untestable as a passing
   behaviour today).
3. Dead-worker retry is tested only on the keyed path; the default
   worker's dead-channel retry (`dispatcher.rs:741-776` via
   `None` key) has no direct test.
4. No Dispatcher-level test combining a custom distribution
   function with `dialogue::enter` (B5-D07); the dialogue race tests
   call `resolve_enter_dialogue` directly against `FakeStorage`.
5. Public `Dialogue::get_or_default` nondeterministic-default
   mismatch (B5-D10) is documented but has no pinning test; only
   the `enter` path is asserted.
6. Ctrl-C handling (`dispatcher.rs:959-977`) has no automated test
   (signal delivery), and the Emscripten `spawn_local` handle path
   is covered only by the pure `workers_owner` unit test
   (`workers_owner.rs:22-48`), not host-runnable.
7. Redis/Postgres backend tests are ignored without CI env vars
   (see above) — backend atomicity claims for those two rest on CI.

## Open questions

1. **Which `teloxide-storage` backends override `recover_dialogue`
   with real conditional semantics?** B5 scope excludes the storage
   crate; until that is audited, the `enter` atomicity story
   (B5-D11) and the `Unsupported` fallback reachability per backend
   cannot be stated from this batch's files.
2. **Are `cloudflare-sqlite-storage` / `turso-storage` intended to
   be reachable through `teloxide` at all?** The features forward
   (Cargo.toml:25,71) but nothing in `crates/teloxide/src`
   re-exports them (B5-D16). Dead forwarding or missing re-export?
3. **Is unbounded-by-default concurrency (B5-D01) an accepted,
   documented decision or an accident of history?** The
   `update-queue-limit` docs show the authors weighed a default
   bound (`dispatcher.rs:144-152,179-189`) and deliberately shipped
   it opt-in and out of `full`. Confirmation that this remains the
   intended posture would downgrade B5-D01 to a documentation item.
4. **Should `worker_error_handler` also observe final-shutdown
   terminations?** Today they are log-only
   (`dispatcher.rs:928-948`, documented at 96-97) while identical
   terminations during cleanup are reported
   (`dispatcher.rs:910-922`) — asymmetry appears intentional but is
   worth confirming.
5. **`DefaultKey` opacity (B5-D16)**: is the private `ChatId`
   field intentional encapsulation, or an oversight that blocks
   downstream distribution functions typed on `DefaultKey`?
6. **Does anything downstream rely on `LoggingErrorHandler`'s eager
   logging (B5-D18) or on `dispatch_with_listener` panicking
   (B5-D14)?** Both are behaviour-visible; fixes are cheap but may
   be breaking for log-scraping users.
