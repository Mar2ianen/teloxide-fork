# B6R-01 fix re-review 3 — controlled-Requester M2 guard (`86c55f6c`)

Scope: independent adversarial re-review of commit `86c55f6c`
("test(polling): controlled-Requester M2 guard replaces flaky EOF gate
test") at HEAD `86c55f6c` (worktree `teloxide-audit-wt`), against the
narrow objection of `B6R01-fix-review2.md`: the drop test must drop the
first stream **after** buffering but **before** the first yield,
deterministically, and must detect the premature-ack mutant M2 on every
run. `86c55f6c` changes only
`crates/teloxide/tests/polling_prefetch_offset.rs` (sole file in the
commit; production fix from `667a076d` untouched). The old EOF/two-phase
gate is fully removed (no `body_written`/EOF remnants in the file). All
instrumentation/mutants below were temporary and restored
byte-identical (sha256 of `polling.rs`
`808ade170a87fe6fd80ea4d6bb4f6d3b0a866ccc394090f0c1e8c187a9a19146`
before and after each; `git diff` on the file empty).

## Verdict

**accept-with-notes** — the determinism objection is resolved, both by
construction and empirically. `result_taken` is set synchronously inside
`GatedSend::poll` (`polling_prefetch_offset.rs:351-354`) in the same
call stack in which `poll_next` polls the in-flight future and fills
the buffer (`polling.rs:533-534` → `:566`); the test breaks its loop
and drops the stream immediately after that poll returns
(`polling_prefetch_offset.rs:2355-2368`), before any yield. No other
task can poll the stream or set the flag (the flag is only written in
`GatedSend::poll`), so hyper/reqwest reading ahead on its own tasks —
the failure mode of the previous two reviews — cannot desynchronise
the drop point: an internally completed response still only sets the
flag when the test task polls the gated future, which is the buffering
poll itself. Instrumentation confirms buffering on the first stream in
10/10 runs (vs 8/19 for the rejected EOF gate), the test passes 20/20
on correct code, and M2 fails 3/3 with the expected offset signature.
The notes below (eager-`send()` double, copied-delegation maintenance,
taken-guard wart) do not undermine the determinism or M2 claim.

Determinism argument, branch by branch. Under the test's preconditions
(stop token not stopped before the break, `drop_pending_updates`
defaulting to `false` at `polling.rs:392` and never enabled by the
builder call at `polling_prefetch_offset.rs:2326`, scripted `Ok`
result):

- **buffering ⇒ flag:** the only buffer fill is the `Ok` non-drop arm
  at `polling.rs:566`, reached only after `in_flight.poll` returned
  `Ready` in that same `poll_next` call; `GatedSend` sets
  `result_taken` before returning that `Ready` (`:351-354`). The fill
  is therefore always accompanied by the flag, observed immediately
  after the poll.
- **flag ⇒ buffering:** the flag is set only on the `Ready` path of
  `GatedSend::poll` (`:347-355`); the closed-gate path returns
  `Pending` without touching it (`:343-346`), and a `Pending` inner
  poll propagates `Pending` (`:356`). The `Ready(Ok)` result then
  reaches exactly one of: buffer fill (`polling.rs:564-567`, the test
  case), initial-drop ack (`:556-563` — excluded here, and would fail
  loudly anyway against the scripted second exchange expecting
  offset 0), stopping (`:545` → `Ready(None)`, which the loop panics
  on at `polling_prefetch_offset.rs:2354`), or `Err`
  (`polling.rs:580-612` → `Ready(Some(Err))`, loop panics at
  `:2353`). No path sets the flag, passes the loop, and silently
  drops before buffering; the loop also panics on any premature yield
  (`:2350-2352`).
- **taken-guard cannot hang the test on correct code:** after
  `taken=true` the future returns `Poll::Pending` without waking
  (`:347-349`), but that state is unreachable for a repoll: polling
  clears `in_flight` immediately on `Ready` (`polling.rs:537`) before
  the match, and poll-after-`Ready` is forbidden for the caller
  anyway. On the fixed code the buffering poll returns `Pending` at
  `polling.rs:577-578`, the loop breaks on that same iteration, and
  the stream is dropped at `polling_prefetch_offset.rs:2368` without
  the taken future ever being repolled. Each new request gets a fresh
  `GatedSend{ taken: false }` (`:387-389`), including the recreated
  stream's, so the shared gate's stale `result_taken=true` does not
  affect stream 2 (whose correct path uses `.next().await`, not the
  flag loop). The surrounding 10 s timeout bounds the manual loop
  regardless.

## Evidence

All runs with `TMPDIR=$PWD/target/tmp` at `86c55f6c`.

### Runs (correct code)

1. Controlled test ×20 (`--exact`):
   `controlled_requester_drop_after_buffering_does_not_acknowledge`
   **PASS 20/20** (`pass=20 fail=0`).
2. Instrumentation round (temporary `eprintln!` in the buffer branch
   printing buffered length and watermark before assignment), ×10,
   single-test `--nocapture`: **2 buffer events in 10/10 runs**, both
   with `watermark_before=0`. Per the counting argument of review 2 (one
   successful batch per stream; the graceful exchange returns `None`
   before the buffer arm), exactly two events proves buffering on the
   first stream before the drop **and** on the recreated stream in
   every run — 10/10 vs 8/19 for the rejected gate — and shows no
   premature ack in shipped code. Restored byte-identical afterwards.
3. Whole `polling_prefetch_offset` file (clean tree, after all
   restores): **PASS 3/3**.
4. `cargo clippy -p teloxide --test polling_prefetch_offset -- -D warnings`:
   **exit 0, clean**. `cargo fmt -p teloxide -- --check`: **exit 0**.

### Mutants

- **M2 (premature ack in the buffer branch)** — inserted
  `last_issued_offset = updates.last().id.as_offset()` before
  `*this.buffer = updates.into_iter()` (`polling.rs:566`). Controlled
  test ×3: **FAIL 3/3**, deterministically and fast (~0.01 s), with the
  expected signature each time: server assert at
  `polling_prefetch_offset.rs:2296` — `request 2: left Number(12) right
  Number(0)` — followed by the client `IncompleteMessage` unwrap at
  `:2375` (server thread died on the assert). Detection no longer
  depends on drop timing.
- **M1 (fallthrough after buffering; remove
  `wake_by_ref(); return Poll::Pending;` at `polling.rs:577-578`, i.e.
  revert the `667a076d` fix)** — whole file ×3, plus exact-name reruns:
  deterministic test **FAILED 3/3** (`request 2: left Number(0) right
  Number(12)` at `:39`; stray-offset prefetch), randomized test
  **FAILED 3/3 + 1/1 exact** (`offset 0 repeated after delivering 3
  updates` at `:294`, seen sequence
  `[(0, 3, false), (0, 0, false), (104, 2, false), …]` — identical each
  run, so detection is stable in practice, superseding review 1's
  "randomized passes under M1" observation for the current file).
  Controlled test **passed** under M1, as expected for its scope: the
  buffering poll creates the prefetch `GatedSend` but it is dropped
  unpolled (lazy inner, `polling_prefetch_offset.rs:387-389` wraps
  `Bot`'s lazy `Box::pin` future, `crates/teloxide-core/src/requests/json.rs:45-47,98-100`),
  so nothing reaches the wire and the watermark legitimately stays 0.
  M1 detection rests on the deterministic + randomized tests, both of
  which fail — the `667a076d` fix remains genuinely guarded.

### Delegation (GatedBot)

Mechanically verified against the trait (`Requester`,
`crates/teloxide-core/src/requests/requester.rs:143`): the `impl`
block (`polling_prefetch_offset.rs:400-2261`) declares **206 associated
types** (205 request types + `Err`) and **205 methods**, exactly the
trait's counts; set difference in both directions is empty, no
duplicate methods; all 205 bodies delegate to `self.inner.<same-name>(…)`
in trait order (programmatic order comparison: zero mismatches), and
`get_updates` (`:608-610`) is the sole override, wrapping
`self.inner.get_updates()` in `GatedGetUpdates` while
`type GetUpdates = GatedGetUpdates` (`:402`). Completeness is also
compiler-enforced: any missing associated item would fail the build,
which passes clippy with `-D warnings`.

Post-review `git status`: no modifications to tracked files; the only
untracked entries are the pre-existing `B6R01-fix-review2.md` and
`scripts/audit_inventory.py` (both present before this review, untouched)
plus this report.

## Findings

- **Low (coverage boundary, eager `send()`) — not required for the M2
  claim.** The test instantiates a lazy gated future: `GatedBot`
  delegates to real `Bot`, whose `send()` only constructs a lazy
  `Box::pin` async block (`json.rs:45-47` via `req_future!`,
  `local_macros.rs:46-55`), and the gate wraps `poll`, not `send`.
  A hypothetical eager `Requester` whose `send()` dispatches
  immediately is therefore not literally exercised. Coverage transfers
  by branch equivalence, however: (a) the payload offset is frozen by
  `with_payload_mut` **before** `.send()` is called
  (`polling.rs:652-658`), identical for eager and lazy dispatch, and
  post-fix a request is only created with an empty buffer, so the
  frozen offset is the correct watermark either way; (b) M2's premature
  ack lives in the buffer branch, reached only via an in-flight poll
  returning `Ready(Ok)` — eager completion surfaces at exactly that
  same poll, so the gated-lazy `Ready` exercises the identical
  code/state (buffered batch, mutant watermark=12) regardless of when
  bytes hit the wire; (c) the eager-relevant hazard is M1's stale
  prefetch, caught by the deterministic test, whose detection relies
  on the frozen payload (not on lazy timing — the consumer polls the
  stream through the drain either way). A dedicated eager-spawn double
  would only add wire-timing coverage for the M1+eager combination,
  whose consequence on drop is redelivery of a discarded response
  (offset still 0), not loss — loss requires M2, which is covered.
  Recommend not adding it; record as a known boundary.
- **Low (maintainability) — 205-method copied delegation.** The
  ~1,860-line hand-copied `Requester` impl in a test file has no
  committed generator or "generated" marker; when the Bot API trait
  gains or changes an item, this block must be regenerated by hand.
  Drift is compile-loud (missing associated type/method breaks the
  impl, and the in-order delegation was verified above), so this is a
  burden note, not a correctness risk.
- **Info (test-only future wart) — taken-guard `Pending` without wake.**
  `GatedSend::poll` after `taken` returns `Pending` and never wakes
  (`polling_prefetch_offset.rs:347-349`); as a reusable `Future` that
  would hang any repoll-after-`Ready` caller. In this test it is
  unreachable (polling clears `in_flight` on `Ready`,
  `polling.rs:537`; see Verdict). Relatedly, the closed-gate branch's
  unconditional `wake_by_ref()` (`:343-345`) would spin under
  executor-driven polling; the test manual-polls the closed phase
  exactly 3 times then opens the gate (`:2335-2348`), so neither wart
  can spin or hang the test as written. No production impact.
- **Info (implicit preconditions).** The flag⇔buffering equivalence
  relies on `stopping=false`, `drop_pending_updates=false`, and an
  `Ok` result (see Verdict); the test comment at `:2343-2346` states
  the synchronisation unconditionally. All three are pinned by
  construction (defaults at `polling.rs:392`, token untouched until
  after the drop), and every deviation fails loudly — loop panics at
  `:2350-2354`, or the recreated stream's offset-12 request tripping
  the server assert at `:2296` — rather than silently losing coverage.
  Acceptable as written; noted so a future default change is
  recognised as a test failure, not a mystery flake.
