# HUNT-M1 fix review — commit 04e39037

## Verdict

accept-with-notes

Commit `04e39037` closes the three HUNT-M1 contract gaps as scoped:
`execute_undo_claimed` now re-fetches `previous_action` after a
successful `start_undo` and the restore effect consumes that
under-claim snapshot, a failed re-fetch finishes as unknown with no
Telegram effect attempted, and the Warn/Revoke/Undo store ports now
document the ordering, idempotency, revalidation and chain-exclusion
contracts their executors already presuppose. The reviewer's own
re-fetch-removal mutant is killed by both required new pins (plus the
two updated call-order pins), and the file was restored byte-identical.
The notes below are non-blocking: the hardcoded `reapply=false` in the
re-fetch branch is correct today but brittle style, the fix is
conditional on hosts honouring the newly documented port contracts
(no host implementation exists in this repo to verify against), and
two coverage corners are modelled only singly/incompletely.

## Findings

### 1. Re-fetch under claim — correct on all four sub-questions

- **Restore consumes the fresh snapshot.** The pre-start fetch
  (`lib.rs:775-790`) is now only a fail-fast probe. After
  `start_undo` succeeds (`:791-806`), a second fetch under the
  `!claim.reapply` guard (`:818-852`) does `previous = fresh`
  wholesale (`:820`), and both the effect
  (`restore_restriction(..., previous.as_ref())`, `:856`) and the
  `Restored { previous_action }` outcome (`previous.map(...)`,
  `:873`) consume that variable. A flip to `Some`/`None` or a
  different `expires_at` is fully replaced, never merged.
  `undo_restore_uses_snapshot_refetched_under_claim` (`:2840`) pins
  exactly this: probe says `warn`, under-claim fetch says `ban`, and
  the telegram call is `restore:42:mute:ban` with
  `Restored { previous_action: Some("ban") }`.
- **Reapply path fetches nothing extra.** Both the probe (`:775`) and
  the re-fetch (`:818`) are guarded by `!claim.reapply`, and the pin
  `undo_reapply_skips_previous_lookup` (`:2261`) is intact — its
  assertion is still exactly
  `["start:5:11", "finish:5:11:9:true:false:true"]` (the commit only
  added the new fake fields to its construction). The mutant run
  confirms this pin is unaffected by re-fetch removal, as expected.
- **Probe failure is unchanged.** A failed pre-start lookup still
  yields `NotStarted` and `continue`s before `start_undo` is ever
  called (`:780-789`) — no claim is stranded in `processing`.
  `undo_previous_error_records_not_started_and_continues` (`:2764`)
  still pins `NotStarted` for the restore claim while the following
  reapply claim runs. The probe-vs-refetch asymmetry is right:
  failing before start costs nothing; failing after start must
  finish the started operation.
- **Hardcoded `reapply=false` — correct, agree.** The re-fetch branch
  is only entered under `if !claim.reapply` (`:818`), so in this
  branch `claim.reapply` is `false` by construction; passing `false`
  to `finish_undo(..., succeeded=false, unknown=true, reapply=false)`
  (`:828-837`) and pushing `Unknown { reapply: false }` (`:845-848`)
  is semantically identical to passing `claim.reapply`. The
  `(false, true)` flag pair also mirrors the `EffectOutcome::Unknown`
  mapping used by the main path (`:858-862`). Note (style only):
  `claim.reapply` would be refactor-proof if the branch guard ever
  widened; as written it is correct but relies on the reader
  connecting the guard at `:818` to the literal at `:835`.
- **Re-fetch failure followed by finish failure — `Unknown` is
  correct, agree.** If `finish_undo` itself errors, the code logs
  (`:838-844`) and still pushes `Unknown { reapply: false }` and
  continues the batch. `AppliedUnrecorded` would be wrong here: its
  documented meaning is "effect applied in Telegram, but recording
  failed; reconcile from Telegram state" (`:725-730`), and no effect
  was attempted. This matches the main path's rule that only an
  *applied* effect with a failed finish becomes `AppliedUnrecorded`
  (`:902-908`); everything else keeps its recorded outcome, here
  `Unknown`. Store-side the row remains `processing` for the host
  reconciler required by the B8-D23 contract (`:694-698`), which is
  the same residual any finish failure leaves. `NotStarted` would
  also be wrong — it is defined as failure *before* the claim
  started (`:720-721`) — and `Rejected` would fabricate a Telegram
  rejection that never happened. `Unknown` is the only honest
  bucket. Coverage note: no pin exercises re-fetch-fail +
  finish-fail jointly; the path is correct by inspection and
  analogous main-path finish-failure behaviour is pinned elsewhere
  (`undo_finish_error_records_unrecorded_and_continues`,
  `undo_start_race_and_finish_flags` third sub-case).

### 2. Mutant — killed by both required pins (and both order pins)

Reviewer's own mutant: deleted the entire re-fetch block
(`:807-852`, comment through the `if !claim.reapply` block, 46 lines)
from `execute_undo_claimed`, leaving the pre-fix probe→start→effect
flow. Backup was taken to `target/tmp/huntm1-review-backup.rs`
(sha256 identical before mutating); result was exactly **4 failures /
29 passes**:

- `undo_restore_uses_snapshot_refetched_under_claim` — **FAILED as
  required**: `Restored { previous_action: Some("warn") }` (stale
  probe) ≠ `Some("ban")`.
- `undo_refetch_failure_finishes_unknown_without_effect` — **FAILED
  as required**: `Restored { .. "warn" }` (effect ran on the stale
  snapshot) ≠ `Unknown { reapply: false }`; it never reaches the
  no-effect / finish-flags assertions.
- `undo_restore_fetches_previous_starts_effects_and_finishes` —
  FAILED: call vec missing the second `previous:11`.
- `undo_start_race_and_finish_flags` — FAILED: same missing second
  `previous:11` in the Unknown-effect sub-case.

This matches the commit message's "4 pins" claim. Restored from the
backup afterwards: sha256
`2ff58ed5003698ad11a482a96858e30acd7096af111a42dca4252abb33e9b840`
identical before/after, `git diff` on the file empty, and the suite
re-run green after restoration (see Test runs). No production change
was left behind.

### 3. Port contracts — match executor usage; no contradiction with `prepare_batch`

- **WarnStore** (`:605-622`): atomic exactly-one-per-target,
  exactly-one-result-in-input-order, idempotent per `batch_id` with
  redelivery returning the recorded results. This is precisely what
  `execute_warn_batch` presupposes: it aligns targets to results
  *positionally* (`zip`, `:650-659`) after only a length check
  (`:647-649`), and `RecordedWarning` carries no `user_id` to
  cross-check against, so order is the only alignment mechanism —
  hence documenting it as a MUST is load-bearing, not decorative.
  The executor propagates a lost-response error (`?`, `:646`) and
  performs no internal retry, so redelivery is necessarily a
  host-level re-invocation with the same `WarnPreparation`; the doc
  says exactly that (cancelled future / committed-but-lost response).
- **RevokeStore** (`:479-486`): one transaction, exactly one ordered
  slot per target, `None` for unclaimed. `execute_revoke_batch`
  calls `claim_revokes` once for the whole preparation (`:988`),
  checks only the slot count (`:989-991`), then zips targets with
  slots positionally (`:993`) — `PreparedRevoke` likewise has no
  `user_id`. Contract and usage agree.
- **UndoStore** (`:683-692`): `start_undo` atomically revalidates
  (still latest-active, no competing in-flight undo/restore,
  `false` otherwise) and the host excludes chain mutations from
  start to finish. The executor maps `Ok(false)` to `AlreadyRunning`
  and proceeds to re-fetch+effect only on `Ok(true)` (`:791-806`), so
  the documented revalidation is the gate the re-fetch relies on.
  This strengthens rather than contradicts `decide_undo_claim`,
  whose latest-active/inflight gates run at claim-creation time in
  the host transaction (`:538-582`); `start_undo` re-checks at start
  time. No contradiction with `prepare_batch`'s existing contract
  (`:381-387`: one slot per preparation, in order, `None` =
  unreserved, never omit/reorder): the new texts mirror that pattern
  for warn (no `None` concept — every target records) and revoke,
  and add the idempotency/revalidation clauses those ports
  additionally need. Workspace grep finds no Warn/Revoke/Undo store
  implementation outside this crate's test fakes, so there is no
  in-repo host to contradict the docs — compliance is an external
  host obligation, now stated.
- **Warn redelivery pin — honest.** `DedupWarnStore` (`:2934-2961`)
  commits first (`commits += 1`, stores `(batch_id, recorded)` under
  the lock, `:2953-2955`), drops the guard, and only then returns
  `Err("response lost after commit")` (`:2956-2958`) on first
  delivery — a genuine commit-then-lost-response model, not
  error-then-commit. On redelivery it asserts the `batch_id` matches
  (`:2940`) and returns the recorded clone without re-committing;
  the pin asserts outcomes `11/12` and `commits == 1` (`:2964-2991`).
  Limits (note): it models a single batch only (a different
  `batch_id` would panic at the assert rather than record a new
  batch), and sequential redelivery only — no concurrent double
  delivery. Within those bounds it honestly demonstrates that a
  contract-conformant store plus this executor record exactly once.

### 4. Call-order pins — strengthened, not weakened

The two changed pins switch from
`["previous:11", "start:5:11", "finish:..."]` to
`["previous:11", "start:5:11", "previous:11", "finish:..."]`
(`:2253-2256`, `:2328-2331`) via exact whole-vector `assert_eq` —
nothing was removed, reordered, or relaxed to a subset/contains
check; a second `previous` is *inserted* between `start` and
`finish`, strictly strengthening the order guarantee to
previous→start→previous→finish as claimed. The two new pins assert
the same 4-element sequence (success and `false:true:false`
re-fetch-failure variants). All other sites in the diff are purely
mechanical (new `FakeUndoStore` fields defaulted at every
construction); no other assertion changed. Pre-existing weaker pins
that do not assert the store-call vector at all (e.g.
`undo_finish_error_records_unrecorded_and_continues` discards its
calls `Arc`) are unchanged by this commit — not a weakening
introduced here.

### 5. Residual notes (non-blocking)

- **Contract-conditional race closure.** The re-fetch shrinks the
  stale-snapshot window to re-fetch→effect, which only the host's
  documented chain exclusion (start→finish) actually closes; a host
  whose `start_undo` does not revalidate/exclude would still race,
  just in a narrower window. Likewise warn/revoke ordering and warn
  idempotency are MUSTs the executors cannot mechanically enforce
  (length checks only; no `user_id` in the result/slot types). This
  is exactly the documented-contract scope HUNT-M1 claimed, so it
  is a disposition note, not a defect in the commit — but "fixed"
  should be read as "executor fixed conditional on the now-documented
  host contract", and there is no in-repo host implementation to
  audit for compliance.
- **Reapply snapshot.** The reapply path consumes
  `claim.action`/`claim.expires_at` from claim-creation time with no
  re-fetch; it is protected only by the same start-revalidation +
  exclusion contract (a changed chain should make `start_undo`
  return `false`). Acceptable under that contract, but it is a
  reliance worth naming.
- **Fake modelling fragility.** `FakeUndoStore` distinguishes
  probe vs under-claim reads by a global `previous:` call count
  (`> 1`, `:2116-2132`), so in a hypothetical multi-claim flip test
  a later claim's *probe* would also see the "after start" snapshot.
  Both new pins are single-claim, where the modelling is exact;
  noted only as a sharp edge for future pins.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt` at HEAD
`04e39037` with `TMPDIR=$PWD/target/tmp` (pre-created); logs under
`target/tmp/huntm1-review-*.log`.

- Pre-review cleanliness: `git log --oneline -1` = `04e39037`;
  `crates/teloxide-moderation/src/lib.rs` pristine
  (sha256 `2ff58ed5...9b840`, empty diff) before the mutant.
- `cargo test -p teloxide-moderation --lib` (baseline) — **PASS**,
  33 passed / 0 failed.
- `cargo clippy -p teloxide-moderation --all-targets -- -D warnings`
  (baseline) — **PASS**, clean.
- Mutant (re-fetch block removed, backup in `target/tmp`):
  `cargo test -p teloxide-moderation --lib` — **FAIL as required**,
  29 passed / 4 failed (both required pins + both order pins;
  details in Findings §2).
- Restore: sha256 byte-identical to baseline, `git diff` on
  `crates/teloxide-moderation/src/lib.rs` empty.
- `cargo test -p teloxide-moderation --lib` (post-restore) —
  **PASS**, 33 passed / 0 failed.
- `cargo clippy -p teloxide-moderation --all-targets -- -D warnings`
  (post-restore) — **PASS**, clean.

Worktree disclosure: an unrelated concurrent modification to
`crates/teloxide-core/src/outbound/scheduler.rs` appeared in the
shared worktree during this review (present in `git status` at
mutant time; not touched by the reviewer) alongside the pre-existing
untracked `scripts/audit_inventory.py`. The moderation file itself
was verified clean before and after the mutant as above. No commit
made; no production changes left behind (this review file is the
only intended addition).
