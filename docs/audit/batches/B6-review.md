# B6 Independent Adversarial Review — Teloxide listeners / utils

Scope: `docs/audit/batches/B6-teloxide-listeners-utils.md` (B6-D01…D13), re-verified
against current code. B6 was written at `00e24f93`; that commit is an ancestor of the
current HEAD, and `crates/` at HEAD is byte-identical to `origin/next` (`60ef6e74`, the
rebase base) — all `file:line` below are current-HEAD lines for production sources.
Method: source re-reading of every cited site, diff `00e24f93..60ef6e74` over the B6
scope, plus targeted test execution (see "Executed evidence"). No production files were
modified; one temporary reproducer test was created, run, and deleted.

## Verdict summary

| ID | Verdict | Severity (review) |
|---|---|---|
| B6-D01 | **confirmed** | Medium (inherited, not fork-introduced) |
| B6-D02 | **confirmed** | Low |
| B6-D03 | **confirmed** | Low |
| B6-D04 | **corrected** (mechanism yes, impact wrong) | Low |
| B6-D05 | **refuted** (valid at B6 HEAD, closed by #766) | — |
| B6-D06 | **confirmed** (impact understated) | Low |
| B6-D07 | **confirmed** (timing detail corrected) | Low |
| B6-D08 | **confirmed** (extended: token wedges, not only panics) | Low |
| B6-D09 | **confirmed** | Low (maintainability) |
| B6-D10 | **corrected** (one vector fixed since B6, core stands) | Low |
| B6-D11 | **corrected** (mechanism yes, impact overstated) | Low |
| B6-D12 | **corrected** (core yes; overflow-panic facet fixed) | Low |
| B6-D13 | **confirmed** | Info |

B6's headline "No High defects were found" is **refuted** by B6R-01 below (present at
B6 HEAD `00e24f93`, at `origin/next`, and at current HEAD).

## B6-D01 — Webhook unauthenticated when `secret_token: None` — confirmed

- `crates/teloxide/src/update_listeners/webhooks/axum.rs:325-328`: the guard
  `secret_header.0.as_deref() != secret.as_deref().map(str::as_bytes)` passes when both
  sides are `None`. `:388-392` stores `options.secret_token` verbatim. The doc example
  itself uses `secret_token: None` (`axum.rs:253-262`). Only the setup paths generate a
  secret (`webhooks.rs:129-131,155` via `setup_webhook`, called from
  `axum_to_router_with_queue_capacity` at `axum.rs:212-215`); `axum_no_setup*` never does.
- Coordinator claim verified: `origin/next` (`60ef6e74`) `axum.rs:325-326` is textually
  identical (the file has an empty diff `00e24f93..60ef6e74`). This is inherited design,
  not a fork regression — upstream `master` carries the same comparison
  (`upstream/master:crates/teloxide/src/update_listeners/webhooks/axum.rs:174`).
- Severity Medium retained: exploitation needs a publicly reachable endpoint plus a
  known path (the "keep the URL private" warning at `webhooks.rs:19-21` is the only
  mitigation, and the shipped example normalizes `None`). Note the mirror failure: if a
  user registers a secret with Telegram but leaves `None` locally, genuine deliveries
  (header present) get `401` while header-less forgeries pass — both directions are
  silent (no log on the `401` path, `axum.rs:326-328`).

## B6-D02 — Non-constant-time secret comparison — confirmed

`axum.rs:325` still carries `// FIXME: use constant time comparison here` over a plain
`!=` on byte slices. Mitigations as B6 stated (extractor restricts candidates to valid
format first, `axum.rs:473-495`; generated secrets are 32 chars, `webhooks.rs:171-187`).
Adversarial note: user secrets may be as short as 1 char (`webhooks.rs:192`), where
online guessing dominates any timing oracle — practical risk is mostly theoretical.
Low retained.

## B6-D03 — Implicit 2 MiB body limit — confirmed; Open Q1 resolved

- Handler still takes a full `String` (`axum.rs:320-324`); the router sets no
  `DefaultBodyLimit` layer (`axum.rs:385-392`). Repo-wide grep: no `DefaultBodyLimit`
  or `413` handling in `crates/teloxide/src` or tests.
- Framework default verified in the pinned dependency sources (axum 0.8.9 /
  axum-core 0.5.6, `Cargo.lock`): `Bytes`/`String` extractors default to 2 MiB with a
  `413 LengthLimitError` rejection.
- Open Q1 resolved in B6's favour: axum-core's `DefaultBodyLimitService::call` inserts
  (overwrites) the limit extension per layer, innermost layer winning; teloxide sets no
  inner layer, so an app-level `DefaultBodyLimit::disable()` on a merged router does
  silently remove the bound today.
- Sharpening B6's impact (a): the `String` extractor runs before the handler body, so
  the full (≤2 MiB, or unbounded if disabled) body is buffered **before** the secret
  comparison at `axum.rs:326-328` and before the queue bound at `:368` — the buffer
  cost is paid by unauthenticated clients too.

## B6-D04 — Detached serve task panics; delete-on-stop lost — corrected impact

Mechanism confirmed unchanged: `axum.rs:115-121` spawns
`axum::serve(...).with_graceful_shutdown(stop_flag).await.inspect_err(...).expect("Axum server error")`
with the `JoinHandle` discarded; the `delete_webhook` call lives in the graceful-shutdown
future (`axum.rs:217-225`), which is dropped unpolled when `serve` errors.

Correction to B6 impact ("application keeps running with a dead listener"): on panic
unwind the spawned task drops the router, including `WebhookState.tx`
(`axum.rs:388-392,439-444`); the cloned senders die, so `ReceiverStream` drains and
ends. A `Dispatcher` consumer therefore breaks its loop, calls `done()`
(`dispatching/dispatcher.rs:664-673`) and `dispatch()` returns `Ok` — silent successful
termination with the webhook still registered at Telegram (deliveries retry against a
dead port). The defect is real, but its shape is "silent Ok exit + lost delete", not a
hung process. Low retained.

## B6-D05 — Polling `limit` validation bypass via pub fields — refuted (fixed by #766)

B6 was correct at `00e24f93`. At current HEAD the bypass is closed on every path:

- `PollingBuilder` is now `#[non_exhaustive]` (`polling.rs:55`), so external literal
  construction is impossible; fields remain `pub` (`polling.rs:58-64`).
- `limit()` setter validates (`polling.rs:100-106`); `build()` delegates to
  `try_build()` and panics on error (`polling.rs:166-172`); `validate()` checks limit
  (and timeout) against `config_limits::polling_limit_valid` = `1..=100`
  (`polling.rs:180-188,235-243`; `config_limits.rs:7-9`); `try_build()` validates before
  constructing (`polling.rs:195-214`).
- `Polling`'s fields are private (`polling.rs:357-375`) and the only constructor is
  `try_build` (`polling.rs:200`); `polling_default` goes through `build()`
  (`polling.rs:229-230`). `delete_webhook(self)` (`polling.rs:150-154`) returns the
  builder unchecked, but any subsequent `build()` re-validates. No residual bypass found.
- Executed: `tests/builder_validation.rs:28-50` asserts `validate()`/`try_build()`
  agreement for all 256 `u8` values via direct field assignment — passes; unit tests
  `polling.rs:685-716` (zero/>100 direct-assignment panics, boundaries) — pass.
- Landed in `307471e7` ("Add fallible dispatcher and polling configuration", PR #766,
  merged `28ec3147`), i.e. after B6 HEAD. Verdict for current code: refuted/closed.

## B6-D06 — `webhooks::Options` pub fields bypass validation — confirmed, impact expanded

- `Options` fields are `pub` with no `#[non_exhaustive]` (`webhooks.rs:8-61`, struct
  literal use is demonstrated in `axum.rs:253-261`). `path()` setter checks nothing
  (`webhooks.rs:82-84`); `max_connections()` performs no 1–100 check
  (`webhooks.rs:98-100`); `secret_token()` validates (`webhooks.rs:115-120`) but direct
  assignment bypasses `check_secret` (`webhooks.rs:189-203`).
- Consequences verified: `setup_webhook` only generates a secret when `None`
  (`webhooks.rs:129-131,155`), so an invalid `Some(_)` is sent verbatim to Telegram
  (`webhooks.rs:160-164`) and stored verbatim in the webhook state (`axum.rs:391`);
  the header extractor then `400`s on any invalid-format header before comparison
  (`axum.rs:482-491`) — a permanently bricked endpoint (`400`/`401` forever), not
  merely "a token Telegram rejects". `max_connections: Some(0)`/>100 reaches Telegram
  verbatim on setup paths (API error → clean `Err` from `axum_to_router*`) and is
  silently ignored on `axum_no_setup*`. An invalid `path` reaches `Router::route`
  (`axum.rs:386`), whose `panic_on_err!` wrapper panics on matchit insertion errors
  (path not starting with `/`) — startup panic in `axum_no_setup*`, as B6 stated.
  `Options::new` derives `path` from the URL (`webhooks.rs:66-77`), so only manual
  assignment/setter use is exposed.

## B6-D07 — `hint_allowed_updates` divergence — confirmed (timing corrected)

- Polling: unconditional overwrite with the TODO still present (`polling.rs:461-465`).
  Correction to B6's "replaces mid-flight": the live stream cloned the list at
  `as_stream` (`polling.rs:476`), so a re-hint affects only the next generation; the
  parent `Polling.allowed_updates` is never cleared (only the stream copy is cleared on
  success, `polling.rs:538-542` via `polling/subscription.rs:4-10`).
- Webhooks: `// FIXME: this should support hint_allowed_updates()` (`axum.rs:396`);
  `StatefulListener::new` installs no hint closure (`stateful_listener.rs:41-46`) and
  the default hint is a no-op (`stateful_listener.rs:87-91`). `Options` has no
  `allowed_updates` field (`webhooks.rs:8-61`) and `setup_webhook` never sets it on the
  payload (`webhooks.rs:160-164`). The dispatcher's hint from the handler description
  (`dispatching/dispatcher.rs:606-609`) is therefore silently dropped for webhooks.
  Confirmed, Low.

## B6-D08 — Cancelled dispatch wedges `ShutdownToken` — confirmed and extended

- `start_dispatching()` panics unless `Idle` (`utils/shutdown_token.rs:135-147`);
  `done()` is called only at the end of `start_listening`
  (`dispatching/dispatcher.rs:627` start, `:673` done). No RAII/drop guard exists
  (these are the only call sites). File unchanged `00e24f93..60ef6e74`.
- #771 (dispatcher cancellation, `cb352199`) added abort guards for ctrlc/idle-join
  tasks in the dispatcher but left this gap untouched.
- Extensions beyond B6: (a) cancellation *or panic unwind* anywhere in the loop
  (`dispatcher.rs:632-671`) skips `done()`; (b) the wedged token is worse than a panic —
  `shutdown()` still admits callers while `Running`/`ShuttingDown`
  (`shutdown_token.rs:58-67`) and returns a future that can never resolve (no future
  `done()` will ever increment `completions`), so a well-behaved caller hangs instead
  of erroring; (c) normal restart-after-`done()` is a deliberate, tested contract
  (`shutdown_token.rs:322-348`), so cancel-then-reuse on the same `Dispatcher` is a
  legitimate expectation that currently panics at `shutdown_token.rs:139-142`.
  Docs contemplate dropping the `Dispatcher` on cancel (`dispatcher.rs:585-590`) but
  promise nothing about reuse-after-cancel. Low retained.

## B6-D09 — Drafter terminal duplication — confirmed

`machine/terminal.rs` is unchanged since B6 (`handle_commit` `:21-396`,
`handle_finish` `:398-736`, `handle_abort` `:738-858`). The load-bearing divergence is
still only implicit: commit closes the source only when `!payload_invalid`
(`terminal.rs:190-192,364-365`), finish closes unconditionally at entry
(`terminal.rs:404`). No behavioural defect claimed or found; maintainability risk stands.

## B6-D10 — Mutex-poison cascade / callback panic contracts — corrected

Core confirmed at current lines: source `expect`s at `source.rs:104,122,127,131,135,142,152,166,170`
(replace) and `:205,220,225,229,233,240,247,258,262` (accumulator); limiter at
`limiter.rs:282,301,350`; generation mutex at `machine.rs:304,336,1079,1102,1307`.
User code still runs under the accumulator lock (`source.rs:211` apply, `:221`
snapshot, `:251` reset) and `ReplacePreview::snapshot` clones user `P` under lock
(`source.rs:123`). Neither `DraftAccumulator` (`source.rs:8-15`) nor `DrafterBackend`
(`backend.rs:45-51`) states a must-not-panic requirement; snapshot docs require only
bounded/non-blocking (`source.rs:37-42`). Observer panics remain contained
(`machine.rs:308-326`, `catch_unwind` at `:309,319`); a backend panic still kills the
single `tokio::spawn`ed worker (`machine.rs:1182-1184`) while `DraftSink::update/push`
(`machine.rs:52-61`) keeps accepting into the source until terminal calls surface
`WorkerStopped*` (`machine.rs:1259-1260`).

Correction: the `ReplacePreview` *replaced-preview Drop-under-lock* hazard (drop of the
evicted preview ran inside `apply`/`reopen_segment`, so a panicking/blocking `Drop`
poisoned or stalled the source — a path B6 did not identify) is **fixed** since B6:
the evicted preview is extracted under the lock and dropped after release
(`source.rs:99-118,148-163`, regression tests `source.rs:481-547`). Remaining vectors
are the accumulator callbacks and `snapshot` clone above. Inconsistency worth noting:
`WaiterGuard::drop` tolerates poison (`limiter.rs:217-218`) while neighbours `expect`.

## B6-D11 — Double snapshot per preview attempt — corrected impact

Mechanism confirmed: first snapshot for the no-op check (`machine.rs:585-591`, only when
request scheduling is active and the backend may skip), second after permit acquisition
(`machine.rs:619`); `ReplacePreview::snapshot` clones under lock (`source.rs:121-124`).
Correction: the second read is deliberate freshness (comment `machine.rs:617-618` —
updates arriving during the permit wait must replace the stale payload), and the sent
payload is always the second snapshot. The first snapshot's decision cannot cause a
wrong payload: first-noop exits after marking that exact revision delivered
(`machine.rs:592-597`); changed-to-noop is caught on the second snapshot
(`machine.rs:627-637`); noop→non-noop simply proceeds. Real remaining costs are the
extra clone and invoking user `snapshot()` twice with no documented idempotence
requirement (`source.rs:37-42`). Behavioural-impact wording in B6 was overstated.

## B6-D12 — `InProcessRateLimiter` weaknesses — corrected (overflow facet fixed)

Core claims verified at current lines: unbounded waiter push per `acquire`
(`limiter.rs:286`, removed on grant `:319` or guard drop `:212-222`); two full rescans
per iteration (`find` `:302`, priority `any` with per-waiter `availability_deadline`
`:307-312`); yield-spin priority path (`:339-341`); missing waiter returns an
unreserved `Ok(DrafterPermit::new())` (`:302-305`); `Closed`/`QueueFull`/`Superseded`
(`limiter.rs:54-58`) are never produced by this implementation; priority blocking has
no per-chat key filter (`:307-312`).

Correction: a facet B6 did not list — `now + interval` inside the locked admission
transition (and `deadline - retry_after` in `penalize`) could panic on non-representable
`Duration`s, poisoning the limiter — is **fixed** since B6 by `saturating_deadline`
(`limiter.rs:237-243,314-321,347-351`) with regression tests (`limiter.rs:567,603`).

## B6-D13 — Duplicated helpers / dead surface — confirmed (line updates)

All duplications still present and logic-identical where claimed:
`has_uri_scheme` in `utils/time/model.rs:26-38` vs `utils/time/markdown.rs:1923-1925`
(delegating to `uri_scheme` at `:1927-1935` — same predicate, two owners);
`escape_html` in `utils/time/token.rs:156-158` and `utils/time/markdown.rs:2007-2009`;
`ParsedMainMarkdown`/`ParsedLlmMarkdown`/`ParsedHtml` triplicated fields
(`markdown.rs:26-47`); `RenderedMessage` stores markdown+compiled+rich payloads
(`markdown.rs:50-57`); `help_username.rs:1-7` still ignores `_previous`;
`DraftSink::update`/`push` remain one closure under two names (`machine.rs:52-61`);
`webhooks` without `webhooks-axum` still compiles `Options` with no listener
constructor (`Cargo.toml:47-48`; `webhooks.rs:134-141`; `tuple_first_mut` at
`webhooks.rs:215-217` is then dead). Info retained.

## Missed defects (B6R)

### B6R-01 — **High** — Polling prefetch snapshot freezes a stale offset; every drained batch is redelivered once

`poll_next` (`polling.rs:505-655`) creates the *next* `get_updates` request in the same
call that receives a normal (non-drop) batch: the `Ok(updates)` branch only buffers
(`polling.rs:564-567`, watermark deliberately not advanced until yield, `:513-519`),
then execution falls through to request construction (`polling.rs:611-648`), which
captures `offset = last_issued_offset` — still the pre-batch watermark — into the
payload (`:616,641-646`) and stores the future in `in_flight`. The future is not polled
while the buffer drains (buffer branch returns first, `:516-519`), so the request goes
on the wire later with the frozen stale offset. Real Telegram semantics (updates are
forgotten only when a later request confirms them via offset) return the same batch
again: **each batch is delivered twice** in a continuously polled stream, and the
watermark moves backwards on the redelivery (`polling.rs:517` unconditional assignment),
falsifying B6 contract #1's monotonicity claim. Trigger conditions, precisely: normal
non-empty batch + consumer drains the buffer completely and polls again *without*
stop/drop in between. Unaffected paths: empty batches (offset still correct), the
initial-drop batch (watermark advanced in the receipt branch, `polling.rs:561-562`,
before construction), stop/drop before polling the prefetch (stopping branch discards
`in_flight` unpolled, `polling.rs:526-531`).

Empirically confirmed with a temporary integration test (offset-driven mock modelled on
`tests/polling_generations.rs`; file created, run, deleted): batch `[10,11]` at
offset 0, consumer keeps polling, second request arrived with **`offset=0`** and the
consumer received **`[10, 11, 10]`** instead of `[10, 11, 12...]`.

Why B6 and the suite missed it: every multi-update scenario in
`tests/polling_generations.rs` (e.g. `:155-164`, `:161-164`, `:323-325`) and
`tests/polling_allowed_updates.rs` (`:89-93` single visible update then stop) stops or
drops the stream before the stale prefetch is ever polled. Executed: all 16 tests in
the three polling suites pass at current HEAD — they mask the bug rather than cover it.
The bug is present at B6 HEAD and at `origin/next` (fork's #214 rework,
`adf2285b`/`384b0d8b`); fix direction: do not construct the next request while the
buffer is non-empty (yield a buffered item / return `Pending` instead of falling
through), i.e. build the request only when the buffer is empty; add a
drain-two-batches-without-stopping regression test.

### B6R-02 — Low — Webhook listener is silently one-shot; reuse after stop yields a dead stream that returns `Ok`

Promotes B6 Open Q6. The listener embeds one `(ReceiverStream, StopToken)` pair
(`axum.rs:383-403`); `stop_token()` always clones the same token (`axum.rs:400`), and
after stop the handler closes the sender (`axum.rs:334-337`), permanently ending the
stream. There is no per-generation re-initialisation like polling's
(`polling.rs:293-300,405-412`). Re-dispatching the same webhook listener after a
graceful shutdown therefore completes immediately with `Ok` and processes nothing,
while the external server (the `axum_no_setup` use case) keeps answering `503`.
The doc note at `axum.rs:282-287` ("after `.stop()` the listener will not produce new
updates") never states the listener is single-use. State the contract or re-create
the pair per generation.

### B6R-03 — Low — `polling_default` swallows webhook-deletion failure; bot then loops on conflict errors

`delete_webhook_if_setup` logs and proceeds on both failure modes (`polling.rs:257-262`
get-info failure returns early without attempting delete; `:268-270` delete failure is
log-only), and `polling_default` builds an infallible `Polling` regardless
(`polling.rs:224-233`). If a webhook remains registered, Telegram does not serve
`getUpdates`, so the stream yields an API error every backoff cycle
(`polling.rs:569-601`) and the dispatcher logs/continues forever — the bot looks alive
but receives nothing, with only two `error!` lines at setup as the signal. B6 recorded
this as contract #8 without flagging it. At minimum document it; a fallible variant
mirroring `try_build` would fit the new configuration API.

### B6R-04 — Low — Panicking `backoff_strategy` closure unwinds through `Stream::poll`, compounding B6-D08

The user-supplied closure is invoked inline in `poll_next` (`polling.rs:591`) with no
panic contract in its docs (`polling.rs:138-147`) and no containment — contrast the
dispatcher containing listener *error-handler* panics
(`dispatching/dispatcher.rs:691-702`) and the drafter containing observer panics
(`machine.rs:309`). A panic kills the dispatch future mid-cycle (having already taken
`in_flight` at `polling.rs:537` and not yet armed `eepy`), which additionally wedges
`ShutdownToken` per B6-D08. Document "must not panic" (as recommended for drafter
traits in B6-D10) or contain it.

### B6R-05 — Info — `ClosableSender` poison-`unwrap` inconsistent with neighbouring recovery patterns

`webhooks/axum.rs:462-468` uses `read().unwrap()`/`write().unwrap()`, while
`stop.rs:25-27` recovers via `into_inner()` and the limiter's guard drop tolerates
poison (`limiter.rs:217`). The critical sections (clone/`take`) make poisoning
practically unreachable, so this is defence-in-depth only: if poisoned, every webhook
request panics in the handler. Align with `into_inner()` recovery.

### B6R-06 — Info — `ParseError` is not `#[non_exhaustive]`

`utils/command.rs:374-397` exposes a freely matchable enum, unlike the house convention
in newer error types (`PollingConfigError`, `polling.rs:27-30`;
`StarTransactionStreamError`, `sugar/bot/star_transactions.rs:9-12`). B6 noted this
only in the coverage table. Adding a variant will break downstream exhaustive matches;
annotate when the API is next touched.

## Latent at B6 HEAD, already fixed in current HEAD (no action)

These were missed by B6's panic inventory but are closed by intervening merges; listed
so the B6 panic inventory is not trusted as exhaustive:

- Limiter deadline-overflow panic+poison (see B6-D12 correction).
- `ReplacePreview` evicted-preview `Drop` under lock (see B6-D10 correction).
- `malformed_llm` char-boundary slice panic: at B6 HEAD, `&source[index..end]` with a
  byte-derived `end` could slice inside a multi-byte character (e.g. `"now+1é/"` in the
  LLM dialect) and panic the renderer; now snapped to boundaries with guaranteed
  progress (`utils/time/markdown.rs:1247-1278`) and regression-tested (`:2150+`).

## B6 Open Questions — resolutions

- **Q1 (body-limit interplay):** resolved — see B6-D03.
- **Q2 (TraceLayer secret exposure):** resolved negative. tower-http 0.6.11 defaults
  `include_headers: false` for both span creation and response logging
  (`make_span.rs:38-46`, `on_response.rs:50-58`); the default on-request log carries
  method/URI/version only. The extractor's header removal (`axum.rs:482-484`) is not
  load-bearing for this.
- **Q4 (ID monotonicity):** subsumed by B6R-01 — the watermark regresses internally
  even for well-ordered server batches. A non-monotonic batch would additionally
  regress it at yield (`polling.rs:517` assigns unconditionally); a `max()` guard is
  cheap defence once B6R-01 is fixed.
- **Q6 (webhook listener reuse):** promoted to B6R-02.
- **Q7 (rich-text recursion depth):** resolved negative — depth is bounded by
  construction. Markdown links terminate the label at the first unescaped `]`
  (`markdown.rs:1665-1667`), so a recursive label scan contains no complete nested
  link; HTML `<a>` labels end at the first `</a>` (`markdown.rs:1424-1436`), so nested
  `<a>` cannot recurse. `validate_link_label` (`markdown.rs:436-455`) then guarantees
  link labels contain only text nodes (tree depth ≤ 2), bounding
  `shift_node_ranges`/`render_fragment` recursion.
- **Q10 (`set_reaction` signature):** resolved intentional — it mirrors the core
  mandatory arguments and leaves `.reaction(...)` to the payload builder
  (`sugar/bot.rs:54,172-174`); same shape as sibling sugar methods.
- **Q12 (`StatefulListener` naming):** resolved cosmetic — the swapped `Sf`/`Hauf`
  names in the `AsUpdateStream` impl (`stateful_listener.rs:60` vs struct `:18`) do not
  affect bounds, since that impl constrains neither parameter.

## Executed evidence

- Temporary reproducer for B6R-01 (offset-driven local HTTP mock, drain-without-stop):
  **FAIL as predicted** — request #2 carried `offset=0`, sequence `[10, 11, 10]`.
  File deleted after the run; `git status` clean of it.
- `cargo test -p teloxide --test polling_generations --test polling_allowed_updates
  --test polling_timeout_location`: **PASS** (10+5+1) — demonstrates masking.
- `cargo test -p teloxide --test builder_validation` (polling case) and
  `cargo test -p teloxide --lib polling`: **PASS** — B6-D05 closure evidence.
- NOT RUN: full workspace suite, drafter/time test suites (verdicts there rest on
  source reading plus the diffs above).

## Bottom line

11 of 13 B6 defects stand (2 with corrected impact, 3 with a since-fixed facet);
B6-D05 is refuted by the #766 fallible-configuration work. B6 missed one High defect
(B6R-01, polling redelivery — empirically reproduced), which also invalidates its
"no High defects" claim and its polling monotonicity contract, plus four lower-severity
items (B6R-02…B6R-06) and three already-fixed latent panics its inventory overlooked.
Fix priority: B6R-01, then B6-D01/D08, then B6R-02 contract clarification.
