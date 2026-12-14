# B5-D05 fix review — commit 204e5dc4

## Verdict

accept-with-notes

Commit `204e5dc4` closes the stated leak on the default unhandled-update
path: the default `default_handler` no longer logs the full `Update`
Debug dump (message text, chat/user data) but a privacy-safe summary —
update id plus an exhaustive `UpdateKind` tag — via the new private
`summarize_unhandled_update`. The summary accesses no payload field on
any branch, the sole production caller uses the summary, all 31
`UpdateKind` variants are covered with tags matching the variant names,
the Debug-dump mutant is killed by the new unit pin, the dispatcher
suite passes 36/36, clippy is clean, and custom `default_handler`s are
untouched. Notes below (not blockers for this commit, but they must be
carried): one adjacent default-logging path still Debug-prints a full
update (`WorkerError::UpdateUndeliverable` through the default
`LoggingErrorHandler`), so the new `worker_error_handler` doc sentence
"Dropped-update events carry only the update id and size/field counts,
never the payload" is overbroad as written and B5-D05 should not be
recorded as closed for every default-logging path without a residual
note; only two of the 31 tags are behaviorally pinned; and an example
still models the old `{upd:?}` pattern in an explicit custom handler.

## Findings

### 1. Privacy of `summarize_unhandled_update` — PASS (for the default unhandled path)

`summarize_unhandled_update` (`dispatcher.rs:1398-1434`) reads exactly
two things from the update:

- `&upd.kind`, matched for its discriminant only — every arm binds the
  payload as `_` and yields a string literal tag (`:1400-1432`);
- `upd.id.0` (the `u32` update id) in the final format (`:1433`).

No arm formats, displays, or otherwise touches the payload, and the
function contains no other access to `upd`. The output shape is fixed:
`Unhandled update {id} ({kind})`.

The sole production caller is the default closure in
`Dispatcher::builder` (`dispatcher.rs:517-520`):

```rust
log::warn!("{}", summarize_unhandled_update(&upd));
```

Grep for `Unhandled` over `dispatcher.rs` returns only that call, the
function's own format string, and the two test assertions
(`:2155`, `:2161`); there is no second `{upd:?}` unhandled log site in
the file. The new pin is meaningful: the `update(9)` fixture
(`:1665-1677`) embeds text `"hello"`, a `from` user named `User` with
id 200, and a chat named `Chat` with id 100, and the test asserts
*exact equality* with `"Unhandled update 9 (message)"` — stronger than
its trailing `contains("hello")` / `contains("User")` checks, since
exact equality also excludes the chat/user ids. Allocation of one
`String` per unhandled update is immaterial on this cold path.

### 2. Exhaustive `UpdateKind` match — PASS

- `teloxide-core` defines 31 `UpdateKind` variants
  (`crates/teloxide-core/src/types/update.rs:97-245`; counted
  programmatically). The match in `summarize_unhandled_update` has
  31 arms: no missing variant, no extra arm, and the arm order is
  identical to the enum definition order, which eases future review.
- There is no wildcard arm, so the match is exhaustive by construction:
  a future `UpdateKind` variant fails compilation until a tag is added.
  The function is total over the current enum.
- Each tag is the snake_case form of its variant name
  (`Message` → `message`, `EditedMessage` → `edited_message`, …,
  `PreCheckoutQuery` → `pre_checkout_query`, `MyChatMember` →
  `my_chat_member`, etc.), verified arm-by-arm — no tag contradicts its
  variant. The only deviations are the deliberate `_update` suffixes:
  `Error` → `error_update`, `Malformed` → `malformed_update`. These are
  unambiguous and semantically correct (they describe the update's
  disposition, and avoid bare `error`/`malformed`).
- Reachability: the `Error` and `Malformed` arms are not reachable via
  the default handler, because `process_update` intercepts both kinds
  before routing and returns (`dispatcher.rs:712-750`: malformed
  quarantined at `:713-732`, error-kind dropped at `:733-748`, both
  reported through `worker_error_handler` and never dispatched to a
  worker). They are still required for totality, `Error` is
  behaviorally pinned (`:2159-2161`), and the `Malformed` tag is
  correct by inspection. Minor coverage note: the other 29 tags have
  no behavioral pin — a typo in one (e.g. `poll` → `pool`) would pass
  the suite today. All 31 tags were verified correct in this review,
  so this is a hardening suggestion (a table-driven tag test), not a
  defect in the commit.

### 3. Mutant — killed (detail in Test runs)

Replacing the summary format with the old Debug dump
(`format!("Unhandled update: {upd:?}")`) fails
`unhandled_update_summary_excludes_payload` on its exact-equality
assertion, with the leaked payload visible in the failure output
(`text: "hello"`, `User { id: UserId(200), … first_name: "User" }`,
`Chat { id: ChatId(100), … }`). The mutant was confined to
`dispatcher.rs` and restored byte-identical (sha256 verified; see Test
runs).

### 4. Regression — custom `default_handler` untouched — PASS

The diff changes the custom-handler builder method only in its doc
comment (`dispatcher.rs:77-78`); the method body (`:80-94`), its
signature, and the `Arc<Update>` delivery are unchanged. The only
behavioral change in the file outside the new helper/test is the one
log line in the *default* closure (`:518`). The dispatcher suite
(36/36, Test runs) includes the custom-handler paths
`default_handler_panic_is_tagged_as_default_handler_panic` and
`default_handler_sync_panic_is_tagged_as_default_handler_panic`, both
passing. A user who installs a custom default handler keeps full
control of what (if anything) they log — the opt-in verbose logging
noted in `defects.md` remains a separate API decision, as the commit
message states.

### 5. Builder docs — PASS with one overbroad sentence

- **`default_handler` doc (`dispatcher.rs:75-78`)**: accurate. The
  default really is a bare `log::warn` emitting the id+kind summary
  and nothing else (`:518`); the doc now says exactly that.
- **`worker_error_handler` doc (`dispatcher.rs:104-124`)**: the event
  list now matches the code. Mapping: handler / error-handler /
  default-handler panics contained in a worker →
  `WorkerError::HandlerPanicked` / `ErrorHandlerPanicked` /
  `DefaultHandlerPanicked` (`:1466-1487`, Display `:1540-1554`); abnormal
  worker-task termination → `WorkerTerminated` (`:1518`), with
  shutdown-drain terminations only logged, verified at
  `await_workers_shutdown` (`:1005-1009`, `log::error!` and no policy
  report — the retained doc sentence is correct); undeliverable update
  → `UpdateUndeliverable` (`:1525`, reported `:832-840`); malformed or
  unparsable update dropped before routing → `MalformedUpdate` /
  `ErrorUpdate` (`:1491/:1501`, reported `:723-746`, before routing);
  distribution-function panic → `DistributionPanicked` (`:1510`,
  reported `:764-769`). The "by default `LoggingErrorHandler`"
  sentence is correct (`:522`). This closes the stale-doc note carried
  from the B5-D06 review.
- **Overbroad sentence (`dispatcher.rs:112-113`)**: "Dropped-update
  events carry only the update id and size/field counts, never the
  payload" does not hold as a blanket statement:
  - `DistributionPanicked` carries a panic *message*, not a
    size/field count.
  - `UpdateUndeliverable` carries the full `Box<Update>` by design
    (`:1529`; its own doc at `:1526-1528` says the handler may inspect
    it). Its `Display` is payload-free (id only, `:1574-1579`), but the
    *default* `LoggingErrorHandler` logs the derived `Debug`
    (`error_handlers.rs:230`, `log::error!("{text}: {:?}", error)`;
    `WorkerError` derives `Debug` at `:1461`), so on the undeliverable
    path (original and replacement worker both stop before accepting)
    the full update Debug dump — text, user and chat data — still
    reaches the log under default configuration. This is pre-existing
    and unchanged by this commit; the B5-D06 review already flagged
    "`UpdateUndeliverable` Debug printing the full update is B5-D05
    territory" (`B5D06-fix-review.md:82-87`). The candidate's location
    line likewise pointed at "default logging error handlers …
    (`error_handlers.rs` consumers)" in the plural
    (`candidates.md:721`), i.e. broader than the unhandled path alone.

  Recommendation (follow-up, not a blocker for this commit): scope the
  doc sentence to the malformed/error (and distribution) events, and
  either redact `UpdateUndeliverable` in a manual `Debug` impl /
  log via `Display` for `WorkerError`, or explicitly track the
  undeliverable-Debug leak as the B5-D05 residual. Correspondingly,
  `defects.md`'s B5-D05 parenthetical is correctly scoped to the
  default unhandled-update log, but the bare status "fixed (review
  pending)" overclaims closure for every default-logging path until
  that residual is addressed or recorded.

### 6. Minor: example still models the old pattern

`crates/teloxide/examples/dispatching_features.rs:99-101` installs an
explicit custom default handler that logs `Unhandled update: {upd:?}`.
That is user-opted-in handler code, not a library default, so it is
not a leak by default — but shipped examples are copied, and this one
now demonstrates exactly the pattern B5-D05 removes. Cosmetic
follow-up: log the id (and kind) in the example, or note the privacy
trade-off in its comment.

## Test runs

All runs in the shared worktree starting at `204e5dc4` (the reviewed
commit). During the runs a parallel session landed `536b6f99`
(renderer-only) and left an unrelated dirty `teloxide-core` edit; the
reviewer touched neither. `dispatcher.rs` was verified byte-identical
across `204e5dc4`, current `HEAD`, and the worktree — sha256
`adccaa59d49961ae02597ab8686c716a9e4aa8a5b1f054211896a6f152b60151`
(`git show HEAD:… | sha256sum` equals the worktree hash; empty diff).
`TMPDIR=$PWD/target/tmp` for all cargo invocations.

- `cargo test -p teloxide --lib dispatching::dispatcher` — **PASS**,
  36 passed / 0 failed (matches the commit message), including
  `unhandled_update_summary_excludes_payload` and both custom
  default-handler panic tests.
- Mutant: replaced `format!("Unhandled update {} ({kind})", upd.id.0)`
  with `format!("Unhandled update: {upd:?}")` (single line in
  `dispatcher.rs`), then
  `cargo test -p teloxide --lib dispatching::dispatcher::tests::unhandled_update_summary_excludes_payload`
  — **FAIL as required** (0 passed / 1 failed): assertion
  `left == right` at `dispatcher.rs:2155`, left being the full
  `Update { … text: "hello" … User … }` Debug dump, right
  `"Unhandled update 9 (message)"`. Restored the exact original line;
  sha256 `adccaa59…60151` matches the pre-mutant hash exactly and
  `git diff` on the file is empty.
- `cargo clippy -p teloxide --lib --all-features -- -D warnings` —
  **PASS** (finished clean, no warnings).
- Re-run after mutant restore:
  `cargo test -p teloxide --lib dispatching::dispatcher` — **PASS**,
  36 passed / 0 failed; `dispatcher.rs` sha256 unchanged
  (`adccaa59…60151`).

Final verdict: accept-with-notes.
