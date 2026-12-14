# HUNT-H14 fix review — polling sticky termination (+ H13 select-branch pin)

- Commits under review: `da50b479` ("test(dispatcher): H13 select-branch pin —
  cancellation in termination arm") and `449d4842` ("fix(polling): hunt H14 — sticky
  termination after graceful None").
- Worktree: `/home/chechulin/Projects/teloxide-audit-wt`, HEAD verified `449d4842`
  (`git log --oneline -1`) before review.
- `crates/teloxide/src/dispatching/dispatcher.rs` and
  `crates/teloxide/src/update_listeners/polling.rs` were clean before mutant work
  (sha256 `8c6ba529…40b7` and `8eaafb99…7910`, identical to the `449d4842` blobs)
  and are clean again after restoration (see Test runs).
- Context: `docs/audit/defects.md` HUNT-H13 / HUNT-H14 rows and
  `docs/audit/batches/HUNTH13-fix-review.md` (F5: a no-insert mutant in the select
  termination arm survived the original H13 pin — the gap `da50b479` claims to close).

## Verdict

**accept-with-notes**

`da50b479` deterministically closes the select-arm coverage gap left by H13: the new
pin kills exactly the `mem::forget(successor)` mutant that survived the previous
review. `449d4842` is correct and minimal: the stopping-Ok arm now sets `force_stop`
before returning `None`, these are the only two `Ready(None)` sites in `poll_next`,
and the scripted-TCP repoll pin kills the removed-assignment mutant with the exact
pre-fix symptom (`Some(Err(ConnectionRefused))` after `None`). No production defect
was found in either commit. The note is a pre-existing residual coverage gap in the
reserve-closed arm (unchanged by these commits, production-unreachable), detailed in F5.

## Findings

### F1 (pass). Select-branch pin is deterministic: full channel → flag+notify → termination await → drop

Pin `cancelled_select_termination_await_retains_successor_and_buffer`
(dispatcher.rs lines 2031–2102), test-only change in `da50b479`:

- Setup per flavour (`for keyed in [true, false]`): manual channel of capacity 1
  pre-filled with update 2 (`try_send` succeeds, channel now full); a manual dead
  `Worker` whose handle is `tokio::spawn(pending())` (never completes until aborted),
  `finished_flag=false`, inserted into `workers` (keyed) or `default_worker` (default).
- Poll 1 (`futures::poll!`, synchronous on the current-thread test runtime): the
  finished-flag pre-check is false; inside `tokio::select!` (biased) the termination
  future pends (flag false; `wait_worker_finished` enables its `Notify` registration
  before awaiting, lines 519–532) and `tx.reserve()` pends (channel full, no receiver
  task is running). Overall `Pending` — asserted.
- Cancellation is then driven synchronously, without yielding to the executor:
  `finished_flag.store(true)` + `finished_notify.notify_waiters()`. Because the flag
  is stored before the notify on the same thread, and `wait_worker_finished` re-checks
  the flag after waking, the next poll deterministically takes the termination branch
  (biased order also guarantees it over `reserve()`, which is not ready anyway).
- Poll 2: the select termination arm (lines 989–1008) removes the dead worker,
  respawns the successor inheriting `(tx, rx)`, inserts it into the registry, and only
  then polls `await_worker_termination(handle)` — the handle is the never-completing
  `pending()` task, so this poll returns `Pending` parked exactly at the termination
  await. Dropping the pinned future at block end is therefore cancellation at that
  await, not at some earlier suspension point.
- Assertions, in order: registry still holds a worker for the key / `default_worker`
  (`retained`), then the dead handle (captured before insertion — not the successor)
  is aborted, update 3 is redispatched successfully, and the recording handler drains
  exactly `[UpdateId(2), UpdateId(3)]`. The retained assertion alone would also pass
  for a fresh empty-channel worker; the `[2, 3]` drain is what proves the retained
  successor inherited the buffered channel (a fresh channel would deliver only 3 and
  `wait_until(len == 2)` would panic). Both halves are asserted for keyed and default.
- Stability: the pin passed 10/10 repeat runs in this review (see Test runs). The
  recording handler records synchronously on invocation, so FIFO receive order from
  the inherited channel translates directly to the asserted `[2, 3]` in both flavours.

### F2 (pass). Own mutant — no insert in the select arm only — is now killed

The surviving mutant from the H13 review (F5) was reproduced against the second
successor-insert occurrence in `try_dispatch_update` (the select termination arm,
lines 999–1005): the insert `match` was replaced with
`std::mem::forget(successor)`, leaving the pre-check and reserve-closed inserts
untouched (`git diff` showed a single hunk at lines 997–1002). The file was backed
up under `target/tmp` before mutation.

Result: the pin **FAILED** at "cancellation during select termination await must
retain the successor" (dispatcher.rs:2084 in the mutated file) — mutant killed,
closing the H13-review gap. Note the mutant leaks a live successor task, so the
failure is specifically the registry-retention assertion, as intended. The file was
restored from the `target/tmp` backup, sha256 verified byte-identical to the
`449d4842` blob (`8c6ba529…40b7`), and the pin passes again on the restored code.

### F3 (pass). H14: every `Ready(None)` path in `poll_next` is now sticky

Exhaustive inspection of `PollingStream::poll_next` (polling.rs lines 505–672);
`grep` for `Ready(None)` finds exactly two returns:

1. Line 509–511: the `force_stop` gate at the top — reachable only when `force_stop`
   was already set, so sticky by construction (and checked before the buffer, so a
   repoll can never yield a buffered item after termination either).
2. Line 545–552 (the fix): `Ok(_) if *this.stopping` now sets
   `*this.force_stop = true` **before** `return Ready(None)` — symmetric with the
   stopping-error arm.

The stopping-error arm (lines 553–558) sets `force_stop` and returns `Some(Err(err))`
(first repoll then hits the gate and yields `None` — pre-existing behaviour, unchanged).
All other exits are `Ready(Some(Ok(..)))` from the buffer, `Ready(Some(Err(..)))` for
non-stopping errors, or `Poll::Pending` (Ok non-stopping wakes and returns `Pending`;
the fall-through at lines 622–671 issues the next request and returns `Pending`).
There is no third `None` path. Additionally, the buffer check at the top precedes the
in-flight poll, so the stopping-Ok arm is reachable only with the buffer drained —
discarding the graceful-ack response (`Ok(_)`) loses no buffered update.

### F4 (pass). Repoll pin is wire-real and kills the mutant with the pre-fix symptom

Pin `repoll_after_graceful_none_does_not_reissue_ack_request`
(tests/polling_generations.rs lines 171–200) uses the existing scripted-TCP `Exchange`
harness: exactly two exchanges are scripted — `offset=0 → [10]`, then graceful
`offset=11, limit=1, timeout=0 → []` (the harness asserts offset/limit/timeout on the
wire per request). Flow: first `next()` issues 10; `token.stop()`; second `next()`
completes the graceful acknowledgement exchange and returns `None`; the third
`next()` is wrapped in a 2 s timeout and must be an immediate `Ok(None)`. There is no
third exchange to serve, so any wire attempt is observable.

Own mutant: the `*this.force_stop = true;` line in the stopping-Ok arm (the first of
the two occurrences in the file) was removed, file backed up under `target/tmp`.
Result: the pin **FAILED** with
`re-poll after None must be an immediate sticky None, got Ok(Some(Err(Network(... ConnectError("tcp connect error", 127.0.0.1:39987, Os { code: 111, kind: ConnectionRefused … }))))`
— i.e. the repoll really attempted a third TCP connection and surfaced `Some(Err)`
after `None`, exactly the defect. Restored from backup, sha256 byte-identical to the
`449d4842` blob (`8eaafb99…7910`), pin passes again; post-fix it also passed 10/10
repeat runs. Post-fix the repoll returns at the `force_stop` gate without touching
the network, so the passing direction has no timing dependence (the 2 s timeout is
only a failure-mode bound).

### F5 (note, non-blocking). Reserve-closed arm still has no cancellation pin; scope of both commits is clean

- The third dead-worker arm (reserve-closed, dispatcher.rs lines 1014–1037) has the
  same insert-before-await pattern (verified by inspection) but, as already recorded
  in the H13 review, only completion-path factory coverage. It remains
  production-unreachable (the shared receiver is held by the registered worker, so
  `reserve()` cannot observe `Closed` there). This residual predates both commits
  under review and is not worsened by them; a factory-mode cancellation pin there
  remains an optional follow-up.
- `da50b479` changes only test code inside `#[cfg(test)]` (dispatcher.rs, +73 lines);
  no production lines. `449d4842` changes one production statement plus comment
  (polling.rs), adds the pin, and adds the HUNT-H14 row to `docs/audit/defects.md`
  (status "fixed (review pending)", appropriate until this review is committed by
  the maintainer). No public API, feature, or dependency changes in either commit.
- Both new pins are `cfg`-excluded on emscripten+workers, same as their predecessors;
  that target was not run locally (see Test runs).

## Test runs

All cargo invocations used `TMPDIR=$PWD/target/tmp` in the worktree above,
at HEAD `449d4842` unless a mutant is stated.

| Run | Result |
|---|---|
| Pre-mutant cleanliness: `git log --oneline -1` = `449d4842`; `git diff` on `dispatcher.rs`/`polling.rs` empty; sha256 `8c6ba529…40b7` / `8eaafb99…7910`, identical to HEAD blobs | PASS (clean) |
| Baseline targeted pins (select pin; repoll pin) | PASS — 1 passed each |
| Own mutant, select arm — second insert occurrence replaced by `std::mem::forget(successor)`: select pin | FAIL as expected — panics at retained-successor assertion (mutant killed) |
| Restore dispatcher.rs from `target/tmp` backup; sha256 == HEAD blob (`8c6ba529…40b7`); select pin re-run | PASS |
| Own mutant, polling — `force_stop` assignment removed from stopping-Ok arm: repoll pin | FAIL as expected — `Ok(Some(Err(ConnectionRefused)))` after `None` (mutant killed) |
| Restore polling.rs from `target/tmp` backup; sha256 == HEAD blob (`8eaafb99…7910`); repoll pin re-run | PASS |
| Repeat stability: select pin ×10 and repoll pin ×10 (post-restore) | PASS — 0 failures in 20 runs |
| `cargo test -p teloxide --lib dispatching` (default features) | PASS — 62 passed, 0 failed, 1 ignored, 37 filtered out |
| `cargo test -p teloxide --lib --features update-queue-limit dispatching` | PASS — 73 passed, 0 failed, 1 ignored, 37 filtered out |
| Targeted select pin under `--features update-queue-limit` (explicit) | PASS — 1 passed |
| `cargo test -p teloxide --test polling_generations` | PASS — 11 passed, 0 failed |
| `cargo clippy -p teloxide --all-targets --all-features -- -D warnings` | PASS — exit 0, no warnings |
| Emscripten/WASM runtime | NOT RUN locally (both pins are cfg-excluded there; production arms are the same code paths) |

Final state: no production edits left behind — `git diff` on `dispatcher.rs` and
`polling.rs` is empty, both files are sha256-identical to their `449d4842` blobs,
the mutant backups under `target/tmp` were removed, and the only new file from this
review is this report (uncommitted, per instructions). The pre-existing untracked
`scripts/audit_inventory.py` was not touched.
