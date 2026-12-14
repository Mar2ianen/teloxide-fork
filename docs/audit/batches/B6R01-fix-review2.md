# B6R-01 fix re-review 2 — two-phase gate for the M2 drop test (`888a8f1c`)

Scope: independent re-review of commit `888a8f1c` ("test(polling):
two-phase gate for M2 drop-after-buffering test") at HEAD `888a8f1c`
(worktree `teloxide-audit-wt`, branch `docs/architecture-audit-ru-en`),
against the prior narrow objection: the gate test must drop the first
stream **after** the batch was buffered but before its first item was
yielded — otherwise the premature-ack mutant (M2) is not exercised.
`888a8f1c` changes only `crates/teloxide/tests/polling_prefetch_offset.rs`
(plus an unrelated B7-F8 review doc); production code from `667a076d`
is untouched by it. All instrumentation/mutants below were temporary,
restored byte-identical (sha256 of `polling.rs`
`808ade170a87fe6fd80ea4d6bb4f6d3b0a866ccc394090f0c1e8c187a9a19146`
before and after; `git diff` on the file empty).

## Verdict

**reject (narrowly, test-only)** — the two-phase gate does **not**
deterministically drop after buffering. With temporary instrumentation
in the buffer branch, the buffering branch executed on the first
stream before the drop in only **8 of 19** runs; in **11 of 19** runs
the recreated stream's request was created before any buffering
occurred, i.e. the first stream was dropped while the response was
still in flight — the same failure mode as the previous
Pending-counting gate. Correspondingly, the M2 premature-ack mutant
was detected in only 1 of 3 runs. On correct code the test passes in
both modes, so the failure is silent loss of coverage, not a flaky
failure.

The production fix from `667a076d` (return `Pending` after buffering,
`polling.rs:577-578`) is not impugned by this: M1 (removing that
return) is still caught by both the deterministic and the randomized
tests (see Mutants), and every instrumented buffering event showed
`watermark_before=0` (no premature ack in shipped code). What is
rejected is the commit's claim — in its message and in the test
docstring (`polling_prefetch_offset.rs:313-318`) — that the drop point
is deterministic and that M2 is reliably detected.

Root cause: phase 2 breaks on the first `Poll::Pending` whose
`written_before` sample was `true` (`polling_prefetch_offset.rs:436-451`),
conflating that Pending with the buffering Pending at
`polling.rs:577-578`. But `body_written` is a *server-side* flag, set
by the blocking server thread after `write!`/`flush`. The hyper/
reqwest send future can return a transport-level `Pending` on the
first manual poll after the bytes landed and only complete — i.e.
reach the buffer branch — on a subsequent poll. In 11/19 runs the
break-triggering poll returned `Pending` without executing the buffer
branch (deducible from the request-creation ordering below). The
headers/body separation soundly eliminates server-side ambiguity for
polls before the release, but it does not synchronize on *client-side*
future completion, which lags the server write by one manual poll in
roughly half of runs. A deterministic gate needs a client-side
completion signal (e.g. a scripted `Requester` future whose `Ready`
the test controls exactly, instead of real hyper over TCP), not a
second server-side flag.

## Instrumentation evidence

Method: temporary `eprintln!("[INSTR-BUFFER] …")` in the buffer
branch (`polling.rs`, `else` arm assigning `*this.buffer`), printing
buffered length and `last_issued_offset` before assignment; a second
round added `eprintln!("[INSTR-REQ] …")` at request creation
(`polling.rs` request dispatch) to order buffering against the second
stream's first request. Single-test runs with `--exact --nocapture`.
Per test run each stream can buffer at most once (one successful
`Ok` batch each; the graceful exchange returns `None`), and the
recreated stream must buffer exactly once to deliver `[10, 11]`
(asserted by the test). Therefore a single `[INSTR-BUFFER]` event in a
passing run proves the first stream was dropped *before* buffering.

- Buffer-branch only, 13 runs: event counts
  `[1, 2, 2, 1, 1, 2, 1, 2, 2, 1, 1, 1, 1]` — 2 events (buffering on
  first stream) in 5 runs, 1 event (pre-buffering drop) in 8 runs.
  All runs passed; every event showed `buffered_len=2
  watermark_before=0`.
- Request-marker round, 6 runs — correct ordering (run 2):
  `REQ offset=0 → BUFFER → REQ offset=0 → BUFFER → REQ offset=12`.
  Pre-buffering drop (runs 1, 3, 5), e.g. run 1:
  `REQ offset=0 → REQ offset=0 → BUFFER → REQ offset=12` — the second
  request is created (inside the recreated stream's first poll, after
  `drop(stream)` at `polling_prefetch_offset.rs:457`) before the only
  buffering event, which therefore belongs to the second stream.
- Combined: buffering on the first stream before the drop in
  **8/19** runs; drop before buffering in **11/19**. No
  yield-before-drop panic (`polling_prefetch_offset.rs:440`) was
  observed in any instrumented run — the observed failure mode is
  exclusively the premature break above.

## Mutants

Both mutants were applied locally to `polling.rs` only, run, and
restored (sha256 verified after each).

- **M2 (premature ack at buffer time)** — inserted
  `last_issued_offset = updates.last().id.as_offset()` in the buffer
  branch before `*this.buffer = updates.into_iter()`. Drop test run
  3×: **FAIL once, PASS twice (mutant survived)**. The failing run
  showed the expected signature — server assert at
  `polling_prefetch_offset.rs:366`: `request 2: left Number(12) right
  Number(0)` (client then unwraps `IncompleteMessage` at `:464`).
  Detection is thus intermittent at the same ≈40% rate as the
  correct-ordering instrumentation runs, confirming the commit
  message's "M2 mutant verified detected" holds only sometimes.
- **M1 (fallthrough after buffering)** — removed
  `cx.waker().wake_by_ref(); return Poll::Pending;` after buffering
  (the `667a076d` fix). Whole `polling_prefetch_offset` file (3 tests):
  deterministic test **FAILED** — `request 2: left Number(0) right
  Number(12)` at `polling_prefetch_offset.rs:39`; randomized test
  **FAILED** — `offset 0 repeated after delivering 3 updates` at
  `polling_prefetch_offset.rs:294` (seen sequence begins
  `[(0, 3, false), (0, 0, false), (104, 2, false), …]`); drop test
  **passed**, as expected for its scope — under M1 the buffering poll
  creates the prefetch future and returns `Pending`, and the test
  breaks and cancels it before it is ever polled/on the wire, so
  M1 detection rests on the deterministic + randomized tests, both
  of which fail. The `667a076d` production fix remains genuinely
  guarded.

## Test runs

Clean tree at `888a8f1c` (instrumentation/mutants restored),
`TMPDIR=$PWD/target/tmp`:

1. `cargo test -p teloxide --test polling_prefetch_offset` ×3:
   **PASS 3/3** each run (0.02–0.03 s). Per the instrumentation
   evidence, a pass is consistent with both correct drop-after-
   buffering and silent pre-buffering drop, so these repeats evidence
   absence of flaky *failures* on correct code, not gate determinism.
2. `cargo test -p teloxide --test polling_generations`:
   **PASS 10/10**.
3. `cargo clippy -p teloxide --test polling_prefetch_offset
   --test polling_generations -- -D warnings`: **PASS**.
4. `cargo fmt -p teloxide -- --check`: **PASS** (extra check).

Not run: full workspace suite (commit touches one test file; the
targeted clippy in (3) covers the lib plus both polling test
targets). Post-review `git status`: no modifications to tracked
files; the only untracked entry besides this report is
`scripts/audit_inventory.py`, which was already present before this
review and was not touched.
