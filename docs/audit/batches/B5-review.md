# B5 — adversarial review of the dispatching batch

Independent re-verification of `docs/audit/batches/B5-teloxide-dispatching.md`
(B5-D01…D18) against current code.

- B5 report base: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`.
- Reviewed code base: `60ef6e74` (worktree HEAD `0a2fb2bf` is docs-only on
  top of it; no code lines below come from the audit commits).
- Post-B5 merges that touch B5 scope and are accounted for here:
  PR #771 `49532b07` (integration `cb352199`: dispatcher cancellation
  ownership, Ctrl-C ownership, `stop.rs` rewrite), PR #774 `61c9b513`
  (integration `25717b2b` incl. `39513be3`: concurrent idle cleanup with an
  abort guard, InMem dialogue snapshots), plus the fallible-configuration
  commits between the two bases (`307471e7`, `faae66f6`, `988462e2`).
- Net diff `00e24f93..60ef6e74` in B5 scope: `dispatching/dispatcher.rs`,
  `dispatching.rs`, `dispatching/distribution.rs`, `stop.rs`,
  `error_handlers.rs`, `config_limits.rs` (new), and in
  `teloxide-storage`: `in_mem_storage.rs`, `redis_storage.rs`,
  `trace_storage.rs`. `dispatching/dialogue.rs`, `handler_ext.rs`,
  `filter_ext.rs`, `handler_description.rs`, `tracing.rs`, `backoff.rs`
  are byte-identical between the bases (git diff empty), so verdicts there
  only needed line-number refresh.

Verdict key: **confirmed** = defect as stated still present;
**corrected** = core claim stands but scope/trigger/detail changed on the
new base; **refuted** = no longer present on the new base.

## Summary

| ID | Verdict | One-line basis |
|---|---|---|
| B5-D01 | confirmed | `for_each_concurrent(None, …)` still at `dispatcher.rs:1176`; unbounded keys still at `:838-845` |
| B5-D02 | corrected | Mechanism intact, but trigger surface is now narrower than stated (see below) |
| B5-D03 | confirmed | No timeout anywhere in production dispatch paths; scope is wider than stated |
| B5-D04 | corrected | Bricking confirmed; detached-worker leak largely fixed for send/idle/ctrlc paths, residual on host drain/drop |
| B5-D05 | confirmed | Default handlers still Debug-log full updates |
| B5-D06 | confirmed | Distribution-panic, malformed/error, and dialogue-enter drops still bypass error policies |
| B5-D07 | confirmed | No dialogue-key obligation added to `distribution_function` docs |
| B5-D08 | refuted | Fixed: validated `worker_queue_size`/`try_worker_queue_size` with boundary tests |
| B5-D09 | corrected | Concurrent join fixed by #774; monotonic peak, `Relaxed` heuristics, default-worker exemption remain |
| B5-D10 | confirmed | Public `get_or_default` still constructs the returned default separately |
| B5-D11 | confirmed | `enter` unchanged; per-backend matrix now answerable (only SQLite recovers); #774 snapshots do not affect it |
| B5-D12 | confirmed | One `catch_unwind` still covers handler + `error_handler` + `default_handler` |
| B5-D13 | corrected | Ctrl-C task is now owned and aborted on drop; `expect` panic and build-lifetime residuals remain |
| B5-D14 | confirmed | `dispatch_with_listener` still `expect`s; `Me`/bot still silently overwritten |
| B5-D15 | confirmed | Per-update `DependencyMap` clone and per-iteration watch subscription unchanged (no measurement either way) |
| B5-D16 | confirmed | All listed stale docs/dead surface still present; one test gap also still present |
| B5-D17 | confirmed | Pure capped exponential, no jitter; polling reset semantics unchanged |
| B5-D18 | confirmed | `LoggingErrorHandler` still logs eagerly before returning its future |

New findings: B5R-01…B5R-05 (all Low), listed after the per-item verdicts.

## Per-item verdicts

### B5-D01 — confirmed (coordinator's evidence holds verbatim)

`ReceiverStream::new(rx).for_each_concurrent(None, …)` is at
`crates/teloxide/src/dispatching/dispatcher.rs:1176` on the new base.
Per-key workers are still spawned on demand with no count bound
(`dispatcher.rs:838-845`, spawn at `:876-881`), the docs still state the
total is unbounded (`dispatcher.rs:188-192`), the bounding feature is
still opt-in (`crates/teloxide/Cargo.toml:40`) and absent from `full`
(`Cargo.toml:102-124`). The pinning test still exists
(`dispatcher.rs:2220`, `update_concurrency_is_unbounded_without_a_global_limit`)
and passes. One sharpening the original report missed: merely enabling
`update-queue-limit` without configuring a limit does **not** bound the
default worker either — the permit is `None` and the stream is still
`for_each_concurrent(None)` (`dispatcher.rs:765-775`, `:1176`).
Disposition note: the original recommendation's "record the decision"
step is already done in the docs (`dispatcher.rs:184-192`); what remains
is the posture itself (unbounded by default), which is a product
decision, not an undocumented accident.

### B5-D02 — corrected (mechanism confirmed, trigger surface narrower)

The loss mechanism is unchanged: a worker task owns its receiver
(`dispatcher.rs:1126-1163` keyed, `:1176-1204` default), `WorkerTermination`
carries only the reason, never a queued-item count (`dispatcher.rs:1329-1337`),
the next send to the key respawns and retries only the triggering update
(`dispatcher.rs:853-865`, `:780-794`), and older buffered items die with
the receiver unenumerated.

Corrections to the original scope:

1. "Panic outside the containment boundary" as a trigger is now
   near-unreachable on the keyed/default paths: the only user code per
   item runs inside `handle_update_catching_panics`
   (`dispatcher.rs:1149-1159`, `:1192-1202`); the surrounding loop body is
   Arc clones, destructuring, and atomic stores. The realistic triggers
   are external abort (runtime teardown — process exiting anyway),
   Emscripten abandonment (`dispatcher.rs:1084-1089`), and the new
   idle-cleanup abort guard (B5R-01), whose eligibility filter requires
   an empty channel (`dispatcher.rs:927`), modulo the receive window in
   B5-D09.
2. With `update-queue-limit`, dropped buffered items do release their
   permits when the receiver/channel is dropped; no semaphore leak was
   found on this path (B5's tests for permit release on cancellation
   still pass, see Test re-verification).

Still missing (B5 gap stands): no test buffers items in a channel and
then aborts the worker; `buffered_updates_survive_handler_panic` covers
contained panics only, `active_worker_counter_is_balanced_when_worker_is_aborted`
covers an idle abort.

### B5-D03 — confirmed, and slightly wider than stated

No production timeout exists (all `Duration`/`timeout` hits in
`dispatcher.rs` are test-only). Evidence lines refreshed: keyed worker
awaits handlers bare (`dispatcher.rs:1149-1159`); the loop's `select`
wraps only `stream.next()` vs `wait_for_changes`
(`dispatcher.rs:657-660`), while `process_update` (hence blocking sends,
`dispatcher.rs:851`, and limit acquisition, `:767-772`) is awaited
outside it (`dispatcher.rs:665`, `:648`); final shutdown awaits all
handles unconditionally (`dispatcher.rs:967-987`).

Extensions the original report did not list: the same unbounded-await
pattern also covers (a) the listener error handler on the loop
(`dispatcher.rs:691-695`), (b) `worker_error_handler` reports awaited on
the dispatch loop during retry/undeliverable handling
(`dispatcher.rs:790-794`, `:806-814`) and during idle cleanup
(`dispatcher.rs:955-959`) — a stuck worker-error policy stalls the loop
exactly like a stuck handler — and (c) the shutdown drain itself,
`while let Some(upd) = stream.next().await` (`dispatcher.rs:647`), which
waits forever if a listener ignores its stop token. The original
deadlock-by-construction scenario (handler waiting for a later update
on the same key) remains valid.

### B5-D04 — corrected (bricking confirmed; leak claim substantially fixed)

**Confirmed core.** `start_dispatching()` at `dispatcher.rs:627`,
`done()` only at normal exit (`dispatcher.rs:673`), and there is still
no `Drop` impl for `Dispatcher` (struct at `dispatcher.rs:431-463`; the
only Drop impls in the file are `AbortCtrlcOnDrop:1000`,
Emscripten `WorkerHandle:1085`, `ActiveWorkerGuard:1300`,
`AbortIdleJoin:1421`). A cancelled dispatch future leaves the phase
`Running`/`ShuttingDown` forever: accepted `shutdown()` futures never
resolve (`utils/shutdown_token.rs:43-47`) and re-entry panics
(`utils/shutdown_token.rs:138-142`). No cancellation test was added.

**Corrected leak claim.** Three of the original detach windows are
closed by #771/#774:

- Pending-send window: the worker is no longer removed from the map
  before `tx.send`; it stays registered across a cancellable send
  (`dispatcher.rs:834-852`), pinned by
  `cancelled_full_send_retains_keyed_and_default_workers`
  (`dispatcher.rs:1502`, passes).
- Ctrl-C task: owned by the dispatcher and aborted on drop
  (`dispatcher.rs:996-1010`, field at `:460-461`), pinned by
  `dispatcher_owns_and_aborts_ctrlc_task` (`dispatcher.rs:1555`, passes).
- Idle-cleanup join: `AbortIdleJoin` transfers an abort guard into the
  drain (`dispatcher.rs:1407-1442`), pinned by
  `cancelling_idle_cleanup_aborts_all_removed_workers`
  (`dispatcher.rs:1878`, passes).

**Residual leak (host only).** Plain `tokio::spawn` handles
(`dispatcher.rs:1105-1108`) still detach when dropped: cancelling the
dispatch future during `await_workers_shutdown`
(`dispatcher.rs:967-987`, handles collected into `FuturesUnordered`
with no abort guard) or dropping a mid-cycle `Dispatcher` detaches
keyed/default workers on host targets; they run until their senders
drop and handlers finish — forever if the bricked `Dispatcher` is kept
alive (its `tx`s live in the map, `dispatcher.rs:451-453`) or a handler
is stuck (B5-D03). On Emscripten the `WorkerHandle` drop aborts
(`dispatcher.rs:1084-1089`). The host half of this asymmetry is now
B5R-01; the docs note at `dispatcher.rs:585-590` covers only the
Emscripten side.

### B5-D05 — confirmed

Default unhandled handler still `log::warn!("Unhandled update: {upd:?}")`
(`dispatcher.rs:512-515`); default `worker_error_handler`/`error_handler`
are still `LoggingErrorHandler` (`dispatcher.rs:516-517,
error_handlers.rs:229-232` formats with `{:?}`); `WorkerError` still
derives `Debug` over `Box<Update>` (`dispatcher.rs:1352-1354`, field at
`:1372-1381`), while its `Display` is redacted (`dispatcher.rs:1395-1400`).
Contrast cases in the same file remain redacted (malformed/error logs
`dispatcher.rs:709-727`; dialogue stage-only logs
`dialogue.rs:528-530`). The new `on_error_dyn` API
(`error_handlers.rs:62-71`, `:84-90`) does not change the default
`LoggingErrorHandler` behaviour. No change.

### B5-D06 — confirmed

(a) Panicking distribution function: log-and-drop only
(`dispatcher.rs:732-746`); neither policy sees it. (b) Malformed/error
updates: log-and-quarantine only (`dispatcher.rs:707-730`). (c) Dialogue
enter failure returns `None` from the `filter_map_async`
(`dialogue.rs:377-384`), so the chain continues to `default_handler`
(`dispatcher.rs:1224-1227`) indistinguishable from an ordinary unhandled
update; the storage cause is only in the stage-only `log::error!`
(`dialogue.rs:541-545`). All three paths unchanged between bases.

### B5-D07 — confirmed

`distribution_function` still accepts any `fn(&Update) -> Option<Key>`
(`dispatcher.rs:312-318`) and its docs still state the sequencing
semantics (`:269-275`) and the dialogue pairing (`:279-284`) without
stating the obligation that keys must refine every touched dialogue
chat id; the doc example itself groups by user id (`:296`). Unconditional
last-write-wins `Dialogue::update` unchanged (`dialogue.rs:250-257`);
`GetChatId for Update` still via `Update::chat()`
(`get_chat_id.rs:23-27`). No dispatcher-level custom-distribution +
dialogue integration test was added (B5 gap 4 stands). The new
`distribution.rs` test (`distribution.rs:17-37`) pins queue separation
for `business_connection` vs private chat — a related but distinct fact,
see B5R-03.

### B5-D08 — refuted (fixed on the new base)

`worker_queue_size(0)`/oversized can no longer reach `mpsc::channel`:
validation lives in `crates/teloxide/src/config_limits.rs:3-5`
(`size != 0 && size <= MAX_PERMITS`), the panicking setter delegates to
`try_worker_queue_size` with `#[track_caller]`
(`dispatcher.rs:149-179`), and the fallible variant returns the new
public `WorkerQueueSizeError` (`dispatcher.rs:40-50`, re-exported at
`dispatching.rs:234`). Boundary and `should_panic` tests pass
(`dispatcher.rs:3294-3317`). The original defect does not exist on
`60ef6e74`.

### B5-D09 — corrected (concurrent join fixed; retention heuristics remain)

**Fixed part.** Idle cleanup now closes every selected channel first
and joins concurrently via `FuturesUnordered`
(`dispatcher.rs:923-943`, drain loop `:945`), pinned by
`idle_cleanup_closes_every_channel_before_awaiting_any_worker`
(`dispatcher.rs:1851`, passes). The original "awaits sequentially in
the loop" claim is refuted for the joins (termination *reports* after
each join are still sequential awaits, `:951-959`, but that is B5-D03
territory).

**Confirmed parts.** `max_number_of_active_workers` still only grows
(`fetch_max`, `dispatcher.rs:1293-1296`) and cleanup still gates on
`workers.len() > max` (`dispatcher.rs:910-918`), so idle workers up to
the historical peak are retained. Eligibility still uses `Relaxed`
loads (`dispatcher.rs:927-928`; stores at `:1128`, `:1161`) and the
receive-window race is still acknowledged in the comment
(`dispatcher.rs:946-948`). The default worker still never feeds the
active counter and is never idle-cleaned (constant `is_waiting=true`,
`dispatcher.rs:1206`; no guard in `spawn_default_worker`,
`:1176-1204`).

### B5-D10 — confirmed

Public `Dialogue::get_or_default` still returns a separately
constructed default: `get_or_default_with_policy(|| (D::default(), || D::default()))`
(`dialogue.rs:218-223`), documented at `dialogue.rs:200-208`.
`enter`'s clone-aware path unchanged (`fresh_policy`,
`dialogue/get_or_default.rs:25-27`, used at `dialogue.rs:470`). Still
no pinning test for the public mismatch; `tests/dialogue.rs` covers
only the `enter` behaviour and ordinary `get_or_default` hit/error
cases (`tests/dialogue.rs:425-453` current lines).

### B5-D11 — confirmed; per-backend matrix now supplied; #774 does not change it

`dialogue.rs` is byte-identical between the bases, so every sentence of
the original finding still applies literally: on a genuine miss with a
plain `Storage` backend, `resolve_enter_dialogue` falls through
`Unsupported` to a single unconditional upsert (`dialogue.rs:479-495`,
documented non-atomic at `:481-482`); on an undecodable row with
`Unsupported` it logs and drops without repair (`dialogue.rs:496-503`);
`enter` is bounded only by `Storage` (`dialogue.rs:365-372`) and never
routes through `get_or_default_atomic` (`dialogue.rs:313-330` exists
only as a separate `AtomicStorage` API), so the
`atomic-dialogue-storage` feature still does not make `enter` atomic.

Cross-check against merged PR #774 ("dialogue snapshots"): its storage
change is confined to `InMemStorage` read/write mechanics —
values became `Arc<Mutex<D>>` entries so a read clones a captured
snapshot outside the map lock (`in_mem_storage.rs:28-30`, get at
`:76-87`, update at `:59-74`, conditional insert at `:95-118`, snapshot
test at `:227-247`). `InMemStorage` still does not override
`observe_dialogue`/`recover_dialogue`, so `enter` against it still
takes the trait defaults and the `Unsupported` fallback. **Snapshots
change read-lock granularity and superseded-value lifetime; they do
not change `enter` atomicity for any backend.**

Answer to B5 open question 1 (which legacy backends override
`recover_dialogue`), verified in `teloxide-storage` on the new base:

| Backend (legacy `Storage`) | `observe_dialogue` | `recover_dialogue` | `enter` on miss | `enter` on undecodable |
|---|---|---|---|---|
| SQLite (`sqlite_storage.rs:198-244`, `:246-383`) | custom, rowid+generation+bytes token | custom conditional insert / conditional replace (`:278-298`, `:351-379`) | atomic conditional insert | conditional replace in `"default"` mode only |
| InMem (`in_mem_storage.rs:39-88`) | trait default (`lib.rs:178-196`) | trait default `Unsupported` (`lib.rs:222-232`) | legacy unconditional upsert (non-atomic) | unreachable (typed values cannot fail to decode) |
| Redis (`redis_storage.rs:92` get only) | trait default | trait default `Unsupported` | legacy upsert (non-atomic) | stronger than B5 stated: `is_decode_error` trait default is `false` (`lib.rs:163-165`) and Redis does not override it, so a decode failure surfaces as `Err` from observe (`dialogue.rs:446-454`) and conditional recovery is never attempted |
| Postgres (`postgres_storage.rs:149` get only) | trait default | trait default `Unsupported` | legacy upsert (non-atomic) | same as Redis |
| `TraceStorage` / erased wrappers | forward (`trace_storage.rs:83-104`, `lib.rs:412-459`) | forward | inherits wrapped backend | inherits wrapped backend |

One SQLite nuance worth recording: its absent-path conditional insert
ignores the generation token and relies on `ON CONFLICT DO NOTHING`
plus a re-read (`sqlite_storage.rs:278-298`); a competitor that inserts
and deletes before the re-read yields a storage error, which `enter`
correctly treats as ambiguous (no blind retry, `dialogue.rs:505-515`).
Also note SQLite's `Unsupported` return (`sqlite_storage.rs:304-306`)
is reachable only with a foreign/erasure-mismatched token, not from
its own `observe_dialogue`.

### B5-D12 — confirmed

`handle_update` still runs dispatch, `error_handler`, and
`default_handler` in one future (`dispatcher.rs:1221-1228`) under one
`catch_unwind` (`dispatcher.rs:1249-1252`); every panic becomes
`WorkerError::HandlerPanicked { update_id, message }`
(`dispatcher.rs:1258`, variant at `:1357-1362`) with no source field.
`worker_error_handler` panics remain separately contained
(`dispatcher.rs:1274-1283`). Unchanged.

### B5-D13 — corrected (ownership fixed; two residuals remain)

**Fixed part.** The Ctrl-C task is no longer leaked per build: it is
stored in the dispatcher (`dispatcher.rs:460-461`), wrapped in
`AbortCtrlcOnDrop` (`dispatcher.rs:996-1004`), spawned once at `build()`
(`dispatcher.rs:406-412`, `:1008-1010`), and aborted when the
`Dispatcher` is dropped; restarts of the same dispatcher reuse the one
task. Pinned by `dispatcher_owns_and_aborts_ctrlc_task`
(`dispatcher.rs:1555`, passes).

**Residuals.** (1) `signal().await.expect("Failed to listen for ^C")`
still panics inside the unobserved task on signal-registration failure
(`dispatcher.rs:1021`) — the abort guard holds the handle but nobody
ever awaits/checks it, so Ctrl-C dies silently. (2) The task's lifetime
is the `Dispatcher`'s, not the dispatch cycle's: an idle-but-alive
dispatcher keeps a signal-watching task that logs "ignoring the signal"
on every Ctrl-C (`dispatcher.rs:1028-1030`), and a second Ctrl-C during
shutdown still only joins via `shutdown()` (`:1022-1027`) — no
force-abort path. Additionally the build-time spawn is B5R-02.

### B5-D14 — confirmed

`dispatch_with_listener` still `.expect("Couldn't prepare dispatching context")`s
the `get_me` result (`dispatcher.rs:572-574`) with no panic mention in
its docs (`dispatcher.rs:559-562`); the FIXME overwrite remains verbatim
(`dispatcher.rs:601-604`, both `Me` and bot client inserted
unconditionally on every cycle).

### B5-D15 — confirmed as code facts (still unmeasured)

Per-update clone unchanged (`dispatcher.rs:1218`; worker-spawn clone at
`:893-895`); per-iteration fresh `wait_for_changes` subscription
(`dispatcher.rs:657` → `utils/shutdown_token.rs:116-119`); filter value
clones unchanged (`filter_ext.rs:69`, `:74`). dptree is still `0.5.1`
(`crates/teloxide/Cargo.toml:135`). No benchmark was added or found, so
the Low severity judgement (known O(#deps) cost, upstream-owned fix)
stands exactly as B5 left it.

### B5-D16 — confirmed

All items verified present on the new base: deprecated no-op
`stack_size()` (`dispatcher.rs:247-254`); bare webhook TODO
(`dispatcher.rs:487-488`); stale `enter_dialogue` env docs
(`handler_ext.rs:53-56` says `"panic"` restores initial behaviour,
contradicting `dialogue.rs:144-150`/`340-352` where `"panic"` is a
log-and-skip alias); `enter` docs still call conditional recovery "a
follow-up" (`dialogue.rs:347-348`) though it is implemented
(`dialogue.rs:418-429`, `:471-475`); `filter_ext.rs` allows/FIXMEs
(`filter_ext.rs:1-3`, `:61`, `:81`); opaque `DefaultKey`
(`distribution.rs:3-9`, no constructor/accessor/`From` added);
`cloudflare-sqlite-storage`/`turso-storage` forward features
(`Cargo.toml:25`, `:71`) with no re-export anywhere under
`crates/teloxide/src` (grep hits only the two Cargo lines) and neither
in `full` (`Cargo.toml:102-124`). Cross-check: those two storage
features enable only the storage crate's V2 KV surface
(`cloudflare_sqlite_v2.rs`, `turso_v2.rs`), not the legacy `Storage`
surface re-exported by `dialogue/storage.rs:8-23` — so B5's "dead
forwarding or missing re-export" question (open question 2) resolves
to: forwarding only, unreachable through the `teloxide` facade.

### B5-D17 — confirmed

`exponential_backoff_strategy` unchanged (`backoff.rs:11-14`); polling
still sleeps exactly the strategy's duration, computes the delay from
the pre-increment count, and resets the count on `Retry-After`
(`polling.rs:585-598`). `polling.rs` gained config validation between
bases but the backoff consumption semantics B5 cited are unchanged.

### B5-D18 — confirmed

`LoggingErrorHandler::handle_error` still logs synchronously and only
then returns `Box::pin(async {})` (`error_handlers.rs:229-232`),
against the trait's lazy-future contract note
(`error_handlers.rs:11-12`). The new `SharedErrorHandler`
(`error_handlers.rs:84-90`) forwards synchronously too, so the eager
log also fires via `on_error_dyn` once the outer future is polled;
fixing the impl itself (move log into the async block) remains a
one-liner. Unchanged in substance.

## Missed by B5 (B5R-01…B5R-05)

### B5R-01 — Low — Worker-join cancellation semantics are path-dependent after #771/#774

Dropping the dispatch future mid-cycle now produces three different
worker outcomes depending on where the loop was parked:

- parked in idle cleanup: removed workers are **aborted** via
  `AbortIdleJoin` (`dispatcher.rs:1420-1442`) — including a worker in
  the acknowledged receive window (received an item, `is_waiting`
  still stale-true, `dispatcher.rs:926-929` + comment `:946-948`)
  whose handler is then aborted mid-effect with no
  `WorkerTermination` report (the reporting loop is in the dropped
  future, `:945-962`);
- parked in final shutdown drain: host handles **detach**
  (`dispatcher.rs:967-987` has no abort guard; `tokio::spawn` at
  `:1105-1108`);
- parked in a send: workers are retained in the map and detach only
  when the `Dispatcher` is eventually dropped (`dispatcher.rs:834-852`).

On Emscripten all paths abort (`dispatcher.rs:1084-1089`). The host
inconsistency (abort in cleanup vs detach in drain) was introduced by
#774 adding a guard to exactly one of the two join sites. Either make
the drain abort-guarded like cleanup, or document that host
cancellation detaches during drain but aborts during cleanup; the
busy-worker abort edge should at least be a conscious, documented
choice since it can cancel a handler between external effects
(e.g. after a Bot API call, before the dialogue update).

### B5R-02 — Low — Ctrl-C task is spawned at `build()`; building outside a Tokio runtime panics

`build()` calls `setup_ctrlc_handler_inner()` synchronously when
ctrlc is enabled (`dispatcher.rs:406-412`), which immediately calls
`tokio::spawn` (`dispatcher.rs:1008-1019`). `tokio::spawn` panics when
called outside a runtime context, so constructing an
`enable_ctrlc_handler()` dispatcher before entering the runtime
(e.g. `#[test]` functions, or building in `main` before
`#[tokio::main]`) panics at construction; the `build()` docs mention
only the type-check panic (`dispatcher.rs:350-354`). The spawn is also
wasted work when the dispatcher is built but never dispatched (the
task then only logs "ignoring the signal" per Ctrl-C,
`dispatcher.rs:1028-1030`). Deferring the spawn to `start_listening`
would fix both and match the task's actual lifetime. (Pre-existing
before #771, but B5-D13's ownership discussion missed the spawn-site
context entirely.)

### B5R-03 — Low — `business_connection` updates bypass both ordering and dialogue entry, undocumented

The new base deliberately separates `business_connection` updates from
the private-chat queue: the default distribution returns `None` for
them (`distribution.rs:7-9`, pinned at `:34-36`) while a private message
from the same user yields `Some(DefaultKey(42))`. Consequences B5 did
not trace: (1) business-connection updates land on the unbounded
default worker (`dispatcher.rs:1176`), feeding B5-D01; (2)
`GetChatId for Update` is also `None` for them
(`get_chat_id.rs:23-27` via `Update::chat()`), so `dialogue::enter`'s
first filter drops them (`dialogue.rs:373-375`) and they surface only
as unhandled updates (default handler logs the full payload,
`dispatcher.rs:512-515` — B5-D05/D06). `Update::chat_id_with_business()`
exists in core and is exercised in the test (`distribution.rs:34`), but
`distribution_function` docs (`dispatcher.rs:277-284`) describe the
default as simply `chat().map(...)` with no business-connection
exception. Queue separation itself looks intentional; the undocumented
dialogue/ordering invisibility is the defect.

### B5R-04 — Low — A panicking waker in `StopToken::stop()` loses wakeups and can kill the dispatch loop

The rewritten `stop.rs` (from #771) takes the whole waiter registry
out of the lock and then wakes sequentially with no containment
(`stop.rs:62-71`). If any custom waker panics during `wake()`, the
panic propagates out of `stop()` — in the dispatcher that call site is
the shutdown drain entry (`dispatcher.rs:641`), so a panicking waker
kills the dispatch task (and bricks the dispatcher per B5-D04) — and
every remaining taken waiter is dropped unwoken: tasks parked on those
`StopFlag` clones never repoll even though `is_stopped()` is now true
(`stop.rs:94-96`, `:115-128`), i.e. a permanent hang for those waiters.
The rest of the dispatcher carefully `catch_unwind`s user callbacks
(error handlers, distribution function); the stop token is the one
user-callback path without containment. Standard tokio/futures wakers
do not panic, hence Low, but `Wake` impls are user code and the
registry-take makes the failure mode silent loss rather than a retry.
The otherwise-excellent reentrancy handling (`stop.rs:66-70` comment,
test at `:253-269`) stops one step short.

### B5R-05 — Low — Unknown panic payloads are leaked without bound or metric

`panic_message` `mem::forget`s any non-`String`/non-`&'static str`
payload to avoid a destructor double-panic (`dispatcher.rs:1312-1325`,
forget at `:1320-1322`; call sites `:1255`, `:1455-1456`). B5 recorded
this under contracts but did not flag the residual: a handler (or a
worker termination path) that repeatedly panics with a large
`panic_any` payload leaks that payload per update, unboundedly and
invisibly (no counter, no log line distinguishing "unknown payload"
beyond `message: None`). The trade-off against process abort is
correct; a leak counter / rate-limited log would make the cost
observable. Low.

## Test re-verification on the new base

Run in this worktree with `TMPDIR` pointed at `target/tmp` (machine
`/tmp` quota):

- `cargo test -p teloxide --lib -- dispatching:: stop::` — **PASS**
  (58 passed, 1 ignored). This includes the new #771/#774 tests
  (cancelled-send retention `:1502`, Ctrl-C ownership `:1555`, idle
  cleanup concurrency `:1851`, cleanup-cancellation abort `:1878`),
  the fixed-B5-D08 tests (`:3294-3317`), the full panic-containment
  suite, and the rewritten `stop.rs` regression module
  (`stop.rs:167-282`).
- `cargo test -p teloxide --features macros,atomic-dialogue-storage
  --test dialogue --test dialogue_atomic` — **PASS** (7 + 3).
- B5's original per-area results (42/49/33/7 counts) are superseded by
  the grown suite; no previously-passing dispatching/dialogue test was
  observed to regress on `60ef6e74`.

B5 test-gap dispositions: gap 2 (`worker_queue_size(0)`) is now covered
(closed by the B5-D08 fix); dispatch-cancellation bricking (B5-D04),
buffered-items-at-abort (B5-D02), stuck-handler shutdown (B5-D03), and
public `get_or_default` mismatch (B5-D10) still have no tests. Gap 1
(`handler_description.rs` full-set reference vector omits 8 kinds that
appear only in unreachable match arms, `:154-209`) is still open
verbatim. Gap 3 (default-worker dead-channel retry has no direct test)
still stands — the new send-retention test covers cancellation of a
pending send to the default worker, not death-and-retry. Real-signal
Ctrl-C delivery is still untested (injected-signal unit test only).

## B5 open questions — dispositions

1. *Which backends override `recover_dialogue`?* Answered in B5-D11
   above: only SQLite (legacy `Storage`); the rest take the
   `Unsupported` default, and Redis/Postgres additionally never
   classify decode errors.
2. *Cloudflare/Turso reachability?* Forwarding only; no re-export
   through `teloxide`, and the forwarded features enable only the
   storage crate's V2 surface (see B5-D16).
3. *Unbounded-by-default — accepted decision?* The docs now explicitly
   record the deliberate opt-in/absent-from-`full` posture
   (`dispatcher.rs:184-192`); whether that posture remains intended is
   a maintainer call, but it can no longer be described as
   undocumented.
4. *Final-shutdown terminations log-only vs cleanup reported?* Unchanged
   (`dispatcher.rs:976-984` vs `:951-959`, documented `:108-109`);
   still worth an explicit confirm-or-unify decision, now with the
   B5R-01 asymmetry attached.
5. *`DefaultKey` opacity intentional?* Still opaque (`distribution.rs:3-9`);
   no new evidence either way.
6. *Downstream reliance on eager logging / panicking dispatch?* No
   in-tree evidence; both behaviours persist (B5-D18, B5-D14).

## Bottom line

Of B5-D01…D18, thirteen stand as written (with refreshed line numbers),
four are corrected by post-B5 merges (#771/#774 and the fallible-config
commits: D02 trigger scope, D04 leak windows, D09 join concurrency, D13
Ctrl-C ownership), and one (D08) is refuted because it was fixed before
this re-verification. The two coordinator-flagged items hold: D01's
`for_each_concurrent(None)` is present verbatim at the new
`dispatcher.rs:1176`, and D11's `enter` atomicity is untouched by #774's
InMem snapshots — snapshots are a read-path change in one backend, while
`enter` still falls back to a non-atomic upsert everywhere except
SQLite. Five additional Low findings (B5R-01…B5R-05) were missed by B5,
the most substantive being the path-dependent worker cancellation
semantics introduced by #774's one-sided abort guard (B5R-01).
