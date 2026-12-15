# HUNT-H15 fix review — stop-aware caller-served axum streams

- Commit under review: `da581da9` ("fix(webhooks): hunt H15 — caller-served axum
  streams terminate on stop").
- Worktree: `/home/chechulin/Projects/teloxide-audit-wt`, HEAD verified
  `da581da9` (`git log --oneline -1`) before review.
- `crates/teloxide/src/update_listeners/webhooks/axum.rs` was clean before mutant
  work (sha256 `6fbccaaf…dfdfa`, identical to the `da581da9` blob) and is clean
  again after restoration (see Test runs). The only other status entry,
  untracked `scripts/audit_inventory.py`, pre-existed and was not touched.
- Context: `docs/audit/defects.md` rows HUNT-H15..H18. H16 (Drop→stop semantics),
  H17 (pre-body auth) and H18 (poison-update 422 policy) are dispositioned in
  `da581da9` as maintainer decisions only — the diff changes no behaviour for
  them (verified: the only production file touched is `axum.rs`, only the stream
  construction/polling described below).

## Verdict

**accept-with-notes**

The fix is correct and minimal for the reported hang: caller-served
(`axum_no_setup` / `axum_to_router`) streams now close the sender on stop, drain
buffered updates, and return `None` with no lost wakeup in any interleaving I
could construct, including the in-flight-handler race. The high-level `axum()`
path still selects the plain stream and its delete-before-EOF ordering is
preserved by construction and still pinned by test (F3, including an empirical
flip mutant). Existing 503 pins are intact (F6). The notes are two real but
narrow contract softenings on the caller-served paths that the commit does not
document or pin: (1) for `axum_to_router` wired with
`with_graceful_shutdown(stop_future)`, stream EOF can now precede completion of
the delete-webhook future, so a caller that exits/aborts the server task as soon
as dispatch returns can lose the delete (F4); (2) dropping the router/server
alone no longer terminates a stop-aware stream, because the stream itself now
retains a `ClosableSender` clone keeping the mpsc sender alive (F5). Neither
affects the canonical Dispatcher path, which always calls `stop()` before
draining (dispatcher.rs:699–708), and neither reintroduces the hang being fixed.
Both are maintainer-facing documentation/contract decisions, not blockers.

## Findings

### F1 (pass). `StopAwareReceiverStream::poll_next` has no lost-wakeup interleaving

Poll logic (`axum.rs:558–585`): fast path if `flag.is_stopped()` → `sender.close()`
+ delegate to inner; otherwise poll inner — `Ready` passes through, and only on
`Pending` is the flag future polled, with `Ready(())` closing and re-polling
inner *in the same* `poll_next`. Case analysis:

- **Stop already set before poll:** fast path closes and delegates; buffered
  items drain one per poll, then `None`.
- **Stop between the `is_stopped()` check and the inner poll, or while the
  inner poll returns `Pending`:** the subsequent `flag.poll(cx)` catches it —
  `StopFlag`'s `Future` impl (stop.rs:115–128) checks `is_stopped()` before
  registering *and again after* registering the waker, returning `Ready` in
  both cases. The close+drain happens in that same poll, so the stop wakeup is
  never deferred to a poll that may never come.
- **Parked (`Pending` returned):** both wakeup sources are registered with the
  same `cx` in that poll — the channel receiver waker (inner `poll_recv`) and
  the flag's `AtomicWaker` (flag poll). Either an incoming update or `stop()`
  wakes the task. Each `StopFlag` clone owns an independent waiter
  (stop.rs:87–90, 99–103), so the stream's clone does not steal the wakeup from
  the handler's clone or the `then(delete)` clone in `axum_to_router_inner`
  (axum.rs:255–263).
- **Stop racing an inner `Ready(Some)`:** the item is delivered (correct —
  it was accepted before the drain), and the *next* poll takes the fast path.
  No buffered item is skipped by a premature `None`.
- **Repolling from a different task:** both registrations replace their stored
  waker with the latest `cx` (channel `rx_waker`; `AtomicWaker::register`),
  matching standard stream semantics.
- **Coop-budget `Pending` from tokio's `poll_recv`** (`ready!(poll_proceed)`):
  tokio guarantees a wakeup arrangement on `Pending` (budget waker), and the
  flag poll in the same call provides a second registration, so this cannot
  strand either.

`close()` idempotence: `ClosableSender::close` (axum.rs:520–522) is
`write().take()` on the shared `Arc<RwLock<Option<Sender>>>` — concurrent or
repeated closes (stream poll, handler post-stop branch, subsequent polls after
termination) serialize on the write lock and subsequent calls take `None`.
Every post-stop poll re-acquires the lock once; trivial next to the handler's
brief read-lock in `get()`.

### F2 (pass). Post-close `Pending` is sound; repolls after `Ready(None)` are safe (de facto fused)

The subtle case is a handler that extracted a raw `mpsc::Sender` clone via
`tx.get()` (axum.rs:375) before the stream's `close()` drops the origin sender.
`ClosableSender` clones share one `origin`, so `close()` drops the *only*
`mpsc::Sender` in the `Option`; the handler's raw clone is then the sole sender
keeping `tx_count > 0`, and the inner poll after close correctly returns
`Pending` (not `None`) after registering `cx` with the channel. When that
handler either sends (waking `cx`) or drops the clone (waking `cx`), the next
poll delivers the raced-in update or returns `None`. The handler body between
`get()` and `try_send` contains no `.await` (synchronous parse + send,
axum.rs:386–423), so the transient clone is bounded by synchronous execution
plus OS preemption; preemption does not break it, because the clone is held in
a local (the `Some(tx)` binding / match scrutinee temporary) across the whole
window. The complementary ordering is also closed: a handler calling `get()`
*after* close sees `None` and returns 503 without sending (axum.rs:375–376),
so nothing can be enqueued after the stream has returned `None`. No accepted
(200) update can be stranded behind EOF.

Repolling after `Ready(None)`: neither `WebhookStream` nor
`StopAwareReceiverStream` implements `FusedStream` (and neither did the plain
`ReceiverStream` in tokio-stream 0.1.19 — it has no `FusedStream` impl), so no
formal fused contract is claimed and `is_terminated()` is unavailable, as
before. De facto repolls are safe: `ReceiverStream::poll_next` delegates to
tokio's `Receiver::poll_recv`, whose closed-slot read does not advance the
receive index (tokio 1.54.1 `list.rs` `pop` advances only on `Value`), so a
closed, drained channel returns `Ready(None)` on every repoll. On the
stop-aware path the `is_stopped()` fast path (sticky atomic, AcqRel swap in
stop.rs:62–65) re-closes (no-op) and re-polls inner, with the same result.
Dispatcher breaks on the first `None` (dispatcher.rs:705–709, 724), so this is
belt-and-braces, not load-bearing.

Unpin projection: `WebhookStream::poll_next` uses `get_mut()`; all fields
(`ReceiverStream`, `StopFlag` = two `Arc`s, `ClosableSender` = `Arc`) are
`Unpin`, so the projection is sound.

### F3 (pass). High-level `axum()` semantics unchanged; shutdown test really distinguishes the ordering

Path audit: `axum()` → `axum_with_queue_capacity` → bind →
`axum_with_listener` → `axum_to_router_inner(bot, options, capacity, false)`
(axum.rs:133–134) → `axum_no_setup_inner(..., false)` → `WebhookStream::Plain`
(axum.rs:446–448). The spawned task still owns
`serve(...).with_graceful_shutdown(stop_flag)` where `stop_flag` is the
`then(delete_webhook)` future (axum.rs:137–143, 255–263). Plain EOF requires
the last real `mpsc::Sender` to drop, which happens only when `serve` returns
and the router state is dropped — i.e. strictly after the delete future has
completed. No shared state with the stop-aware variant leaks into this path
(the stream holds no sender clone in the plain variant).

Thought experiment, then verified empirically (extra mutant, see Test runs):
flipping `axum_with_listener` to `terminate_on_stop = true` makes
`axum_stops_gracefully_without_incoming_requests` FAIL deterministically
(3/3 runs) at the `delete == 1` assertion (left: 0), even though that assertion
sits after the post-EOF API-teardown await. Reason: the test sends `api_stop`
only after observing EOF; with early EOF the delete request is then issued to a
mock API that is already shutting down (or not yet issued when the assert
lands), so the count stays 0. With the plain stream, EOF implies the delete
already reached the still-up mock. So the test does distinguish delete-before-EOF
— partly by assert sequencing and partly by the teardown-order side effect —
and the preservation does not rest on the test alone: the `false` selection is
directly visible at axum.rs:134. (The lifecycle test
`public_axum_registers_and_deletes_on_normal_stop` additionally awaits the
delete request before polling the stream to `None`, but would not by itself
catch an early EOF; the shutdown test is the load-bearing pin.)

Correspondingly, `axum_router_stops_gracefully_without_incoming_requests`
passes both ways because it never polls the update stream — it awaits the
server task directly. That asymmetry is exactly F4.

### F4 (note, non-blocking but real). `axum_to_router` EOF can now precede delete completion

`axum_to_router`/`axum_to_router_with_queue_capacity` now select the stop-aware
stream (axum.rs:231). For a caller following the documented composition —
`axum::serve(router).with_graceful_shutdown(stop_future)` (axum.rs:173–174),
where `stop_future` wraps the delete-webhook call — the ordering guarantee
flips. Pre-fix, stream EOF required the server to return and drop the router,
which required the graceful-shutdown (delete) future to complete: EOF implied
delete-done. Now, on `stop()`, the Dispatcher's drain poll closes the sender
and returns `None` (dispatcher.rs:705–708) potentially *before* the serve task
has even polled the delete future. Consequences by caller pattern:

- Caller awaits the serve `JoinHandle` after dispatch: unaffected — the
  detached serve task still runs delete to completion before the handle
  resolves.
- Caller treats dispatch-return/stream-EOF as process-done and exits, dropping
  the runtime or aborting the serve task (including a `tokio::select!` over
  dispatch vs serve futures): the delete HTTP request can be cancelled
  mid-flight or never issued. Telegram then keeps a stale webhook registration
  until the next `set_webhook` — operationally minor and self-healing on next
  start, but it is a real observable change for that pattern.

No test pins EOF-vs-delete ordering for `axum_to_router` (the shutdown test
above never polls the stream), and the docs for `axum_to_router` do not state
the new ordering. This is the inherent trade-off of the fix — keeping the plain
stream for `axum_to_router` would preserve delete-before-EOF for wired callers
but retain the hang for unwired callers serving the router plainly, who have no
other EOF source. The chosen default (terminate on stop) matches the
Dispatcher contract, which stops the token itself. Recommendation for the
maintainer: document on `axum_to_router` that the stop-future/server handle
must still be awaited for the delete to be guaranteed, rather than relying on
stream EOF. Not a blocker for the hang fix.

### F5 (note, non-blocking). Router-drop alone no longer terminates a stop-aware stream

Because the stop-aware stream retains a `ClosableSender` clone
(axum.rs:440–445), the shared `origin` (and the `mpsc::Sender` inside it) stays
alive while the stream lives, even if the router/server is dropped. Pre-fix,
dropping the router dropped the last sender and produced EOF. Now EOF requires
`stop()` (or dropping the listener/stream). The canonical shutdown path always
stops the token first (Dispatcher) or the consumer holds a stop token, so this
only affects a consumer expecting EOF from server-drop/abort without stopping
— a pattern no in-repo test relies on for these entry points (the lifecycle
tests that exercise server-drop EOF go through the high-level plain path). Same
disposition as F4: worth a doc line, not a revert.

### F6 (pass). Existing 503 pins intact

- `webhook_delivers_unknown_kind_until_listener_stops`
  (webhook_axum_receiver.rs:63–93): post-stop POST reaches the handler's
  flag branch (axum.rs:379–382) → handler closes origin → 503, or, if the
  stream already closed it, `get()` returns `None` → 503. Either way 503. The
  trailing `now_or_never` assertion (`!Some(Some(_))`) accepts both the
  resulting `Some(None)` (stop-aware poll: fast path → close no-op → inner
  `Ready(None)`) and a `Pending` represented as outer `None`; both are correct
  here, and no update can sneak in because `get()` after close yields `None`.
- `webhook_returns_503_when_receiver_is_closed`
  (webhook_axum_receiver.rs:29–60): dropping the listener drops the stream and
  its `ClosableSender` clone but *not* the shared origin — the router state's
  clone still holds `Some(Sender)`, and the receiver is gone, so the handler
  reaches `try_send` on a closed receiver → `Closed` → 503 (axum.rs:419–422).
  Verified by test pass; the new stream-held clone does not change this because
  `ClosableSender::clone` shares the `Arc` rather than the `Sender` itself
  (axum.rs:505–509).

### F7 (pass). Scope hygiene

One production file, additive enum + poll impl, no public signature changes
(return types remain `impl UpdateListener`/`impl Future`; the stream type is
behind `StatefulListener` opacity), no dependency or feature changes.
`axum_no_setup` docs (axum.rs:320–325) still say the listener "will not produce
new updates" after stop — now it also drains and terminates; the doc is not
wrong, just incomplete (see F4/F5 recommendation).

## Test runs

All cargo invocations used `TMPDIR=$PWD/target/tmp` in the worktree above, at
HEAD `da581da9` unless a mutant is stated. `axum.rs` backup kept under
`target/tmp/review-h15/axum.rs.bak`.

| Run | Result |
|---|---|
| Pre-mutant cleanliness: `git log --oneline -1` = `da581da9`; `git status` on `axum.rs` clean; sha256 `6fbccaaf…dfdfa` == HEAD blob | PASS (clean) |
| Baseline: `cargo test -p teloxide --features webhooks-axum --test webhook_axum_receiver --test webhook_axum_shutdown` | PASS — receiver 3/3 (`webhook_returns_503_when_receiver_is_closed`, `webhook_delivers_unknown_kind_until_listener_stops`, `stream_terminates_on_stop_without_further_requests`), shutdown 2/2 |
| Own mutant (prescribed): removed both `this.sender.close()` calls in the `StopAwareReceiverStream` impl (backup in `target/tmp` first; resulting dead-field warning only): `stream_terminates_on_stop_without_further_requests` | FAIL as expected — panicked at webhook_axum_receiver.rs:145 with timeout `Elapsed(())` on the termination `next()`; notably the buffered-drain assertion (update 6) still passed under the mutant, isolating `close()` as the EOF mechanism (mutant killed) |
| Restore `axum.rs` from backup; sha256 `6fbccaaf…dfdfa` verified == HEAD blob; `git diff` empty; targeted webhook tests re-run | PASS — 3/3 + 2/2 |
| Extra mutant (reviewer's own, for F3): flipped `axum_with_listener` selection `false → true`: `axum_stops_gracefully_without_incoming_requests` ×3 | FAIL as expected 3/3 — `delete == 0` vs expected 1 at webhook_axum_shutdown.rs:156 (mutant killed; proves the pin distinguishes delete-before-EOF) |
| Restore after flip mutant; sha256 verified; webhook tests re-run | PASS — 3/3 + 2/2 |
| `cargo test -p teloxide --lib --all-features` | PASS — 253 passed, 0 failed (dispatching untouched included; webhook lifecycle unit tests green) |
| `cargo clippy -p teloxide --all-targets --all-features -- -D warnings` | PASS — exit 0, no warnings |
| `cargo fmt --all -- --check` (extra) | PASS — exit 0 |

Final state: no production edits left behind — `git diff` on `axum.rs` is empty
and the file is sha256-identical to the `da581da9` blob; both mutants were
restored from the `target/tmp` backup and re-verified by test. The only new
file from this review is this report (uncommitted, per instructions). The
pre-existing untracked `scripts/audit_inventory.py` was not touched.
