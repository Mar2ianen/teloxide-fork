# CIBLOCK fix re-review 2 — commits 52926f57 + 45b58ea3 (base 2b078120)

## Verdict

accept-with-notes

The B5-D02 blocker from the previous review is closed: a pending
send on a full channel now races worker termination, the
full-channel reproducer passes, and removing the termination arm
restores the exact timeout failure (mutant below). The scheduler
H1 fix is correct on its pinned path: the lane owner's backlink
survives head grant + equal-until re-block, both branches-off
mutant fails the pin, and the 129 pre-existing scheduler tests
stay green (130 total with the pin). Two notes: (1) the pin proves
the two scheduler branches only as a disjunction — each branch
alone passes it; (2) a narrow residual of H1 remains when the
grant transfer targets a stale (cancelled) lane-pending entry and
the next live successor is cancelled before it re-blocks — bounded
by reservation expiry, reproduced by a temporary probe, with a
one-line follow-up direction. Neither note blocks acceptance.

## Findings

### 1. Dispatcher deadlock fixed (52926f57) — reproducer + mutant pass

`dead_worker_unblocks_pending_send_on_full_channel`
(`dispatcher.rs:2438-2497`) exercises exactly the B5-D02 Finding 2
configuration: `worker_queue_size(1)`, u1 blocks the sequential
worker, u2 fills the channel, `process_update(u3)` is spawned and
goes pending inside `try_dispatch_update`'s select, the worker is
aborted via the captured `AbortHandle`, and the spawned dispatch
must resolve within 5 s, after which the successor drains the
inherited channel in order 1-2-3 (u1 recorded before blocking).
Reviewer mutant — delete the termination arm of the select
(leaving a plain `tx.reserve()` await; script in `target/tmp`,
read-before-write with sha256 logged): the pin fails with
`pending send must resolve after worker death: Elapsed(())`
after 5.01 s, i.e. the identical pre-fix hang. File restored
byte-identical (sha256 in Test runs). The commit's claim
("timed out pre-fix") is confirmed independently.

### 2. FinishedGuard / Notify / biased select — correct

- Guard placement: in `spawn_worker` the guard is moved into the
  `async move` task and bound as `_guard` on its first statement
  (`:1316-1319`); in `spawn_default_worker` likewise around the
  whole `for_each_concurrent` future (`:1393-1428`). A named
  `_guard` binding lives to the end of the async block, so `Drop`
  runs on normal completion, on abort (future dropped), and on
  panic unwinding; even an abort before first poll drops the
  captured guard field and sets the flag. Per-update handler
  panics remain contained by `handle_update_catching_panics`, so
  the flag signals task-level death — the only death the race
  needs to observe.
- `wait_worker_finished` (`:519-532`) is the standard
  enable-before-recheck pattern: create `notified()`, `enable()`,
  reload the flag, then await. A `store`+`notify_waiters` landing
  between enable and await wakes the enabled future; one landing
  before enable is caught by the second load; the loop rechecks
  regardless. No lost wakeup. The flag is monotonic (never
  cleared), and `notify_waiters` suffices because the dispatcher
  is the sole waiter (serial `&mut` loop).
- Bias/FIFO: `biased;` polls termination first (`:979-981`). If
  both are ready, termination wins, the `reserve()` future is
  dropped with no permit taken, the item is returned in `Err`,
  a successor inheriting `(tx, rx)` is spawned, and the caller's
  retry (`process_update`, `:859-873`) enqueues the item behind
  the already-buffered updates — FIFO preserved. If `reserve()`
  wins in an earlier poll, the item lands in the inherited
  channel buffer at its correct position and the successor drains
  it in place — FIFO also preserved. Termination is observed via
  cloned `Arc`s (no borrow of the worker in the map), and the
  branch awaits the dead handle before respawning (`:986-988`),
  so the successor never races the dying task for the shared
  receiver lock.

### 3. reserve() cancel-safety + retention — correct

`reserve()` (not `send()`) is raced precisely so the item stays
owned by `try_dispatch_update` when termination wins;
`permit.send(item)` is synchronous with no await between reserve
resolution and send, so no cancellation point can intervene after
the permit is acquired. External cancellation of the dispatch
future during the select drops both sub-futures and the item
(frame-local), but mutates no registry state: removal/respawn
happen only inside branch handlers after the select resolves.
The pre-existing retention pin
`cancelled_full_send_retains_keyed_and_default_workers` (`:1886`,
both keyed and default arms, permit accounting under
`update-queue-limit`) passes in the clean suite run. The
successor cannot get a false finished flag: `FinishedGuard` is
the only writer of the flag, each spawn creates a fresh
`Arc<AtomicBool>(false)`/Notify pair, and destructuring the dead
`Worker` (`:986`, `..` fields) drops only `Arc` clones. The
`reserve()` Err (closed channel) arm is preserved as the
test-factory fallback; with the shared receiver registered in
the map it is unreachable in production, same as before.

### 4. Default worker unfold — correct

`spawn_default_worker` (`:1364-1438` as amended): the unfold
closure locks the shared receiver inside a block scope and drops
the guard before yielding (`:1384-1390`), one outstanding `recv`
at a time; the guard wraps the entire `for_each_concurrent`
future (`:1395-1428`), so stream end (all senders dropped ->
`recv` returns `None`), abort, and panic all set the flag.
Behavior preserved from 2b078120; only the guard wrapper is new.

### 5. Emscripten — correct by reading (not run)

`WorkerHandle::is_finished` is deleted; the emscripten impl now
only carries `release` (`:1236-1243`) plus `Future`/`Drop`. No
production call site consults `is_finished` anymore — detection
is exclusively the flag pre-check (`:953`) and
`wait_worker_finished`. `spawn_local` tasks contain the same
guard-bearing futures, so flag semantics carry over unchanged;
the generic future must still satisfy `spawn_task`'s `Send`
bound, which the native `tokio::spawn` builds in the test/clippy
runs already prove for identical code. Emscripten target NOT RUN
locally (reading only, as tasked); CI workerd remains runtime
evidence.

### 6. Scheduler grant() transfer — correct for live successors; stale-entry residual (note)

Transfer (`scheduler.rs:2171-2179`) fires only inside the lane
branch of `grant()`, only when the granted job carries
`reservation_owner`, and only after `pop_first()` has removed the
granted head, targeting `pending.first()`. Overwrite concern:
the target is a non-head pending job, and by the assignment
sites a non-head can never hold a backlink — blocked-arm
assignment goes to the candidate (the head, `:1811`, `:1846`),
the refund-recompute resolution takes the first *live* pending
job (`:1404-1417`), prior transfers make their target the new
head, fresh enqueues start `None` (`:745`), coalesce replacement
removes the old job via `remove_waiting` (which releases its
hold, `:950-959`) and starts `None`, and a head that stops being
head is granted (removed) or cancelled (removed). The type
itself enforces the "at most one reservation" invariant
(`Option<WindowRef>`, `:103-106`; `release_previous_reservation_if_changed`
doc `:1714-1716`). So the unconditional assignment clobbers only
`None` (or the same window, harmless) in every reachable live
case; even a hypothetically stale backlink would be safe because
`release_reservation` checks the forward owner before releasing
(`:902-906`).

Residual (note, probe-reproduced): `pending.first()` may be a
*stale* entry — a successor cancelled while non-head stays in
the set (lazy accounting, `:965-967`) until a head-push cleans
the front. Transfer then targets a dead job id,
`jobs.get_mut` misses, and the next *live* successor — which
becomes head after the stale entry is cleaned on completion —
never received the backlink. If that successor is cancelled
(or window-changed) before any grant pass re-blocks it, the
Lane hold is not released and strands parked jobs until
reservation expiry — H1's failure mode, in a narrower trigger
(cancelled non-head successor + cancel-before-reblock). The
else-if restore (Finding 7) heals the common sub-case where the
live successor re-blocks first. Temporary probe test (inserted,
run, removed): setup as in the pin plus a third lane job C and
cancelling B while non-head; after A's grant C's
`reservation_owner` was `None`, and cancelling C left the Global
reservation in place (probe final assertion failed as predicted).
Follow-up direction: resolve the transfer target as the first
live pending job, mirroring `:1406-1410` / `:1822-1825`, rather
than raw `pending.first()`. Bounded (expiry) and strictly
narrower than pre-fix H1; not a blocker for this commit.

### 7. Blocked-arm else-if + steal clear — correct, self-clear guarded

Else-if (`:1840-1850`) fires only when the first branch did not
(`until <= reservation.until` and owner present) *and*
`reservation.owner == Some(reference)`: it restores/keeps the
candidate head job's backlink without touching `until` or the
forward owner — exactly the H1 re-block shape, and the
belt-and-braces cover for any missed transfer (including the
stale-entry case on re-block). A candidate cannot point the
backlink at a window it does not forward-own through this arm.

Steal clear (`:1814-1839`): only inside the branch that just
reassigned forward ownership, only when
`previous_owner != reference`. The candidate's own new backlink
is set first (`:1811-1813`); the displaced owner's job is then
resolved (`Job(id)` directly; `Lane` via first live pending) and
cleared only if its backlink still equals this window. The
explicit `job_id != candidate.job` guard (`:1830`) prevents
clearing the just-set backlink if the resolved previous job were
the candidate itself. That case is in fact doubly unreachable —
`previous == Lane(candidate's lane)` or `Job(candidate.job)`
implies `previous == reference` (reference derives from the
candidate job's lane/id, `:2022-2029`), and a non-lane candidate
cannot be a lane's pending head — but the guard makes the
no-self-clear property local and robust. The candidate's
previous *different*-window hold is released earlier by
`release_previous_reservation_if_changed` (`:1800`), so the
single-owner invariant is maintained across steals.

### 8. Scheduler pin + mutants — both-off killed; single-branch coverage note

`lane_owner_backlink_survives_head_grant_and_reblock` (`:7052`)
drives the natural path (grant A at window refill, complete A,
B re-blocks with equal `until`, cancel B, parked D re-owns as
`Job(d)`) and asserts the backlink at the right points. Reviewer
mutants (scripts in `target/tmp`, sha256 logged and restored):
both branches disabled -> pin FAILS
(`left: None, right: Some(Global)` at `:7089`). Each branch
disabled alone -> pin PASSES. So the pin proves the disjunction
(transfer OR restore suffices for the pinned path), not each
branch independently; the branches cover different windows
(transfer: cancel between grant and next block pass; else-if:
any path where transfer missed, healed at block time), but a
future regression removing one branch would not be caught by
this pin. Coverage note only — behavior is correct either way
today. Clean suite: 130 passed (129 pre-existing + pin), none
broken.

## Test runs

All runs at HEAD `a0f3d40ac92ad5b20ec7995572cfda82f5571916`
(commits 52926f57 + 45b58ea3 on base 2b078120) in the shared
worktree, `TMPDIR=$PWD/target/tmp`. Clean sha256:
`dispatcher.rs` `38d085ce249509fcaa7c35422516d248e3051b2519847f5a9e8e9814a5b903aa`;
`scheduler.rs` `50f7c04ed8c1e07a4fcbe95603d5a388e27220f63742d1c549a18228beb2b68e`.
(The worktree carried unrelated concurrent uncommitted
teloxide-storage changes during the review; the two reviewed
files were untouched by them and sha-verified throughout.)

- `cargo test -p teloxide --lib dispatching` — **PASS** (clean,
  re-run after mutant restore): 60 passed / 0 failed / 1 ignored.
- Dispatcher mutant (termination arm removed; mutant sha256
  `d7388d6398ea36ccca04dc2af9437b620956dba44fdfd3a876069bfe1cb73222`):
  `cargo test -p teloxide --lib dead_worker_unblocks_pending_send_on_full_channel`
  — **FAIL as required**: 5 s timeout,
  `pending send must resolve after worker death: Elapsed(())`.
  Restored; sha256 back to `38d085ce…` exactly.
- `cargo test -p teloxide-core --lib outbound::scheduler` —
  **PASS** (clean, re-run after restore): 130 passed / 0 failed /
  2 ignored.
- Scheduler mutants (`lane_owner_backlink_survives_head_grant_and_reblock`):
  both-off (mutant sha256 `ec6c32d4607f9bd87c4f6adbf66acd2da411208a0f707e052868108f1752d0c8`)
  — **FAIL as required** (`None` vs `Some(Global)`); transfer-only-off
  (`52cabad2423098fae5ccfab0fbee1dae295071d2d26a5c54124edef0cacc48e5`)
  — PASS; else-if-only-off
  (`d51c67fffde24b76504e5d436de1f8c3b210665a175e300351ecbe18df08280f`)
  — PASS. Restored after each; sha256 back to `50f7c04e…` exactly.
- Temporary stale-successor probe (Finding 6; inserted, run,
  removed; probe sha256 `9c6ae0aa5b6d9a3eac3d896b7f3813340890dfa27827522686e517c91dd7b337`):
  **FAIL as predicted by reading** — transfer missed the live
  successor (stale target) and cancelling it before re-block did
  not release the hold. Restored to `50f7c04e…`.
- `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings`
  — **PASS**.
- `cargo clippy -p teloxide --all-targets --all-features -- -D warnings`
  — **PASS** (first attempt transiently blocked by the unrelated
  concurrent teloxide-storage WIP in the shared worktree; passed
  once that settled; neither reviewed file was touched by it).
- Emscripten target — **NOT RUN** (reading only, Finding 5).
