# B5-D12 fix review — commit 22053825

## Verdict

accept-with-notes

Commit `22053825` fixes the reported misattribution for panics raised
while a phase future is being polled: dispatch, error-handler and
default-handler panics are now contained per phase in `handle_update`
(`dispatcher.rs:1232`, `:1240`, `:1247`) and returned as tagged
`PanicPhase` values, which `handle_update_catching_panics` maps to the
new `WorkerError::ErrorHandlerPanicked` / `DefaultHandlerPanicked`
variants (`:1288-1294`). The pre-existing handler containment test
still passes unchanged, the reviewer's mutant (remapping the
ErrorHandler phase back to `HandlerPanicked`) is killed by the new
test, and the update-queue permit test passes under the feature. One
attribution sub-case remains unfixed (note 1): a default handler that
panics *synchronously during future construction* is still reported
as `HandlerPanicked`. Containment itself is never weakened — that
sub-case lands in the residual outer catch and is still reported
instead of killing the worker — so this is a follow-up, not a blocker.

## Findings

### 1. Per-phase containment — confirmed for poll-time panics; one construction-time asymmetry (note)

- **Handler** (`:1232`): `handler.dispatch(deps)` is
  `dptree::UpdateHandler::dispatch`, an `async fn` (dptree 0.5.1,
  `handler/core.rs:452`), so constructing the future executes no user
  code; the body runs on first poll, inside `catch_unwind`.
- **ErrorHandler** (`:1240`): construction is deliberately inside the
  `async move { eh.handle_error(err).await }` block, so even a
  synchronous prologue panic in a hand-written
  `ErrorHandler::handle_error` impl (the trait returns a `BoxFuture`,
  it is not an async fn) occurs during poll, inside the catch.
  Reviewer probe (scratch test, disposable worktree): a sync-panicking
  `ErrorHandler<String>` impl is correctly tagged
  `ErrorHandlerPanicked`. Confirmed.
- **DefaultHandler** (`:1247`): the call is *not* wrapped that way —
  `(default_handler)(update)` is evaluated as the argument of
  `AssertUnwindSafe(...)`, i.e. before `catch_unwind` exists. The
  builder wrapper (`:87-90`) invokes the user's closure synchronously
  (`Box::pin(handler(upd))`), so a non-async closure/fn that panics in
  its prologue before returning a future escapes `handle_update` into
  the residual outer catch and is misreported as `HandlerPanicked`.
  Reviewer probe proved exactly this:
  `observed: HandlerPanicked { update_id: UpdateId(1), message:
  Some("probe: sync default-handler panic") }`. The committed tests
  only exercise async closures (`async move { panic!(...) }`), hence
  pass. This is not a regression versus the pre-fix single catch
  (same tag, same containment: reported, worker survives), but the
  "per-phase containment" claim in `defects.md` is incomplete for this
  sub-case. One-line remedy, symmetric with the error-handler arm:
  evaluate the invocation inside an `async move` block that owns the
  `Arc` (e.g. `AssertUnwindSafe(async move { (default_handler)(update).await })`).
- **Panic payload with panicking destructor**: accounted for, via the
  pre-existing `panic_message` (`:1347-1360`), now reused by all three
  phases. Unknown payloads are `mem::forget`-ten (`:1356`), never
  dropped, so a panicking payload destructor cannot escape the catch;
  `String`/`&'static str` payloads are extracted without running user
  destructors. Existing
  `panic_payload_with_panicking_destructor_does_not_kill_the_worker`
  (`:2617`) covers the handler phase; the helper is shared, so the
  property carries to the other phases by construction. Boundary
  (pre-existing, unchanged by this commit): a *local* whose destructor
  panics during unwinding of the phase future causes a double panic
  and aborts the process — no `catch_unwind` arrangement can prevent
  that; and a panicking local destructor running when the caught
  phase future is dropped would land in the residual outer catch
  (`HandlerPanicked` attribution, still contained).

### 2. Residual outer catch — scope broader than its comment; documented internally only (note)

The outer catch (`:1277-1285`) still catches everything in
`handle_update` outside the three phase catches and attributes it to
`HandlerPanicked`. In practice that is: dependency clone/insert
(`:1229-1230`), `deps.get()` in the `Continue` arm (`:1246`, safe in
the normal flow because the update was just inserted, but outside the
default-handler catch), and the future-construction prologues of
note 1. It cannot double-report: the phase-tagged path returns
`Ok(Err(..))` and is reported exactly once, the residual path exactly
once.

Documentation: the residual attribution is stated in the code comment
at `:1273-1276` and in the commit message. It is **not** disclosed in
the public doc comment of `WorkerError::HandlerPanicked`
(`:1390-1396`, "A handler panic was contained inside a worker"), and
the comment's parenthetical "(dependency cloning/insertion)"
understates the actual residual set above. Minor doc-precision note;
suggest naming the full residual set where the attribution is
mentioned and acknowledging it on the variant.

### 3. Regression and permit — confirmed

- `handler_panic_is_contained_and_worker_keeps_processing` (`:1823`)
  still passes: three updates, three `HandlerPanicked` reports, same
  worker task id (containment, worker keeps processing).
- Permit (`update-queue-limit`): `_permit` is a parameter of
  `handle_update_catching_panics` (`:1267`), held in that frame across
  the whole phase handling and the reporting await, and dropped on
  return — phase panics now return a plain `Err(..)` value through the
  same path, so release timing is identical to before; a residual
  panic unwinds through the frame and drops it too. The feature-gated
  `update_queue_limit_is_released_on_handler_panic` (`:2422`) passes
  under `--features update-queue-limit` and now exercises the new
  Handler-phase return path. No dedicated permit test exists for the
  two new phases, but they share the identical return path — coverage
  note only.

### 4. Mutant — killed, restored byte-identical

In a detached clean worktree at `22053825` (used instead of the shared
worktree, which a concurrent session was actively editing — see Test
runs): remapped `PanicPhase::ErrorHandler` to
`WorkerError::HandlerPanicked` at the mapping site (`:1290`). The new
test `error_handler_panic_is_tagged_as_error_handler_panic` **failed**
(assertion at `:1886`), as required. The edit was reversed;
`dispatcher.rs` sha256 afterwards
(`9c91afd414607a0a914c230c1ea9e610b88dee0eaad74cb9afb741f8a762cdb4`)
matches the pre-mutant hash and `git status` is clean. The two
sync-prologue probes of note 1 were also run in that disposable
worktree (error-handler probe passed; default-handler probe failed
with the observed `HandlerPanicked` quoted above) and discarded with
it.

### 5. Display and `#[non_exhaustive]` — correct; one commit-message inaccuracy (note)

- Display arms for both new variants (`:1443-1452`) are correctly
  parallel to `HandlerPanicked` (distinct wording, same
  `unknown panic payload` fallback). No test asserts the new Display
  text — trivial-code coverage note.
- `#[non_exhaustive]` on `WorkerError` **pre-existed** this commit
  (present at `22053825^:1353`); the commit message's "enum is
  #[non_exhaustive] so the addition is non-breaking" is accurate about
  the conclusion but implies the attribute was added here — it was
  not in the diff. The safety conclusion still holds: workspace-wide
  grep finds no `WorkerError::` use outside `dispatcher.rs` except the
  re-export in `dispatching.rs:234` — no downstream (or in-workspace)
  exhaustive match exists to break, and external exhaustive matches
  were already impossible before this commit.

## Test runs

All runs at clean `22053825` in a detached worktree
(`TMPDIR=$PWD/target/tmp`, shared `CARGO_TARGET_DIR`), unless noted:

- `cargo test -p teloxide --lib dispatching::dispatcher` — **PASS**,
  31 passed / 0 failed (matches the commit message), including both
  new B5-D12 tests and the unchanged handler-containment regression.
- Mutant (ErrorHandler → `HandlerPanicked`): new test — **FAIL as
  required**; restored, sha256 verified byte-identical (note 4).
- Reviewer scratch probes: sync error-handler panic tagged
  `ErrorHandlerPanicked` — PASS; sync default-handler panic observed
  as `HandlerPanicked` — FAIL (note 1; probe discarded).
- `cargo test -p teloxide --lib --features update-queue-limit
  update_queue_limit_is_released_on_handler_panic` — **PASS**.
- `cargo clippy -p teloxide --lib --all-features -- -D warnings` —
  **PASS** (clean).

Disclosure: a first suite run in the shared worktree showed 33 passed
/ 1 failed, the failure being
`malformed_update_drop_bypasses_error_policy_current` — an
*uncommitted* B5-D06 reproducer from a concurrent session sharing that
worktree. It fails at its fixture assertion (`dispatcher.rs:1931`,
before any dispatcher involvement) and does not exist at clean
`22053825`; it is not attributable to this commit.
