# HUNT-H13 fix review — dispatcher dead-worker successor registration

- Commit under review: `a018212f` ("fix(dispatcher): hunt H13 — register successor before termination await")
- Worktree: `/home/chechulin/Projects/teloxide-audit-wt`, HEAD verified `a018212f` before review.
- `crates/teloxide/src/dispatching/dispatcher.rs` was clean before mutant work
  (sha256 `b240b55ed1660524bd540e02fc944f0c0fde51c2e1b317f7d4acaea0e200c62a`, identical to the
  `a018212f` blob) and is clean again after restoration (see Test runs).
- Predecessors checked: B5-D02 `2b078120` (shared receiver) and deadlock fix `52926f57`
  (select/reserve). Defect context: `docs/audit/defects.md` HUNT-H13 row.

## Verdict

**accept-with-notes**

The production change is correct in all three dead-worker arms: the successor inheriting the
channel is respawned and registered before the termination await, and termination classification
is still awaited before the `Err` return. No production defect was found. The notes are
regression-coverage gaps (a demonstrated surviving mutant in the select arm) and one theoretical
multithread teardown-overlap window inherent to early successor startup; neither blocks the fix.

## Findings

### F1 (pass). All three arms register the successor before the termination await; classification still gates the Err return

In `try_dispatch_update` (dispatcher.rs):

- Finished-flag pre-check arm (lines 953–975): worker removed, `respawn_worker(tx, rx, …)`,
  inserted into `workers`/`default_worker`, **then** `await_worker_termination(handle).await`,
  then `return Err(Box::new((item, termination)))`.
- Select termination-win arm (lines 989–1007): identical order — respawn + insert, then
  termination await, then `Err((item, termination))`.
- Reserve-closed arm (lines 1014–1036): identical order — destructure, respawn + insert, then
  termination await, then `Err((item, termination))`.

`await_worker_termination` still classifies the JoinHandle result
(`Finished`/`Panicked`/`Cancelled`) before any `Err` leaves the function, so the caller
(`dispatch_update`, lines 859–899) still reports `WorkerTerminated` with the first termination
after a successful retry, and `UpdateUndeliverable` with both terminations after a failed retry.
Cancelling the dispatch future at the termination await now drops only the frame-local
`handle`/`item`; the successor, channel, and registration survive in the dispatcher.
(The in-flight `item` and its termination report are still lost on caller cancellation —
unchanged cancellation semantics, outside H13 scope; strictly less was lost than pre-fix,
where the buffered updates and the registry entry were lost too.)

### F2 (pass). Early successor cannot recv concurrently with the dying task in either worker flavour

- `FinishedGuard::drop` (lines 512–517) sets `finished_flag` and notifies. The guard is bound
  for the whole task lifetime in both spawns: keyed `let _guard = guard;` at the top of the
  task async block (line 1341), default `let _guard = finished_guard;` (line 1418). The flag
  therefore becomes true only while the task future itself is being completed/dropped; a
  dropped future is never polled again, so the dying task never calls `recv` again after the
  flag is observed.
- The shared receiver is `Arc<Mutex<Receiver>>`; `recv` requires the lock in both flavours,
  and the lock guard is scoped to the receive only:
  - keyed: `while let Some(item) = { let mut rx = rx_task.lock().await; rx.recv().await }`
    (lines 1342–1345) — guard dropped before handler processing begins;
  - default: the `unfold` closure takes the same scoped lock around `guard.recv().await`
    (lines 1406–1412) and returns the item before `for_each_concurrent` processing.
- Consequences: if the dying task was processing an item, it held no lock, and the successor
  is the sole receiver. If the dying task was blocked holding the lock in `recv`, the
  successor blocks on `lock().await` until the dying future's drop releases it; it cannot
  recv concurrently. There is no path where two tasks recv from the channel at once or where
  the successor steals an item the dying task is about to process.
- Residual theoretical note (non-blocking): on a multithread runtime, after an abort/panic of
  a processing task, the successor may acquire the (already free) lock and start its first
  handler while the dying future's remaining locals — destructors of the cancelled in-flight
  handler futures — are still being dropped on another thread. The cancelled handler's
  execution has stopped and update invocation order/FIFO are unaffected; only user Drop code
  of the cancelled handler can overlap successor startup. Pre-fix, the successor spawned
  after JoinHandle completion, so teardown fully preceded successor handlers. This window is
  the inherent trade-off of registering the successor before the await and is not a recv or
  ordering race.

### F3 (pass). FIFO order is preserved; the retried current item cannot overtake the buffer

- In every arm the current `item` is **not** enqueued before the `Err` return: the pre-check
  and select arms return it untouched, and the reserve arm returns it because `reserve()`
  failed (no send happened). `dispatch_update` retries `try_dispatch_update(key, item)` only
  after the first `Err` (lines 862–864), i.e. after the successor is registered.
- Buffered updates were sent into the same tokio mpsc channel earlier and sit ahead of any
  retry send. The successor drains the head first; the retry's `reserve()` + `send` enqueues
  at the tail of the same channel. Even if the successor has already received buffered items
  and is processing them when the retry lands, the retried item is queued behind them
  (keyed worker processes sequentially, so completion order is preserved; the default worker
  is concurrent by design, so only recv order is FIFO there — unchanged).
- No overtake scenario exists: dispatch is driven by a single `&mut self` loop (one pending
  `try_dispatch_update` at a time), and the lock in F2 makes the successor the sole receiver.
- Cancellation case: the buffer stays in the retained channel; the next dispatch enqueues
  behind it. The H13 pin asserts exactly `[2, 3]` for this case (F5).

### F4 (pass). Reserve-closed arm: no dead-channel resurrection; factory scenarios unchanged

- Production unreachability confirmed structurally, not just by scout assertion:
  `tx.reserve()` returns `Err(Closed)` only when the receiver has been dropped, but the
  `Receiver` lives inside `Arc<Mutex<Receiver>>` held by the registered `Worker.rx` (plus the
  task's clone). While the worker is registered in the `&mut`-owned registry the receiver
  cannot be dropped, so this arm cannot fire in production.
- The hypothetical resurrection concern does not materialise: passing `rx` to the successor
  means the `Arc` (hence the `Receiver`) was never dropped, contradicting "closed". A truly
  dropped receiver cannot be inside a live `Arc<Mutex<Receiver>>` handed to `respawn_worker`.
- In `cfg(test)` factory mode, `respawn_worker` ignores the inherited `(tx, rx)` pair and
  returns `factory(self.worker_deps())` (lines 1076–1078), so no closed channel is inherited
  there either. Tracing `dead_worker_factory` (lines 2980–2993: real receiver dropped, dummy
  shared receiver, `finished_flag=false`, completed handle): first dispatch hits reserve-closed
  → successor (fresh dead factory worker) registered → `Err(Finished)`; retry hits
  reserve-closed again → another dead successor → `Err(Finished)` →
  `UpdateUndeliverable{Fished, Finished}` reported once. Pre-fix the retry created the dead
  worker via the insert-if-absent at the top of `try_dispatch_update`; the observable outcome
  (two terminations, one undeliverable report, permit release) is identical, and the existing
  factory tests pass (see Test runs). If the dispatch future is cancelled at the termination
  await in the factory case, the retained dead successor simply re-enters the same
  two-`Err` undeliverable path on the next dispatch — no worsening versus pre-fix.

### F5 (pass, with coverage note). The cancellation pin is deterministic and kills the required mutant; select/reserve arms are not cancellation-pinned

Pin `cancelled_termination_await_retains_successor_and_buffer` (lines 1963–2029):

- Determinism: the manual dead worker has `finished_flag=true` and a `pending()` handle.
  One `futures::poll!` runs synchronously through removal + respawn + insert and parks
  exactly at `await_worker_termination` (JoinHandle of a never-completing task is always
  `Pending`), so the single poll deterministically reaches the cancellation point; dropping
  the pinned future then simulates cancellation mid-await. Both keyed and default variants
  run (`for keyed in [true, false]`), buffered update 2 must survive, and the drain order
  `[UpdateId(2), UpdateId(3)]` is asserted after retrying update 3.
- Required mutant (own, this review): replacing the pre-check insert with
  `std::mem::forget(successor)` made the pin FAIL at the retained-successor assertion
  ("cancellation during termination await must retain the successor"). The file was restored
  from a `target/tmp` backup and verified byte-identical by sha256 against the `a018212f`
  blob; the pin passes again on the restored code.
- Coverage note (non-blocking): the pin exercises only the finished-flag pre-check arm.
  A second own mutant — `mem::forget(successor)` in the **select** arm instead of insert —
  **survived** the pin, all `dead_worker*` tests, and the full default lib suite
  (98 passed). The select arm's registration-before-await therefore has no cancellation-drop
  regression pin (completion-path behaviour is unchanged by the mutant because the caller's
  retry inserts a fresh worker at the top of `try_dispatch_update`). The reserve-closed arm
  likewise has only completion-path factory coverage. The production code in all three arms
  is correct by inspection (identical pattern, F1), so this is a test-coverage gap, not a
  defect in the commit. Recommended follow-up: a poll-once-drop pin for the select arm
  (full-channel setup mirroring `dead_worker_unblocks_pending_send_on_full_channel`) and,
  if practical, the factory reserve-closed arm.

### F6 (pass). Updated `update_queue_limit_is_released_on_worker_cancellation` pins B5-D02 semantics; not a tautology

- Pre-B5-D02 (verified in `2b078120^`): the receiver was owned by the worker task, so aborting
  the task dropped the receiver and the queued item with its permit — the old assertion
  `available_permits() == 2` passed for that old reason.
- Post-B5-D02: the receiver is shared (`Worker.rx` in the test's `worker` value retains it),
  so after abort the queued item survives deterministically with its permit held:
  `available_permits() == 1` (running permit released with the dropped in-flight item;
  queued permit preserved with the channel, drainable by a successor). The old `== 2`
  assertion deterministically failed under `--features update-queue-limit` since B5-D02.
- The updated pin asserts abort → 1 permit, then `drop(worker.tx); drop(worker.rx);` → 2
  permits. This is not a tautology: an implementation that dropped the queued item at abort
  (pre-B5-D02 semantics) fails the intermediate assertion, and an implementation that leaked
  the permit (e.g. forgetting the item) fails the final assertion. It encodes both halves of
  the new contract — preservation while the receiver is retained (no loss) and release when
  the channel owners are gone (no leak). The successor-drains-buffered half is separately
  pinned by `dead_worker_buffered_updates_survive_respawn` and the H13 pin.

## Test runs

All cargo invocations used `TMPDIR=$PWD/target/tmp` in the worktree above.

| Run | Result |
|---|---|
| Pre-mutant cleanliness: `git log --oneline -1` = `a018212f`; `git diff` on `dispatcher.rs` empty; sha256 `b240b55e…62a` | PASS (clean) |
| Own mutant, pre-check arm (`mem::forget(successor)`, no insert): `cargo test -p teloxide --lib cancelled_termination_await_retains_successor_and_buffer` | FAIL as expected — pin panics at retained-successor assertion (mutant killed) |
| Restore from `target/tmp` backup; sha256 of restored file == sha256 of `git show a018212f:…dispatcher.rs` (`b240b55e…62a`); pin re-run green | PASS |
| Own mutant, select arm (no insert): pin + `dead_worker*` tests, then full `--lib` | SURVIVED (98 passed) — coverage note F5 |
| `cargo test -p teloxide --lib` (default) | PASS — 98 passed, 0 failed, 1 ignored |
| `cargo test -p teloxide --lib --features update-queue-limit` | PASS — 109 passed, 0 failed, 1 ignored |
| `cargo test -p teloxide --lib --all-features` | PASS — 252 passed, 0 failed, 0 ignored |
| Targeted under `--features update-queue-limit`: H13 pin, updated limit-cancellation test, `dead_worker*` (3), undeliverable-report test | PASS — 7 passed |
| `cargo clippy -p teloxide --all-targets --all-features -- -D warnings` | PASS — exit 0 |
| Emscripten/WASM runtime | NOT RUN locally (pin is cfg-excluded there; production arms are the same code paths) |

Environment caveats, for the record: during this review the worktree also contained unrelated
uncommitted H14 polling work (`polling.rs`, `tests/polling_generations.rs`, H14 row in
`defects.md`) from a concurrent session, plus the pre-existing untracked
`scripts/audit_inventory.py`. None of it was touched. `dispatcher.rs` was byte-identical to
`a018212f` for every non-mutant run (sha256-verified), and the lib test counts match the
commit's claims (109 under `update-queue-limit`, 252 under `--all-features`), so the results
above are representative of the commit under review.

Final state: no production edits left behind — `git diff` on `dispatcher.rs` is empty, the
mutant backup under `target/tmp` was removed, and the only new file from this review is this
report (uncommitted, per instructions).
