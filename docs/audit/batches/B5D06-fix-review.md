# B5-D06 fix review — commit 58a57be8

## Verdict

accept-with-notes

Commit `58a57be8` closes the dispatcher-loop part of B5-D06 as claimed:
the malformed-quarantine, error-kind and distribution-panic drops in
`process_update` now reach the configured `worker_error_handler`
(payload-free, via the contained `report_worker_error`) before the
function returns, and sync-prologue default-handler panics are now
tagged `DefaultHandlerPanicked`. The reviewer's mutant (reporting
`ErrorUpdate` instead of `MalformedUpdate` on the malformed path) is
killed, the dispatcher suite passes 35/35 and clippy is clean. Notes
below: the dialogue-`enter` residual stays log-and-skip (documented in
`defects.md` as "fixed (partially)", but not disclosed in user-facing
docs), the `worker_error_handler` builder doc's event list was not
updated for the new events, and a few coverage/latent items remain.

## Findings

### 1. Drop paths in `process_update` — three fixed paths confirmed; remaining exits enumerated

All three new reports are awaited *before* the `return` on their path:

- Malformed quarantine (`dispatcher.rs:708-727`): `report_worker_error`
  with `WorkerError::MalformedUpdate` at `:718-725`, then `return` at
  `:726`.
- Error-kind fallback (`:728-743`): `report_worker_error` with
  `WorkerError::ErrorUpdate` at `:737-741`, then `return` at `:742`.
- Distribution panic (`:747-767`): the `catch_unwind` arm logs, then
  `report_worker_error` with `WorkerError::DistributionPanicked` at
  `:760-764`, then `return` at `:765`.

Other exits from `process_update` (`:676-842`), checked adversarially:

- **Listener `Err` (`:683-704`)**: routed to the *listener* error
  handler (the correct separate policy channel), invoked inside an
  `async move` + `catch_unwind` so sync and async panics are contained
  and logged. Not silent, not a worker-policy bypass.
- **Semaphore `expect` (`:786-793`)**: `acquire_owned().await.expect(...)`
  would panic out of `process_update` (the `start_listening` loop at
  `:647`/`:665` has no catch) with no report — *if* reachable.
  Verified unreachable by construction: the semaphore is created once
  at `:397`, stored in the `Dispatcher` (`:441`), and no `close()` call
  on it exists anywhere in the crate (grep), so `AcquireError` cannot
  occur today. Latent note only: a future refactor that closes it
  would turn this invariant into an unreported loop-killing panic.
- **Undeliverable permit (`:817-838`)**: confirmed pre-existing and
  correct — the item is destructured into `update`/`permit`, then
  `UpdateUndeliverable` is reported (`:827-835`), and only afterwards
  is the permit dropped (`:837`). Report-before-release, no loss.
- **Retry success after first worker death (`:806-816`)**: reports
  `WorkerTerminated`. Undeliverable-after-retry reports as above.
- `try_dispatch_update`'s `expect`s (`:862`, `:868`, `:876-877`) are
  internal invariants (worker just inserted / registered), not
  reachable drop paths.
- Outside `process_update` (for completeness, unchanged by this
  commit): abnormal terminations during the shutdown drain in
  `await_workers_shutdown` (`:1000-1004`) are log-only — a documented
  exception already stated in the builder doc (`:108-109`).

Out-of-scope pre-existing boundary, unchanged: cancellation of the
dispatch future while awaiting any of these reports (B5-D04) can still
lose the in-flight report. That is the documented cancellation
residual, not a regression here.

### 2. Privacy — new variants carry no payload in fields, Display, Debug, or logs

- `MalformedUpdate { update_id, raw_len_bytes }` (`:1444-1449`) and
  `ErrorUpdate { update_id, raw_field_count }` (`:1454-1460`): only the
  update id and a size/count. No raw JSON, no text, no field names.
- `DistributionPanicked { update_id, message }` (`:1463-1468`): only
  the panic message extracted by the pre-existing `panic_message`
  helper (`:1374-1387`), same as `HandlerPanicked`. Adversarial caveat,
  not a defect of this commit: a user distribution function could in
  principle panic with a formatted update in the message, but that
  channel pre-exists (the loop already logged the same message before
  this commit) and now flows to the user's own policy handler.
- Display arms (`:1508-1523`) interpolate only id/size/count/message
  and explicitly say "payload omitted" for the malformed/error cases.
- The derived `Debug` — which is what the *default*
  `LoggingErrorHandler` prints (`error_handlers.rs:229-232`,
  `log::error!("{text}: {:?}", error)`) — therefore also stays
  payload-free for the three new variants. (Pre-existing
  `UpdateUndeliverable` Debug printing the full update is B5-D05
  territory, unchanged here.)
- The pre-existing `log::error!` lines at `:709-715`, `:730-736` and
  `:753-758` are byte-identical context in the diff; they still omit
  the payload (id + byte/field count, resp. panic message). The new
  report path adds no log line of its own except, on a policy-handler
  panic, `report_worker_error`'s log of the Display string (`:1341-1344`)
  — payload-free for these variants.
- Minor cosmetic note: under the default logging policy, a drop now
  produces the loop's `log::error!` line *plus* the policy's Debug log
  line (double logging). Volume/cosmetic, inherent to funneling
  through the default policy.

### 3. Containment — new paths call `report_worker_error`, never a raw handler

All three new sites call exactly `report_worker_error(&self.worker_error_handler, ...)`
(`:718`, `:737`, `:760`); none calls `handle_error` directly (grep over
the three variants confirms only these call sites). The helper
(`:1329-1346`) clones the handler `Arc`, invokes
`handler.handle_error(error)` *inside* `async move { ... }.catch_unwind()`
so both sync-prologue and async panics of the policy are caught, and
logs the panic instead of propagating it. A panicking
`worker_error_handler` on these paths therefore cannot kill the
dispatcher loop. Scope boundary (pre-existing, consistent with the
other inline reports): containment covers panics, not a *hanging*
policy — the report is awaited inline in the dispatch loop, so a
never-returning handler stalls dispatch (same as the pre-existing
`WorkerTerminated`/`UpdateUndeliverable` reports; cf. open B5-D03).

Coverage note: there is no dedicated panicking-policy test on the
three new paths, but they share the identical helper exercised by
`panicking_worker_error_handler_does_not_kill_the_dispatcher` etc.
(helper-level coverage by construction).

### 4. Sync default-handler prologue — fixed; EH phase unchanged and still sync-safe

- The default-handler invocation is now inside the async block
  (`:1271`: `async move { (default_handler)(update).await }`), so a
  sync panic in the user's closure prologue — evaluated inside the
  builder wrapper at `:87-90` (`handler(upd)`) — occurs during poll,
  inside `catch_unwind`, and is tagged `PanicPhase::DefaultHandler` →
  `WorkerError::DefaultHandlerPanicked` (`:1318-1320`).
- Regression test `default_handler_sync_panic_is_tagged_as_default_handler_panic`
  (`:1986-2007`) genuinely exercises the sync case: the closure returns
  `std::future::Ready<()>` and panics in its body before returning.
  Passes.
- Error-handler phase: untouched by this commit, still invokes
  `eh.handle_error(err)` inside `async move { ... }` (`:1261`), so a
  sync prologue panic in a hand-written `ErrorHandler` impl is likewise
  caught and tagged `ErrorHandlerPanicked`. This was probe-proven in
  the B5-D12 review; there is still no *committed* sync-prologue EH
  test (the committed EH test at `:1940` panics inside an async block)
  — coverage asymmetry note, symmetric-code assurance.
- Pre-existing residual, unchanged: `deps.get()` at `:1267` sits
  outside the default-handler catch, so a (hypothetical) panic there
  falls to the outer catch and is attributed to `HandlerPanicked`
  (`:1312`). Already noted in the B5-D12 review; not regressed.

### 5. Dialogue `enter` residual — accurately described as deferred

Verified: `enter` (`dialogue.rs:381-401`) is a dptree
`filter_map`/`filter_map_async` chain with no access to the worker
error policy; storage failures go through `enter_error_path`
(`dialogue.rs:552-566`) — redacted stage-only log + skip, or the
env-selected panic. The worker policy is never inserted into the
handler `DependencyMap`, so routing these drops genuinely needs
dependency plumbing. `defects.md:134` records B5-D06 as
"fixed (partially)" with this residual named, matching the commit
message. Note: the residual is disclosed in audit docs/commit message
only — neither `dialogue::enter`'s docs nor the
`worker_error_handler` builder doc mention it.

### 6. Notes (non-blocking)

- **Stale builder doc**: `worker_error_handler()` doc (`:103-113`)
  still lists only "a handler panic contained inside a worker, an
  abnormal termination of a worker task, and an update that could not
  be delivered" — the three new drop events are not mentioned. Suggest
  listing them (and the dialogue residual) there.
- **Display untested**: no test asserts the new Display strings (same
  coverage note as B5-D12). Field-level assertions in the three new
  tests (`:2012-2101`) are solid: exact variant, id, `raw_len_bytes > 0`,
  exact `raw_field_count == 2`, message substring, and handler never
  reached.
- **`#[non_exhaustive]`**: pre-existed on `WorkerError` (present at
  `58a57be8^:1388`); the commit message's non-breaking conclusion
  holds — no use of `WorkerError::` outside `dispatcher.rs` except the
  re-export.
- **Incidental hunk**: the same commit also flips the B6-D02 row in
  `docs/audit/defects.md` to fixed (its code fix landed in the child
  commit `c5db4907`). Doc-only, but unrelated scope inside this commit.

## Test runs

All runs in the shared worktree at HEAD `0935e236` (two commits past
`58a57be8`; `dispatcher.rs` verified byte-identical to the fix commit —
empty diff, sha256 below — across the intervening commits).
`TMPDIR=$PWD/target/tmp` for all cargo invocations. The tree carried an
unrelated parallel session's uncommitted `teloxide-core` edit during
the runs; it was not touched by the reviewer and the suite/clippy
below passed with it present.

- `cargo test -p teloxide --lib dispatching::dispatcher` — **PASS**,
  35 passed / 0 failed (matches the commit message), including the
  four new tests (sync default-handler tag + three B5-D06 drop tests).
- Mutant (malformed report returns `ErrorUpdate { update_id, raw_field_count: raw.raw_len_bytes() }`
  instead of `MalformedUpdate`; field renamed to keep it compileable):
  `malformed_update_drop_reaches_error_policy` — **FAIL as required**
  (`expected MalformedUpdate, got ErrorUpdate { update_id: UpdateId(7), raw_field_count: 55 }`).
  Restored from backup; `dispatcher.rs` sha256
  `afd774743f06307f812076c551ec2456bf0de160e3afc17c623e5b41ac756935`
  matches the pre-mutant hash exactly, `git diff` on the file is empty,
  and the single test re-run after restore passes.
- `cargo clippy -p teloxide --lib --all-features -- -D warnings` —
  **PASS** (clean, no warnings).
