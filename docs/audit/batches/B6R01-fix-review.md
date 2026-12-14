# B6R-01 fix review — independent adversarial review

Scope: fix commit `667a076d` (early `Pending` after buffering in
`poll_next`) and reproducer commit `354e84fd`, on top of audit base
`4216c424` (intervening commits are audit-docs only for the touched
files). HEAD reviewed: `667a076d`. Defect: `docs/audit/candidates.md`
B6R-01, protocol: `docs/audit/triage-2026-12-14.md` (P0/A).

## Verdict

**accept-with-notes** — the production fix is correct and complete for
B6R-01 within the Telegram `getUpdates` contract (ascending, unique
update ids). The deterministic regression test is a genuine guard: it
passes with the fix and fails without it (verified by re-running it
against a temporarily reverted fix, then restoring the file
byte-identical). The randomized test, however, is empirically
insensitive to the very defect (M1) it is cited as covering, and its
docstring/invariants overstate what is asserted; the commit message's
claim about `defects.md` recording is not borne out. Neither issue
undermines the shipped code change, so neither blocks acceptance, but
both should be corrected before the randomized test is relied on as
evidence.

Path audit of `poll_next`
(`crates/teloxide/src/update_listeners/polling.rs:505-665`, post-fix)
found no regression on any branch:

- **Invariant after the fix:** the request-creation fallthrough
  (`polling.rs:622-659`, offset read at `:627/:635`, payload frozen by
  `.send()` at `:648-659`) is now reachable only when the buffer was
  empty at poll entry and was not filled during the poll. The only
  buffer fill (`:566`) is followed by `wake_by_ref()` + `Pending`
  (`:577-578`). Every other fallthrough path (stop flag `:526`, eepy
  completion `:616-620`, idle `:622`) has an empty buffer, so a request
  — even with an eagerly dispatching `Requester` — can only be created
  with `offset == last yielded update id + 1`. No stale-offset creation
  remains reachable.
- **Wakeup:** the new `Pending` is preceded by `wake_by_ref()`, the same
  pattern already used at `:663`. A non-empty batch guarantees progress
  on the repoll (buffer yield at `:516-518`); an empty batch repolls
  into request creation in the same extra poll. No lost wakeup, no new
  hang class; manual pollers that ignore the waker see `Pending`
  exactly as they did pre-fix at `:663`.
- **`initial_drop`:** success discards the batch and advances the
  watermark at receipt (`:561-563`, pre-existing, by design for a
  destructive drop); the new `Pending` only defers the follow-up
  request by one poll, with the already-advanced watermark.
  `initial_drop_done` is still persisted before dispatch (`:644-646`),
  API-rejection re-arm (`:581-588`) and ambiguous-outcome non-replay are
  unchanged and covered by `polling_generations` /
  `polling_allowed_updates` (all passing).
- **Stopping / graceful ack:** `Ok(_) if stopping → None` (`:545`) and
  `Err if stopping → force_stop + Err` (`:546-551`) are untouched and
  still precede the `Ok` branch. Stop-during-buffer drains the buffer
  first (buffer branch precedes the flag poll, pre-existing), then the
  flag branch drops `in_flight` and creates the graceful ack
  (`offset = watermark`, `limit=1`, `timeout=0`) in the same poll.
  Post-fix there is no prefetched normal request to drop, and the ack
  offset now reflects every yielded update. Stop during `eepy` backoff
  preempts the sleep via the flag branch and creates the graceful
  request immediately. No graceful-shutdown regression found.
- **`Err` / backoff:** unchanged; returns the error item and arms
  `eepy` (`:609-611`). `eepy` completion falls through to creation with
  an unchanged watermark — correct, since errors advance nothing.
- **Drop between receipt and first yield** (cancellation of the
  `next()` future, or dropping the stream after a manual poll that
  buffered): the watermark has *not* advanced (no ack at buffer time —
  this is exactly what the fix preserves), so a recreated stream
  redelivers the batch. At-least-once, no loss, no ack-ahead. The
  premature-ack mutant (M2) remains a test-sensitivity gap only, not a
  shipped-code window (see Findings).

Refutation attempts that did **not** produce a counterexample within
contract: eager `Requester::send`, stop during prefetch (no prefetch
exists post-fix; an in-flight request dropped on stop was created with
the then-current watermark, so even a server-processed copy acks only
yielded updates), stop during backoff sleep, empty-batch livelock
(each empty cycle still costs a network round-trip; the fix adds one
poll per batch, it does not create a spin), and `allowed_updates`
selection timing (`after_response` still runs at receipt, `:538-542`,
unchanged by the deferral).

## Findings

- **Medium (test evidence) — randomized test does not detect M1.**
  `crates/teloxide/tests/polling_prefetch_offset.rs:168-179` (step
  schedule), `:195` (loop exits at `delivered.len() == total`),
  `:249-256` (offset invariants). Empirically verified: with the fix
  temporarily reverted, this test **passes** while the deterministic
  test fails. Mechanism: the prefetches created after real batches
  (steps 0, 2, 4) are exactly the offset-insensitive fault steps
  (empty `:170`, 429 `:172-175`, dropped connection `:177`), so no
  duplicate can be delivered from them; the prefetch after the final
  batch (step 6 → 7) is never polled because the client loop exits at
  `total` and the post-stop drain discards `in_flight`. The asserted
  invariants cannot catch a stale prefetch either: a prefetched offset
  equals the preceding request's offset, so "never regress"
  (`:250`) holds by equality, and "offset−1 ∈ ids" (`:251-255`) holds
  for any real batch watermark — it never compares the request offset
  against the delivered watermark *at send time*, so the docstring
  claim "no offset ever acknowledges an undelivered update"
  (`:99-101`) is not established. The schedule also never stops
  mid-run (`token.stop()` only at `:228`, after all deliveries),
  contrary to "or stops" (`:98-99`). The test does genuinely exercise
  gaps, one empty batch, a 429, a dropped connection, and
  drop/recreate mid-buffer, and its strictly-increasing delivery
  assertion is sound — but it must not be cited as covering B6R-01
  redelivery. Suggested strengthening: make at least one
  post-real-batch step offset-sensitive (return a batch based on the
  request offset before the final batch), keep polling a few rounds
  after `total` deliveries before stopping, and assert each request
  offset against a client-recorded delivered watermark.
- **Low (docs/process) — commit message overclaims `defects.md`.**
  `667a076d` states the M2 residual is "recorded in
  `docs/audit/defects.md`"; at HEAD, `docs/audit/defects.md:31` still
  reads "open (reproduced, test pinned) … fix pending Lean evidence"
  with no M2/residual text anywhere in the file. The registry row
  needs updating to fixed plus the drop-between-receipt-and-first-yield
  mutant-sensitivity note. Maintainer registry hygiene, not code.
- **Low (residual, pre-existing, out of B6R-01 scope) — watermark
  assignment is not monotonic.**
  `crates/teloxide/src/update_listeners/polling.rs:517` (and `:562`)
  assign `last_issued_offset = upd.id.as_offset()` unconditionally.
  A misbehaving server returning a non-monotonic or duplicate batch
  (e.g. `[10, 11, 10]`) would still regress the watermark and
  redeliver. Telegram's contract (ascending unique ids) excludes
  this, and B6-review Q4 already noted a `max()` guard as cheap
  defence; the fix neither introduces nor worsens it materially.
  Record as follow-up, not a blocker for B6R-01.
- **Low (Lean boundary) — agree with the disposition, with the stated
  caveat.** `subscription.rs` (the only source-linked polling spec
  surface, `crates/teloxide/src/update_listeners/polling/subscription.rs:4,17`)
  is untouched by `667a076d`, and the fix changes neither helper's
  inputs, outputs, nor call timing — so the existing proof boundary
  (`crates/teloxide-core/lean/Spec/PollingSubscription.lean`, whose
  header at `:3-4` explicitly excludes "how the asynchronous stream is
  scheduled") is genuinely unchanged. But that also means the B6R-01
  invariant itself (no request creation while the buffer is
  undelivered) remains unproved in Lean — it was outside the boundary
  before and after. The disposition is accurate as
  boundary-identification plus executable oracle (deterministic test +
  M1 negative control); whether a `poll_next` state-machine spec is
  required is a maintainer decision under the triage protocol, not
  something this fix silently satisfies.
- **Info (performance trade-off, intended).**
  `crates/teloxide/src/update_listeners/polling.rs:577-578` removes
  pipelining: the next request is created only after the consumer polls
  again post-drain, instead of overlapping the drain. Correctness
  requires this (any earlier creation freezes a stale offset), the
  cost is one extra poll per batch and loss of prefetch overlap under
  long-poll; no measurement was made, and none is needed to accept the
  correctness fix, but the trade-off should be understood as
  deliberate.

## Test runs

All runs in the reviewed worktree with
`TMPDIR=$PWD/target/tmp`, at HEAD `667a076d` unless noted.

1. **Requested suite** (`cargo test -p teloxide
   --test polling_prefetch_offset --test polling_generations
   --test polling_allowed_updates --test polling_timeout_location`):
   **PASS 18/18** (5 allowed_updates + 10 generations + 2 prefetch +
   1 timeout_location) on the first run of this review.
2. **Negative control M1** (fix block temporarily removed from
   `polling.rs`, nothing else changed, restored byte-identical
   afterwards — `git diff` on the file is empty):
   deterministic test **FAILED** as required —
   `request 2: left Number(0), right Number(12)`
   (`polling_prefetch_offset.rs:39`, server-side assert) — while the
   randomized test **passed**, proving Finding 1.
3. **Re-run after restoring the fix:** PASS 18/18 again. Note: during
   this review an unrelated parallel edit landed in the same worktree
   (`crates/teloxide-storage/src/v2.rs:77`, uncommitted, not part of
   HEAD) which breaks the default-feature build
   (`deadline_unix_ms` cfg-gated out). The exact command in (1) then
   fails to compile for that unrelated reason; with
   `--features teloxide-storage/sqlite-storage-rustls` (which enables
   the cfg-gated function) the same four suites pass 18/18. This is a
   worktree-collision artifact, not a B6R-01 regression; the clean-tree
   result is run (1).
4. **`cargo fmt -p teloxide -- --check`:** PASS (no diff).
5. **Not run:** full workspace suite, clippy, Lean formal gate
   (boundary unchanged per Findings; no Lean artifacts in the fix
   commit to re-verify). The deterministic test's graceful exchange
   asserts `limit=1` but not `timeout=0`
   (`polling_prefetch_offset.rs:40-42`) — minor script weakness,
   covered for timeout by `polling_generations::Exchange::graceful`.
