# Independent review — HUNT scheduler H2/H3/H5/H6/H9 (b842c616) + storage D1/D4/D5 (ca860bb1)

Scope reviewed adversarially: `b842c616` ("fix(outbound): hunt H2/H3/H5/H6/H9
ownership invariants + D6 wording correction") and `ca860bb1`
("fix(storage): hunt D1/D4/D5") against
`docs/audit/batches/HUNT-scheduler-ownership.md` and
`docs/audit/batches/HUNT-storage-conformance.md`. `git show` of both
commits inspected in full; findings below are from fresh code inspection,
test/clippy runs, and the two mutant probes executed for this review.
Note on provenance: during this review a scheduler-only version of this
same review was committed as `69d1a9af`; this document supersedes/extends
it to cover `ca860bb1` as tasked, and carries over its two probe-verified
scheduler edges (H2 legacy-duplicate, H5 supersede lifecycle) with
attribution where cited.

## Verdict

accept-with-notes

All nine tasked checks hold on the reviewed code: the four scheduler
invariants are restored by the mechanisms claimed, the three storage
convergences are achieved by aligning InMem/SQL helpers to the SQL-family
semantics (not by weakening them), both mutants are killed by their pins,
and the required suites and clippy gates are green. One non-blocking
residual is recorded under Findings (H5 stale over-count on the
coalesce-supersede timing path; compaction accounting only, no grant
correctness impact), plus minor coverage notes. Nothing found warrants
reject.

## Findings

### Scheduler (b842c616)

1. **H2 — Reserved-arm dedup (confirmed).** In the non-promoted Reserved
   branch the push is now gated on
   `!reservation.queue.contains(&reference)`
   (`scheduler.rs:1913-1919`), so the enqueue-to-parked-lane path
   (`enqueue` → `push_lane_head_candidate` at `:769` re-pushing the lane
   head while its `Lane` ref is already queued) can no longer create a
   second `Lane(L)` entry — the exact H2 trace. The promoted branch
   (`:1888-1912`) inserts unconditionally, and that is safe: the element
   was just removed by `promote_reservations` (`pop_front` at `:1561`,
   after draining dead fronts), and post-fix no second identical ref can
   exist in the same queue for it to duplicate. The `parked_in` set for
   `Job` refs (`:1920-1924`) is unchanged. Pin
   `enqueue_to_parked_lane_does_not_duplicate_queue_entry` asserts count
   == 1. The `contains` scan is O(queue) per re-park, the same order as
   the promoted-insert position search already present; not a defect.
   Legacy edge (probe-verified in the `69d1a9af` scheduler-only review):
   a manufactured pre-fix duplicate `[Lane, Lane]` survives a promotion
   cycle preserved-not-grown (count stays 2, no panic, competitor grant
   unaffected) — the promoted branch neither heals nor grows it; runtime
   state cannot acquire such a duplicate post-fix, and the only other
   queue-insertion sites are this arm, reservation removal
   (`release_reservation`), and recompute (pop-only).

2. **H3 — `reference_weight` first LIVE lane pending (confirmed, mutant
   killed).** The `Lane` arm (`:2741-2744`) now resolves
   `pending.iter().find_map(|&(_, id)| jobs.get(&id))` instead of
   `pending.first()`, mirroring `push_lane_head_candidate`/
   `promote_reservations`. Both consumers benefit: refund recompute
   (`:1383`) and grant-time rearm (`:1635`). Mutant verification: reverting
   the arm to raw `pending.first()` makes
   `refund_recompute_wakes_live_lane_successor_behind_dead_head` FAIL
   (asserts `next_deadline == Immediate`, mutant yields the stale `At(...)`
   expiry — the precise H3 symptom). File restored byte-identical
   (sha256 below).

3. **H5 — stale increment only when no live lane successor remains
   (confirmed for the tasked path; see residual note).**
   `remove_waiting` (`:953-964`) computes `lane_has_live` over pending
   entries with `id != job && jobs.contains_key(&id)` — excluding the
   dying job, which is still in `jobs` at that point (removed at `:976`) —
   and only then increments `stale` on each reservation whose queue
   contains `CandidateRef::Lane(lane_key)`. With a live pending successor
   the increment is skipped entirely; with the last live job gone it
   fires once per containing reservation. Double-cancel cannot
   double-count (`remove_waiting` early-returns when the job is absent,
   `:934`). Pin `cancelled_last_lane_job_counts_reservation_stale`
   covers the last-job case.
   - *Residual (non-blocking, compaction accounting only):* on the
     coalesce-supersede path, `remove_waiting(old)` runs at `:698` before
     the replacement is inserted (`:731-754`), so a sole pending lane head
     being superseded transiently looks like "last live job" and the Lane
     entry — which the replacement immediately inherits and re-represents
     — gets a stale increment it did not earn. The same approximation
     applies to cancel-then-reenqueue revival of a lane ref. Impact is
     bounded to the `stale` counter: `compact_reservations_if_needed`
     retains live refs and resets the counter (`:1942-1952`), the queue
     length itself stays deduped by H2, and no grant/wake semantics are
     affected. Worth a follow-up tightening only if stale-counter exactness
     is ever made load-bearing. Probe-verified lifecycle (scheduler-only
     review at `69d1a9af`): one-entry queue, stale `0 → 1` after the
     superseding enqueue, `1 → 0` after the next `grant_ready` compaction;
     with a longer queue the spurious `1` can linger until compaction
     triggers, at worst eating one legitimate stale count via a later
     dead-front `saturating_sub` (`:1375`, `:1559`) until expiry drains.
   - Coverage note: no pin asserts the live-successor no-increment half;
     verified here by inspection of `:954-956`.

4. **H6 — `rearm_reference` Lane arm clears the head backlink
   (confirmed).** The Lane arm (`:2513-2532`) now resolves the first live
   pending job (`pending.iter().find_map(... jobs.contains_key ...)`) and
   sets `reservation_owner = None`, mirroring the Job arm (`:2505-2511`),
   before clearing `in_blocked_heap` and re-pushing the lane head. This
   closes the `set_limits`/`set_class_limits` wholesale-reservations-drop
   divergence (`rearm_blocked_and_parked`, `:2486-2499`). The clearance is
   idempotent if a lane appears in both the blocked heap and a queue.
   Pin `set_limits_clears_lane_head_reservation_owner_backlink` asserts
   the backlink is `Some(Global)` before and `None` after.

5. **H9 — recompute pops the successor and pushes it as candidate
   (confirmed).** In `recompute_ownerless_reservation_after_refund`, after
   the forward assignment the successor is removed from the queue
   (`pop_front` at `:1411`, `debug_assert_eq!(popped, Some(head_ref))` —
   sound because `head_ref` is the live front selected at `:1368-1378`
   and nothing mutates the queue in between) and `parked_in` is cleared
   for the head job (`:1437`, relevant to `Job` fronts; lane heads never
   carry it), then `push_reference(head_ref, now)` (`:1440`) makes the new
   owner a candidate, restoring the grant-pass model (owner never also
   queued). If `earliest_for` is `None` the early return at `:1422-1424`
   precedes both the pop and the push, so the never-fits corner keeps the
   old queued state — no divergence. Cancelling the successor afterwards
   releases the hold via `remove_waiting`'s owner branch without
   self-waking through `release_reservation`'s queue iteration
   (`:908-917`), because the dying ref is no longer in that queue and
   `parked_in == None` also suppresses a bogus stale increment. Existing
   pins `refund_lane_successor_owner_backlink_releases_on_cancel` (lane)
   and the Job-successor cancel assertions around `:7195-7200`, plus the
   new queue-pop asserts in the recompute test (`:7068-7074`), all pass;
   the bounded safety/liveness model enumerations and wide randomized
   liveness oracle are green in the full scheduler run (Test runs).

6. **D6 wording (part of b842c616, confirmed).** The storage-side hunks of
   `b842c616` are comment-only (`v2.rs` helper doc, `sqlite_v2.rs`,
   `postgres_v2.rs`, `turso_v2.rs`, `docs/audit/defects.md`): "process-global
   counter" corrected to per-opened-instance semantics, with the
   cross-instance rollback-reissue residual documented in `defects.md`.
   No fencing logic changed in this commit. Wording now matches the
   `draw_tx_fencing` implementation reviewed previously.

### Storage (ca860bb1)

7. **D1 — InMem release tombstone (confirmed).** `InMemLease` gains
   `released: bool` (`v2.rs:651-659`, `#[derive(Clone)]` so snapshot clone
   at `begin()` `:1084` and commit swap `:1105` carry it unchanged; the
   only constructor is `mem_acquire` `:795`, initialized `false`).
   `mem_release` (`:812-823`) now keeps the row and sets `released = true`
   on fencing match instead of deleting it: repeat release of an unfenced
   token returns `true` forever (SQL `deadline=0` parity), the stale token
   after reacquisition returns `false` (fencing overwritten by the
   monotonic per-instance counter in `mem_acquire` `:793`), `mem_renew`
   rejects released rows (`!current.released`, `:803`), and `mem_acquire`
   treats a released tombstone as free (`:790`). Tx paths reuse the same
   `mem_*` functions on the snapshot map (`:1284/1305/1321`), so in-tx
   release/renew/acquire inherit the semantics and rollback discards the
   snapshot tombstone consistently. Expired-but-not-reacquired release
   still returns `true` (fencing match, no deadline check), matching the
   trait and the SQL family; forged-token release on a never-leased key
   still returns `false` (no row). Pin
   `double_release_matches_sql_family_semantics` asserts
   release→true, repeat→true, stale-after-reacquire→false, new→true.
   Coverage note: "renew after release = false" and the numeric fencing
   increase are enforced by the guards above but not asserted by this pin;
   verified by inspection.

8. **D4 — `deadline_unix_ms` ceil, ZERO stays now (confirmed, mutant
   killed).** The helper (`v2.rs:66-76`) adds 1 ms iff
   `subsec_nanos` is not a multiple of 1_000_000: 500 µs → now+1 (strictly
   after floored now, never born expired), exact-ms TTLs unchanged,
   `ZERO` → +0 = floored now. `u128` arithmetic cannot overflow for any
   `Duration`, and the `i64::try_from` + `checked_add` bounds still reject
   unrepresentable results before any write (all SQL/Redis acquire/renew
   paths and `checked_instant_deadline` funnel through this helper, so the
   fix is uniform). Stored deadlines can now lead the true `Instant`
   deadline by <1 ms for sub-ms remainders — the intended ceil trade-off,
   and `Lease::expires_at()` full-precision reporting is untouched. The
   pin `deadline_unix_ms_rounds_submillisecond_up` is deterministic
   (`d > before` is guaranteed by construction, zero is bracketed).
   Mutant verification: removing the `+1` (floor) makes the pin FAIL with
   `deadline == floored now` printed in the assertion. File restored
   byte-identical (sha256 below). (The previously flaky timing-based
   integration variant is gone; only this deterministic pin remains.)

9. **D5 — uniform ms-representability bound in `validate_instant_ttl`
   (confirmed, both call sites, before mutation).**
   `validate_instant_ttl` (`v2.rs:232-248`) now rejects TTLs whose floored
   ms count overflows `i64` or whose now+ttl_ms overflows, before the
   existing `Instant::checked_add` check — the same bound as
   `deadline_unix_ms`. InMem autocommit: `acquire` validates at `:1010`
   before lock/`mem_acquire`, `renew` at `:1028` before lock/`mem_renew`.
   InMem tx: `acquire` validates at `:1276` and `renew` at `:1297`, both
   before the snapshot upgrade/lock and any `mem_*` mutation (only
   downgrade/clone of handles precedes them). A rejected absurd TTL
   therefore mutates nothing on either path, on either impl.
   Pin `absurd_ttl_rejected_like_sql_family` asserts `Unsupported` for
   `Duration::from_secs(10^16)`. Minor asymmetry noted and dismissed:
   `validate_instant_ttl` floors the ms count while `deadline_unix_ms`
   ceils, so they could disagree only for a TTL within 1 ms of the
   ~292-million-year `i64` boundary; immaterial.

### Mutant / restore evidence

Pre-mutant sha256 (backups in `target/tmp/scheduler.rs.bak`,
`target/tmp/v2.rs.bak`):

```
92d87f2739fccf21c50e2fc316461dc0e7214755bb802e9f20f50301f0a4cfc1  crates/teloxide-core/src/outbound/scheduler.rs
ab10dc2f938086ca3db23e55c107404bd58fd99852c442d3a5c8bf7f4744a7d5  crates/teloxide-storage/src/v2.rs
```

- H3 raw-first mutant (`pending.first()` restored in `reference_weight`):
  `refund_recompute_wakes_live_lane_successor_behind_dead_head` FAILED at
  the `next_deadline == Immediate` assertion (got stale `At(...)`). Restored
  from backup; sha256 identical to pre-mutant, `git diff` empty.
- D4 floor mutant (ceil `+1` removed in `deadline_unix_ms`):
  `deadline_unix_ms_rounds_submillisecond_up` FAILED ("deadline … must
  exceed floored now", equal values). Restored from backup; sha256
  identical to pre-mutant, `git diff` empty.
- Post-restore re-runs of all new pins green (see Test runs). The only
  untracked path in the worktree is the pre-existing
  `scripts/audit_inventory.py`, not created by this review.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt`, with
`TMPDIR=$PWD/target/tmp` (worktree HEAD advanced during review with
unrelated docs/D2-D3/storage-wording commits; the reviewed
scheduler/storage sources were sha256-verified unchanged by this review's
mutant restore, and `git status` at finish shows no `src/` modification).

| Command | Result |
|---|---|
| `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 135 passed, 0 failed, 2 ignored (includes H2/H3/H5/H6/H9 pins, bounded model enumerations, randomized wide liveness) |
| `cargo test -p teloxide-storage --features sqlite-storage-nativetls,turso-storage,postgres-storage-nativetls --lib` | PASS — 50 passed, 0 failed, 2 ignored |
| `cargo clippy -p teloxide-core --lib --all-features -- -D warnings` | PASS |
| `cargo clippy -p teloxide-storage --lib --features sqlite-storage-nativetls,turso-storage,postgres-storage-nativetls -- -D warnings` | PASS |
| H3 mutant: `cargo test -p teloxide-core --lib outbound::scheduler::tests::refund_recompute_wakes_live_lane_successor_behind_dead_head` | FAIL as expected (pin kills raw-first mutant); restored sha256-identical, pin PASS again |
| D4 mutant: `cargo test -p teloxide-storage --features sqlite-storage-nativetls,turso-storage,postgres-storage-nativetls --lib deadline_unix_ms_rounds_submillisecond_up` | FAIL as expected (pin kills floor mutant, deadline == floored now); restored sha256-identical, pin PASS again |
| Post-restore targeted pins (scheduler H2/H3/H5/H6 + lane-cancel; storage D1/D4/D5) | PASS (scheduler filter re-ran 135/135; storage 3/3) |

Notes: storage count at this HEAD is 50 (the `ca860bb1` commit message's
"46" predates subsequent pins already in-tree; the observed run is green
either way). No Redis/PostgreSQL live servers exist in this environment;
PG paths are compile-verified through the feature build above, consistent
with the commits' own claims. No production source was modified by this
review (mutants applied only transiently and restored byte-identical,
verified by sha256 and empty `git diff` for `src/`).

Verdict: **accept-with-notes**.
