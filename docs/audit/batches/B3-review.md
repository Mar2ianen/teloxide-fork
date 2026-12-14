# B3 review — adversarial re-check of B3-D01…D17 (spot-verified subset)

Scope note: worktree HEAD at review time is `f2a53004cdbf28635b2527f0687bc8f2fe6a9995`. Verified `git diff 00e24f9368979b7c1a6fbe8ef62916ee4bb45b58 HEAD -- crates/teloxide-core/src/outbound crates/teloxide-core/src/net crates/teloxide-core/src/bot crates/teloxide-core/src/errors.rs` is empty (only audit docs were added since the audited commit), so all line evidence below applies to the audited code.

## Verdict по проверенным дефектам

### B3-D01 — Parked (reserved) jobs stall in an idle queue — **confirmed**

Every step of B3's chain reproduces in code, and the full trace was reproduced empirically (see below).

1. **One head per reservation per tick.** `promote_reservations` (`scheduler.rs:1366-1408`) collects expired reservations, then for each pops exactly one `queue.pop_front()` (line 1387) and re-inserts it via `push_reference` (line 1405). Contrast `promote_delayed` (`scheduler.rs:1214-1232`) and `promote_blocked` (`scheduler.rs:1301-1360`), which drain *all* due entries in `while` loops. `grant_ready` calls `promote_reservations` exactly once per pass (`scheduler.rs:1577`).
2. **Re-arm to `until == now` when the next head already fits.** After each grant the actor path calls `rearm_reservations` (`scheduler.rs:1592-1593`, `1442-1471`). `earliest_for` returns `Some(now)` when the weight fits (`scheduler/window.rs:85-88`), and the re-arm stores `reservation.until = until.max(now)` (`scheduler.rs:1468`) — i.e. `now` for the still-parked next head.
3. **`next_deadline` ignores `until <= now`.** Reservations are considered only when `reservation.until > now` (`scheduler.rs:2350-2354`); with no other `earliest`, it returns `SchedulerWakeup::ExternalEvent` (`scheduler.rs:2355-2359`).
4. **Actor sleeps ~365 days.** `run_admission` performs exactly one `grant_ready` pass and one `next_deadline` (`actor.rs:1250-1255`); the loop then waits in `select!` on lifecycle/enqueue/timer (`actor.rs:1328-1363`), and `ExternalEvent` parks the timer at `now + 365 days` (`actor.rs:1268-1270` — same literal duration as `BLOCKED_FOREVER_DELAY`, `scheduler.rs:41`, but a separate site).

Escape paths checked — none is autonomous; each requires an external event, exactly as B3 states:

- **Any command wake** (enqueue, completion, cancel of another job, even read-only `snapshot`/`limits`): the `select!` returns, the loop drains lifecycle commands and runs one more admission pass, promoting exactly one more head per expired window per pass. Verified empirically for `snapshot()` (below).
- **`set_limits`/`set_class_limits`**: `rearm_blocked_and_parked` takes *all* reservations and re-pushes every queued reference (`scheduler.rs:2162-2175`) — this unsticks everything in one pass, but requires an operator call.
- **Cancel of the reservation owner**: `release_reservation` wakes the whole parked FIFO (`scheduler.rs:868-884`). Cancel of the stalled job itself trivially removes it (`scheduler.rs:897-912`).
- **No timer-based rescue**: post-pass there is no live candidate left in the heap (the grant loop pops to `None`, `scheduler.rs:1581,1659-1739`); aging events of parked jobs are inactive and are discarded by `promote_aging` (`scheduler.rs:1044-1046`) / drained at the heap top in `next_deadline` (`scheduler.rs:2319-2332`); permanent blocked entries are excluded from deadlines (`scheduler.rs:2344`).

Empirical reproduction (temporary public-API test with paused Tokio time, run once and deleted; not left in the tree): global window 10/60 s, nine weight-1 permits held uncompleted, weight-2 owner blocks and reserves, two weight-1 jobs park; after `advance(61s)` the owner and first parked job are granted while the second parked job (residual capacity 7/10) times out on a 10 s virtual-time `timeout`; a single `handle.snapshot().await` then grants it. Result: `1 passed`. This also confirms the per-wake semantics: in a busy system each wake batch promotes one head, so the stall persists (one head per batch) rather than clearing.

Verdict: **confirmed**, including High severity for an idle queue. B3's recommendation (return `Immediate` when an expired reservation still has a live queued head, or loop `grant_ready`) targets the right seam.

### B3-D02 — FIFO within effective priority violated by reservation succession — **confirmed**

- Contract: “FIFO within the same effective priority” (`scheduler.rs:10`), with the reservation mechanism described at `scheduler.rs:26-29` as an anti-starvation hold — nothing in `scheduler.rs:7-32` or `types.rs:13-17` exempts reservation succession from FIFO.
- Pinned test: `bounded_model_reservation_succession_inverts_fifo` (`scheduler.rs:5391-5430`) asserts production grants `[0, 1, 3, 2]` against the oracle's `[0, 1, 2, 3]` (`scheduler.rs:5428-5429`); its doc comment (`scheduler.rs:5381-5390`) self-describes the divergence. Re-ran it during this review: `1 passed` — the inverted order is current pinned production behaviour, not a stale expectation.
- Mechanism verified: at t10 the owner (job1) is promoted from the blocked heap and job2 from the reservation queue; job1's grant rearms the reservation to t20 for the next head (job3) (`scheduler.rs:1442-1471`, `scheduler/window.rs:85-97`); job2's admission then hits the active reservation and is `push_back`-ed behind job3 (`scheduler.rs:1618-1627`, gated by `reservation_active` at `scheduler.rs:1776-1788`). Hence `[0,1,3,2]`.
- Scope caveat (does not refute): the trace is equal-priority unlaned jobs. Strict lane FIFO (`scheduler.rs:11-13`) is unaffected.

### B3-D03 — Actor panics swallowed; overflow-prone `Instant` arithmetic — **confirmed, with corrections**

Confirmed:

- The actor loop result is discarded: `let _ = AssertUnwindSafe(...).catch_unwind().await;` with no logging of the payload (`actor.rs:1278-1371`, esp. 1366-1367), in contrast to the observer thread which logs (`actor.rs:1196`). Waiters do resolve `Closed` on actor death (`actor.rs:695-697`).
- Unchecked additions reachable from public config: `at + self.window` (`scheduler/window.rs:93`), `penalty_observed_at + duration` (`scheduler.rs:2040-2043`), `self.now() + duration` in penalize handling (`actor.rs:1162-1165`, public API at `actor.rs:510-512`), and `ready_at + Duration::from_nanos((target - base) * quantum)` where `quantum` is `as_nanos()` (u128) truncated `as u64` (`scheduler.rs:1027-1028`) — the multiplication overflows (debug panic / release wrap) for quanta ≳ 2 years at maximal boost. Construction/`set_limits` validation rejects only zero values (`scheduler.rs:426-454`, `2085-2089`, `2205-2209`).

Corrections to B3's framing (do not change the verdict):

- The server-controlled `RetryAfter` path cannot overflow an `Instant` in practice: the wire type is `Seconds(u32)` (`types/seconds.rs:11`), max ≈136 years, converted at `adaptor.rs:470-474`. The real effect of a huge value there is a ≈136-year scope freeze, not a panic (see B3R-01). Panic requires absurd caller-supplied `Duration`s (public `penalize`, window/quantum config).
- “Silently” is overstated: the std panic hook still prints to stderr even when `catch_unwind` discards the payload; what is missing is structured/`log`-crate diagnostics and any restart.
- The lane-mode `debug_assert` (`scheduler.rs:1184`) is not reachable through the public API (lane keys are minted per lane object with a fixed mode, `actor.rs:359-370`); it is defence-in-depth, not a live defect path.

### B3-D05 — Any 5xx sleeps 10 s before body read; status/`error_code` discarded — **confirmed**

- `DELAY_ON_SERVER_ERROR = 10s` (`net/request.rs:20`) is slept in `response_text` before `response.text().await` (`net/request.rs:135-140`), with no retry afterwards. The sleep consumes the default 17 s total-timeout budget on the native path too (client timeout spans body read; `net.rs:86`), not only on the workers path (`net/request.rs:119-124`) as B3 emphasised — a 5xx arriving late can turn a definite server answer into a network timeout.
- `error_code` is commented out and ignored (`net/telegram_response.rs:28-30`); when `parameters` are present the `ApiError` description is dropped in favour of `RetryAfter`/`MigrateToChatId` (`net/telegram_response.rs:40-43`). HTTP status is otherwise unused (`net/request.rs:135-140`).

### B3-D06 — `timeout_hint` plumbed then discarded; 17 s default governs — **corrected**

Behaviour confirmed, defect classification corrected:

- Plumbing exists at all three `Bot::execute_*` sites (`bot.rs:259-281`, `299-314`, `332-347`) and is discarded as `_timeout_hint` with explicit “intentionally not applied” comments (`net/request.rs:30,52-56,68,92-96`). Default client total timeout is 17 s (`net.rs:86`; workers `net.rs:99`, `net/request.rs:119`). Downloads on a default client likewise die at 17 s total (`net/download.rs:129-137` chunk loop under the client timeout), though downloads never take a hint at all.
- However, this is a documented, tested contract, not an oversight: `Payload::timeout_hint` states the client timeout is authoritative and callers must size it above the poll timeout (`requests/payload.rs:33-40`; likewise `net.rs:75-79`), and `tests/timeout_hint_contract.rs:1-3,78-201` pins client-governs semantics (issue #404), including `get_updates().timeout(30)` failing under a 100 ms client (line 84).
- Residual issue is narrower than B3 states: the parameter is dead plumbing for the bundled transports, and the default-client footgun (long-poll >17 s, bulk transfer >17 s) — hence **corrected** (facts right; Medium-as-defect overstated against the documented #404 contract; at most Low/dead-parameter).

### B3-D07 — `OutboundRequestError` loses source chain and `is_api_error` — **confirmed**

- `source()` returns `None` for `Inner` (`adaptor.rs:81-92`, tradeoff documented in the comment at lines 84-88); only `Acquire` exposes a source.
- `AsResponseParameters` forwards `response_parameters()` but does not override `is_api_error` (`adaptor.rs:94-103`), so the trait default `false` (`errors.rs:170-172`) applies — unlike `RequestError`, which reports definite server answers (`errors.rs:189-192`), whose documented purpose is exactly to distinguish safe-to-retry API rejections from ambiguous lost responses (`errors.rs:166-169`).
- Nuance, not a refutation: `retry_after()`/`migrate_to_chat_id()` still work through the forwarded `response_parameters()` (trait defaults, `errors.rs:174-186`), and the only in-repo `is_api_error()` caller (`teloxide/src/update_listeners/polling.rs:508`) sees unwrapped `RequestError`, so in-repo impact is nil; the loss hits downstream users of `Outbound` as B3 describes.

## Missed findings

### B3R-01 — Unclamped server `RetryAfter` freezes a scope for up to ~136 years (Low)

The wire `retry_after` is `Seconds(u32)` (`types/seconds.rs:11`, `25-27`): max ≈ 4.29×10⁹ s ≈ 136 years. The adaptor converts it verbatim into a completion (`adaptor.rs:470-474`) and the scheduler penalizes the scope until `penalty_observed_at + duration` with no clamp, cap, or log (`scheduler.rs:2040-2043`); the penalty is retained while `until > now` (`scheduler.rs:2290-2292`). A buggy local Bot API server (or a hostile endpoint — the threat model B3-D04 already assumes) returning a huge `retry_after` silently freezes that scope for over a century; no operator-visible warning exists. B3-D03 framed this path as an overflow panic; the `u32` bound prevents that — the actual effect is the freeze. Fix direction: clamp penalty durations to a documented maximum at the adaptor/scheduler boundary.

### B3R-02 — Loopback local download copies any absolute path the server names (Low)

For loopback API URLs, `download_file` branches to a local copy (`bot/download.rs:33-35`); the guard is only “absolute path + loopback host” (`bot/download.rs:63-72`) and `copy_file` opens the path verbatim (`bot/download.rs:74-78`). There is no containment under any expected root and no documented trust requirement at the `Download` trait surface (`net/download.rs:43-46`). In the canonical flow (`get_file` → `file.path` → `download_file`), a compromised or buggy local Bot API server can name e.g. `/etc/passwd`-class paths and have the bot process copy them into the caller's destination. Preconditions (user configured a loopback API URL and passes server-supplied paths) keep this Low, but B3-D13 covers only the stream-branch inconsistency, not the missing containment/trust documentation.

### B3R-03 — Outbox heartbeat has an unchecked `tokio::Instant` addition (Low, same family as B3-D03)

`LeaseHeartbeat::drive` resets its timer with `tokio::time::Instant::now() + self.renew_period` (`outbox.rs:389`, `renew_period = lease_for / 3` at `outbox.rs:357`) without the `checked_add` used for the `SystemTime` side in the same function (`outbox.rs:381-383`; also `657`). Validation rejects only a zero `lease_for` (`outbox.rs:440-442`). An absurd `lease_for` therefore panics inside the caller-driven worker future — the outbox has no `catch_unwind` containment like the actor (`outbox.rs:463-470` propagates), so the panic also drops the rest of the claimed batch mid-flight. B3-D03's overflow inventory missed this site.

## Overall

B3 is accurate on the items re-checked. B3-D01 (High) and B3-D02 (Medium) are fully confirmed — D01 by code trace and by an empirical public-API reproduction including the `snapshot()` escape hatch; D02 by the pinned test (re-run green) and its mechanism. Of the four additional spot-checks: B3-D03, B3-D05 and B3-D07 are confirmed (D03 with scope corrections: server `RetryAfter` is `u32`-bounded, panic hook still prints to stderr, lane `debug_assert` unreachable via public API); B3-D06 is corrected — the discarded hint and 17 s default are real, but they are the documented and test-pinned #404 contract, leaving dead plumbing rather than an undocumented defect. Three further Low findings were missed (B3R-01 unclamped ~136-year `RetryAfter` freeze — which also corrects D03's overflow framing for that path; B3R-02 uncontained loopback local-file download path; B3R-03 unchecked heartbeat `Instant` addition in the outbox). No missed defect more severe than B3-D01 was found in `outbound/**`, `net/**`, `bot/**`, `errors.rs`: cancellation linearization (`actor.rs:121-133,709-723,763-773,1222-1241`), permit drop/barrier paths (`actor.rs:900-960`, `adaptor.rs:391-403,440-450`), stale-heap compaction for candidate/blocked/delayed/reservation/lane structures (`scheduler.rs:730-732,1279-1289,1475-1514,1645-1655`), and outbox `checked_add`/poison handling (`outbox.rs:657,747-780`) all withstood re-checking.
