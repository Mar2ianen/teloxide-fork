# B5-D02 fix review — commit 2b078120

## Verdict

reject

The core mechanism works for the pinned scenario: the shared receiver
lets a successor inherit a dead worker's channel and drain buffered
updates in FIFO order, and the fresh-channel mutant is killed by
exactly that pin. But the fix introduces a new unbounded hang in the
same scenario family it targets: a send that is already pending on a
full channel when the worker dies never completes, because death is
only checked *before* the send and the dispatcher's shared receiver
keeps the channel open forever. The dispatch loop itself wedges — no
respawn, no shutdown observation, no cleanup can run. That is a
blocker-level regression versus the pre-fix behavior (where the
worker's death closed the channel and the pending send errored into
the respawn+retry path). Details in Finding 2; `defects.md` marking
B5-D02 "fixed (review pending)" is premature until the pending-send
path races worker termination.

## Findings

### 1. Pin discriminates; mutant killed (pass, with coverage limits)

`dead_worker_buffered_updates_survive_respawn` (`dispatcher.rs:2300-2343`)
genuinely exercises the mechanism: u1 is recorded, then blocks forever
inside the handler; u2/u3 are accepted into the channel (default
capacity 64, `:519`); the worker handle is aborted and the test waits
for `is_finished()`; u4 then takes the pre-send finished path
(`:906-925`), the successor inherits `(tx, rx)` via `respawn_worker`
(`:974-995`), drains u2/u3 ahead of the retried u4, and exactly one
`WorkerTerminated { Cancelled }` is reported. (u1 itself is lost as
in-flight work at abort — recording happened before the block — which
matches the pre-existing cancellation semantics, not this fix.)

Reviewer mutant — `respawn_worker` passes a fresh channel (`None`
instead of `Some((tx, rx))`, both keyed and default arms): the pin
fails (`wait_until` on 4 seen updates never satisfied; u2/u3 dropped
with the old receiver) and it is the *only* failure in the dispatching
suite (58 passed / 1 failed / 1 ignored). File restored byte-identical
(sha256 below). The commit message's mutant claim is confirmed.

Coverage limits of the pin: it covers only the keyed sequential worker
and only death that is already settled (`is_finished() == true`)
*before* the next dispatch begins. It does not cover death during a
pending send (Finding 2) or the default worker (Finding 3).

### 2. BLOCKER: pending send on a full channel deadlocks forever when the worker dies

`try_dispatch_update` (`:874-944`) checks `handle.is_finished()` once,
synchronously, before sending (`:906-909`), then awaits
`tx.send(item).await` (`:927`) with no race against worker termination
and no timeout. With the receiver shared into the dispatcher-held
`Worker` (`:491-497`), a dead worker no longer closes the channel —
that is the point of the fix — so a pending send can exit only when
the channel drains or when *all* receivers are dropped. Neither can
happen:

- The only other receiver clone was in the dead task; the surviving
  `Arc<Mutex<Receiver>>` sits in `self.workers`/`self.default_worker`,
  owned by the very dispatcher future that is blocked in the send.
  Tokio wakes a pending send on capacity or on receiver closure;
  receiver closure requires dropping that map entry.
- Dropping the map entry / spawning the successor requires the
  dispatch loop to regain `&mut self`. But `start_listening` calls
  `process_update` serially inline (`:672`, `:689`), so the loop is
  itself the blocked future. `remove_inactive_workers_if_needed`
  (`:657`, `:673`) and the shutdown-token observation (`:663-684`)
  are in the same loop and never run again.
- Nobody else can wake the send: no successor exists until the send
  resolves, the sender side is irrelevant, and the mutex is never
  locked by the dispatcher (only by worker tasks). The send-error
  fallback at `:929-942` does not save this — in production it is
  unreachable while the map holds `rx` (it now fires only for the
  test factory's dummy-receiver simulation, Finding 5/test factory).
- The only exit is cancelling the entire dispatch future, which
  drops the dispatcher, the item, and any held `update-queue-limit`
  permits with it — i.e. the wedge is indistinguishable from a hang
  for any graceful path, including shutdown.

Pre-fix contrast: the receiver was owned solely by the worker task,
so task death closed the channel, the pending send returned
`SendError`, and the existing path respawned and retried. The fix
trades silent loss for a hang in precisely the death scenario B5-D02
is about. Trigger conditions are narrower than the pin's (channel
must be full — default capacity 64 — and the task must die from
abort/panic outside the per-update panic containment, e.g. external
abort or runtime teardown, while a handler is blocked), but the
failure mode is unbounded and self-wedging, hence blocker rather
than note.

Reproduced empirically on the clean commit (reviewer's test, inserted
only in the isolated review worktree): `worker_queue_size(1)`, u1
blocks the worker, u2 fills the channel, `process_update(u3)` is
spawned and goes pending on the full channel, worker aborted — the
5s timeout elapses (`pending send must resolve after worker death:
Elapsed(())`), test fails. This is the exact scenario, not a
theoretical interleaving.

Fix direction (author's call): race the send against worker
termination (e.g. a biased `select!` of `send` vs. the handle's
completion), and on termination transfer `(tx, rx)` to a successor
and return/retry the item exactly like the finished path, preserving
the existing cancellation-safety property that a cancelled pending
send retains the registered worker (`cancelled_full_send_retains_...`
tests). The borrow of the handle inside the map during the race needs
care.

Related residual, same root cause (non-blocking on its own): death
detection is purely lazy — it only happens at the next dispatch for
the same key (default worker: next unkeyed update). If a worker dies
after a successful buffered send and the key then goes quiet, the
buffered items (and their permits) and the `WorkerTerminated` report
wait indefinitely for that next dispatch; at shutdown they are
dropped unprocessed (Finding 4). Survival is therefore conditional on
later traffic for the key. That is still strictly better than the
pre-fix unconditional loss, but the commit's unconditional "buffered
updates survive" should be read with this caveat; a termination
watcher would be needed to close it fully.

### 3. Default worker unfold+lock — correct (pass, coverage note)

`spawn_default_worker` (`:1309-1347`): the `unfold` closure takes the
mutex inside a block scope (`:1310-1313`) and drops the guard before
the item is yielded to `for_each_concurrent(None, ...)` (`:1316`), so
the guard is never held across handler processing. Only one `recv`
is outstanding at a time (unfold is sequential), and the next pull can
lock and `recv` while previously spawned handler futures run —
concurrent-by-design behavior is preserved. Removing `ReceiverStream`
changes nothing observable: `recv` drains buffered items before
returning `None` once all senders are dropped, the unfold stream
then ends, and `for_each_concurrent` completes after in-flight
futures. Shutdown drops the map's senders (`:1071-1077`), which ends
the stream (Finding 4).

Note: there is no dedicated default-worker respawn/buffered pin — the
new pin is keyed-only. The `keyed == false` arm of `respawn_worker`
is symmetric (`:993`) and existing default-worker tests pass, so this
is a coverage note, not a correctness finding.

### 4. Shutdown / idle-cleanup paths — no hang (pass)

- `remove_inactive_workers` (`:1026-1067`): the partial destructure
  `Worker { tx, handle, .. }` drops the shared `rx` clone and
  `drop(tx)` closes the send side; the empty-and-waiting filter
  (`tx.capacity() == queue_size && is_waiting`) means a removed worker
  is blocked in `recv`, wakes with `None`, and is joined. The updated
  tests (`idle_cleanup_closes_every_channel_before_awaiting_any_worker`,
  `cancelling_idle_cleanup_aborts_all_removed_workers`, the latter now
  asserting `is_closed()` through the shared lock) pass. Sender clones
  held by in-flight `try_dispatch_update` calls cannot exist here:
  cleanup runs from the same `&mut` loop between updates.
- `await_workers_shutdown` (`:1071-1091`): draining the map drops both
  `tx` and the map's `rx` clone for every worker, then awaits the
  handles. Live workers drain buffered items then see `None` and exit;
  an already-dead worker's handle is ready immediately, so the drain
  does not hang on the shared receiver (`shutdown_with_dead_worker_does_not_panic`
  passes). Caveat, per Finding 2's residual: buffered items of an
  already-dead worker are discarded unprocessed at shutdown, with only
  the log line for the abnormal termination (the documented shutdown
  exception). And in the Finding 2 deadlock configuration shutdown is
  never reached at all, since the loop is wedged inside
  `process_update` before `await_workers_shutdown` (`:695`).

### 5. Test factory, send-error fallback, and Emscripten (pass by reading)

- Test factory (`:2722-2733`): the real receiver is dropped so `tx`
  is a genuinely closed channel; the `Worker.rx` field holds a dummy
  receiver (its `_dummy_tx` drops at factory return). Both detection
  branches converge for the factory tests: finished-handle path spawns
  a fresh factory worker via `respawn_worker`'s test branch and
  returns `Err`, and the caller's retry then fails on the closed
  channel (or again on the finished check), yielding
  `UpdateUndeliverable` as those tests expect. No masking found; the
  factory's doc comment describes this honestly.
- Send-error fallback (`:929-942`) is preserved verbatim and remains
  the operative path for closed-channel (factory) workers. In
  production it is now effectively unreachable while the worker stays
  registered (Finding 2) — harmless, but it must not be cited as
  mitigating the pending-send hang.
- Emscripten `WorkerHandle::is_finished` (`:1162-1166`):
  `self.0.as_ref().is_some_and(|h| h.is_finished())`. While the handle
  sits in the worker map its slot is `Some` (release only happens on
  poll-to-completion or `Drop`, both after leaving the map), so
  finished detection works; after release it returns `false` but the
  handle is no longer consulted. Native/workerd use the
  `JoinHandle` alias whose inherent `is_finished` exists.
- Send bounds by reading: `spawn_task` requires `Send` on all targets
  (`:1208`); the Emscripten branch's `spawn_local` is weaker, so the
  native constraint dominates. Both worker futures now capture
  `Arc<Mutex<Receiver<UpdateWithPermit>>>` instead of a bare
  `Receiver` — the same `Send` obligation as before (the guard held
  across `recv().await` is `Send` iff the receiver is), and the
  native `tokio::spawn` builds in the test/clippy runs below prove
  `Send` for the identical generic code. No new `!Send` capture means
  the Emscripten branch introduces no bound regression. Emscripten
  target itself NOT RUN locally (compile-by-reading only, as tasked);
  CI workerd remains the runtime evidence.

## Test runs

All runs at exact commit `2b078120909f594c2738f6bccab053792e49a815`
in a detached isolated worktree (the shared worktree carried unrelated
concurrent uncommitted changes, left untouched), with
`TMPDIR=$PWD/target/tmp`. Clean `dispatcher.rs` sha256:
`084f8d8da2085455c7439983bb82481941a482197207aa9394a838ce2f409c29`.

- `cargo test -p teloxide --lib dispatching` — **PASS** on the clean
  commit: 59 passed / 0 failed / 1 ignored.
- Mutant (fresh-channel respawn, `None` for both workers; script in
  `target/tmp`, read-before-write with sha256 logged):
  `cargo test -p teloxide --lib dispatching` — **FAIL as required**:
  58 passed / 1 failed, the sole failure being
  `dead_worker_buffered_updates_survive_respawn`
  ("the condition was not satisfied in time"). Restored from backup;
  sha256 back to `084f8d8d…` exactly, verified before the clean run.
- Reviewer reproducer for Finding 2 (pending send on full channel,
  queue size 1, abort while `process_update(u3)` is pending; inserted
  only in the isolated worktree, then removed):
  `cargo test -p teloxide --lib dead_worker_unblocks_pending_send_on_full_channel`
  — **FAIL (deadlock confirmed)**: 5s timeout elapsed waiting for the
  pending send to resolve after worker death. File restored to the
  clean sha256 afterwards.
- `cargo clippy -p teloxide --all-targets --all-features -- -D warnings`
  — **PASS** (clean, no warnings).
- Emscripten target compile/runtime — **NOT RUN** (reading only,
  Finding 5); WASM runtime remains CI workerd evidence.
