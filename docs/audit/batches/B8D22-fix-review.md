# B8-D22/B8-D23 fix review — commit f02fb7cb

## Verdict

accept-with-notes

Commit `f02fb7cb` ("fix(moderation): B8-D22 uniform per-target failure
semantics + B8-D23 reconciliation contract", single file
`crates/teloxide-moderation/src/lib.rs`, +463/−59) correctly generalizes
the restriction executor's per-target continue-and-record precedent to
the revoke and undo executors. All per-target store `?` operators in the
three executors are eliminated; the only remaining `await?` sites are
pre-loop claim/prepare calls whose batch-level `Err` is the intended
contract. The finish-error mapping (Applied → Unrecorded variant,
Rejected/Unknown → classified outcome) is correct and the
succeeded/applied/unknown flags passed to `finish_*` are unchanged by
the `recorded_outcome` refactor. The cancellation characterization test
is deterministic and proves both halves of the stranded-`Processing`
story. A local abort-on-finish-error mutant for revoke is killed by
`revoke_finish_error_records_unrecorded_and_continues` and was restored
byte-for-byte (sha256 verified). No in-workspace consumer exhaustively
matches the three outcome enums, so the new variants break nothing in
this tree; the commit message's "additive-but-breaking" disclosure for
downstream exhaustive matches (crate v0.1.0) is accurate. The notes
below are coverage/precision gaps, not correctness blockers.

## Findings

### 1. Per-target `?` elimination — confirmed complete (no issue)

`grep "await?"` over `crates/teloxide-moderation/src/lib.rs` after the
commit returns exactly three hits, none inside a per-target loop:

- `lib.rs:633` — `execute_warn_batch` (not one of the three executors;
  single whole-batch store call, correctly still `?`).
- `lib.rs:916` — `store.claim_revokes(preparation).await?` in
  `execute_revoke_batch`, before the loop, after the alignment check
  (lines 907–915) and before the claimed-length check (917–919).
- `lib.rs:1092` — `store.prepare_batch(preparations).await?` in
  `execute_restriction_batch`, before the loop, after all alignment
  checks (1061–1091) and before the slot-count check (1093–1095).

`execute_undo_claimed` takes already-claimed input, so it has no
pre-loop store call at all. Inside the loops every store `Result` is
matched: restriction `start_prepared` Err → `NotStarted` + `continue`
(1132–1140), pre-existing `mark_succeeded` Err → `AppliedUnrecorded`
(1148–1158), `mark_failed` Err logged-only with classified outcome
(1159–1181); revoke `start_revoke` Err → `NotStarted` + `continue`
(952–960), `finish_revoke` Err → logged + continue (985–995); undo
`previous_action` Err → `NotStarted` + `continue` (754–762),
`start_undo` Err → `NotStarted` + `continue` (771–779), `finish_undo`
Err → logged + continue (824–837). Claim/prepare/alignment `?`
correctly remain batch errors: a misaligned or failed claim means no
target can be driven safely, and no Telegram effect has fired yet at
that point in any executor.

### 2. `NotStarted` semantics — no effect on any path (confirmed)

In all three executors the `Err` arm pushes `NotStarted` and
`continue`s before the Telegram port call: restriction 1138→1142,
revoke 958→962, undo `previous_action` 760→765 (start) and `start_undo`
777→781 (effect). For undo reapply claims, `previous` is the literal
`None` (749–751) with no store call, so the reapply path is untouched
by lookup failure; only the restore path performs the lookup, and its
failure skips both `start_undo` and the effect. Note (informational):
`NotStarted` guarantees "no effect attempted in this call"; it relies
on the host store's `start_*` error meaning "no committed transition"
for the row-state half of the claim. Even if a host store committed the
transition and then errored, the failure direction is safe — no effect
fires, and the row surfaces as `processing`/`Uncertain` (restriction/
revoke) or is excluded by the undo claim gate, feeding the B8-D23
reconciliation path rather than a blind retry.

### 3. Finish-error mapping and flags — correct, not swapped (confirmed)

Revoke (963–996): `applied/unknown` = Applied→(true,false),
Rejected→(false,false), Unknown→(false,true), passed unchanged to
`finish_revoke` (978–979); on finish Err, Applied →
`RevokedUnrecorded`, everything else keeps the precomputed
`recorded_outcome` (`Rejected`/`Unknown`). Undo (786–837): same flag
table (`succeeded/unknown`, passed 817–818), same shape — Applied →
`AppliedUnrecorded { reapply }`, else classified `Rejected`/`Unknown`.
The diff shows the flag lines as context, not modifications. Existing
store-call-log pins still assert the exact flags:
`revoke_rejected_unknown_and_start_race_map_to_finish_flags`
(`finish:5:11:9:false:false:-` / `false:true:-`), undo Unknown
`finish:5:11:9:false:true:false` (2216) and reapply
`finish:5:11:9:true:false:true` (2180). The updated legacy pins cover
undo Unknown+finish-error → `Unknown` (2227–2231) and single-target
revoke Applied+finish-error → `RevokedUnrecorded` (1865–1869).

Minor note: for Rejected/Unknown with a failed finish, the caller sees
the classified outcome while the store row remains `processing`
(mirroring the pre-existing restriction `mark_failed` behaviour). The
AppliedUnrecorded doc variants call out reconciliation, but the
Rejected/Unknown variants do not mention that a failed finish leaves
the row for the B8-D23 sweeper; the port-level reconciliation contract
covers stranded `processing` rows generically, so this is a doc
precision issue only. Similarly, undo `AppliedUnrecorded` drops the
`action`/`previous_action` payload that `Reapplied`/`Restored` carry —
consistent with restriction's `AppliedUnrecorded` dropping
`expires_at`, acceptable, but worth knowing for renderers.

### 4. Cancellation test — deterministic; proves both halves with one construction caveat (note)

`cancellation_strands_processing_until_reconciled` (2518–2602) pins the
executor future with `Box::pin`, polls it exactly once with a
`NoopWake` waker, asserts `is_pending()`, then drops it. There are no
timers, sleeps, or spawned tasks: both fake store futures are
immediately ready and `PendingTelegram::apply_mute` records its call
then awaits `std::future::pending()`, which never wakes — so the
single poll deterministically reaches the pending effect, and
`NoopWake` (empty `wake`) is a correct, contract-valid waker for a
future that is never re-polled. The determinism is load-bearing on the
fakes being immediately ready, but fails loudly rather than flakily:
if `prepare`/`start` ever became pending, the store-call log assertion
(`["prepare", "start:11"]`, 2577) would fail, not pass spuriously.

The stranded half is genuinely proven for the executor's behaviour:
after `start:11` the log contains no `succeed:`/`mark_failed` terminal
record, because the only poll ended inside the effect future. The
redelivery half is proven against a *separate, hand-constructed*
`FakeStore` whose prepared row has status `"processing"` (2580–2587):
the executor maps `Processing` → `Uncertain` before `start_prepared`
(1113–1115) and the second telegram fake's call log stays empty
(2600–2601). Caveat: the fake store is stateless, so the two halves are
linked by fixture construction rather than shared durable state — the
test characterises "no terminal mark is attempted after a dropped
future" plus "`processing` redelivery yields `Uncertain` without a
second effect", but does not exercise one store instance end-to-end.
It also covers only the restriction executor; revoke has the identical
post-`start_revoke` pending point and the same pre-start
`processing → Uncertain` mapping (935–937), and undo relies on the host
claim gate (below). Acceptable as a characterization pin, but the
stateless seam should be understood by readers.

### 5. B8-D23 documentation — present on all three ports; undo wording leans on host gate (note)

The reconciliation contract (host MUST move stranded `processing` rows
to `unknown`, never back to `pending`; executors never blindly
re-apply) is documented on `ModerationStore` (372–378), `RevokeStore`
(471–476), and `UndoStore` (670–674), matching the triage requirement
"cancellation → Uncertain + reconciliation, never back to Pending".
For restriction and revoke the executor-side claim is literally true:
both map `unknown`/`processing` snapshots to `Uncertain` before any
start/effect (1113–1115, 935–937). For undo the executor has no status
input — `ClaimedUndo` is already claimed by the host store (657–658) —
so "executors never re-apply" depends on the host claim path
(`decide_undo_claim` returns `Conflict` for any non-`Pending` existing
operation, 553–562) plus the `start_undo → false` guard
(`AlreadyRunning`, 767–769). The outcome is the same, but the
`UndoStore` doc does not name that dependency; a host that hands
`execute_undo_claimed` a recycled claim directly would re-apply. Low
severity doc precision note.

### 6. Test coverage gaps in the new paths (note, non-blocking)

The code paths are symmetric and inspected, but three new branches have
no test:

- undo `start_undo` Err → `NotStarted`: `FakeUndoStore` has no
  fail-start knob at all (2039–2042).
- undo `previous_action` Err → `NotStarted`: the `fail_previous` field
  exists (2025, 2033–2035) but is `false` in every test — dead test
  scaffolding as committed.
- revoke `start_revoke` Err → `NotStarted`: `FakeRevokeStore` has no
  fail-start knob; only the restriction `start_prepared` Err path is
  tested end-to-end (`restriction_start_error_records_not_started_and_continues`,
  which also correctly asserts no telegram call for target 42 and the
  exact store log).

Revoke Rejected+finish-error is likewise untested (undo's
Unknown+finish-error legacy pin covers the shared `_ => recorded_outcome`
shape). These are one-line fake knobs away from coverage; the mutant
below at least pins the revoke finish-error propagation path.

### 7. Enum / public API impact — correctly assessed in commit (confirmed)

New variants: `TargetOutcome::NotStarted`; `RevokeOutcome::{NotStarted,
RevokedUnrecorded}`; `UndoExecutionOutcome::{NotStarted,
AppliedUnrecorded}`. Workspace-wide grep for these three enum names
finds matches only inside `crates/teloxide-moderation/src/lib.rs`
(83 hits, all construction/assertions in-crate); no other crate,
example, or test references them, and no `Cargo.toml` outside the
crate depends on `teloxide-moderation`. There is therefore no
exhaustive match in-workspace to break. The enums derive only
`Debug, Clone, PartialEq, Eq` (no serde), so there is no wire-format
impact. The enums are not `#[non_exhaustive]` (unchanged), so the
commit message's disclosure — additive-but-breaking for downstream
exhaustive matches, acceptable at crate v0.1.0 with no in-workspace
consumers — is accurate. The behavioural surface change (per-target
store errors now return `Ok(vec![...])` instead of aborting the batch
with `Err`) is the intended B8-D22 fix, not a regression.

## Test runs

All cargo invocations used `TMPDIR=$PWD/target/tmp` (worktree-local,
per machine /tmp-quota rules), at HEAD `fc7ce97b` with the reviewed
file at commit `f02fb7cb` content.

- `cargo test -p teloxide-moderation` — PASS: 27 passed, 0 failed
  (includes the four new tests: `revoke_finish_error_records_unrecorded_and_continues`,
  `restriction_start_error_records_not_started_and_continues`,
  `undo_finish_error_records_unrecorded_and_continues`,
  `cancellation_strands_processing_until_reconciled`).
- `cargo clippy -p teloxide-moderation --all-targets -- -D warnings` —
  PASS (exit 0, no warnings).
- `cargo fmt -p teloxide-moderation -- --check` — PASS (exit 0).
- Mutant (negative control, local only): replaced the revoke
  `finish_revoke` Err arm with `Err(error) => return Err(error)`
  (restoring abort-on-finish-error propagation). Result:
  `revoke_finish_error_records_unrecorded_and_continues` FAILED as
  required — `called Result::unwrap() on an Err value:
  Store("store unavailable")` at the `result.unwrap()` assertion,
  exit 101. File then restored from backup;
  `sha256sum crates/teloxide-moderation/src/lib.rs` =
  `cd49cb8a5423952f882a3555aef8e11f2746e81b9675681c1568e926ae1eb063`,
  identical before and after; `git status` shows no modification to
  the file (only the pre-existing untracked
  `scripts/audit_inventory.py` remains).
- Post-restore re-run: `cargo test -p teloxide-moderation` — PASS,
  27/27.
- Workspace grep for `TargetOutcome|RevokeOutcome|UndoExecutionOutcome`
  outside `crates/teloxide-moderation/src/lib.rs` — no matches; grep
  for `teloxide_moderation`/`teloxide-moderation` dependency references
  outside the crate — no matches.

Verdict: accept-with-notes (findings 4–6 are follow-up coverage/doc
precision items; none blocks the B8-D22/B8-D23 fix).
