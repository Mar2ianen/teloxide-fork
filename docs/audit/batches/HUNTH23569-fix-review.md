# HUNT H2/H3/H5/H6/H9 fix review — commit b842c616

- **Worktree / HEAD:** `teloxide-audit-wt` @ `b842c616` (base `edd60943`).
- **Context:** `HUNT-scheduler-ownership.md` §H2/H3/H5/H6/H9 (scheduler
  reservation ownership invariants); the commit also carries the D6
  "process-global → per-instance" wording correction in
  `teloxide-storage`, spot-checked below.
- **Method:** adversarial read of `git show b842c616` against the current
  `crates/teloxide-core/src/outbound/scheduler.rs`, fresh test/clippy runs,
  one raw-first mutant probe for H3 (see Test runs), and three temporary
  probe tests for the H2-promoted and H5 edges (removed after running;
  probe results cited as findings). `TMPDIR=$PWD/target/tmp` throughout.
  This review made no production source edits (mutant/probes restored;
  `scheduler.rs` sha256
  `92d87f2739fccf21c50e2fc316461dc0e7214755bb802e9f20f50301f0a4cfc1`
  verified identical before and after every probe).

## Verdict

accept-with-notes

All five fixes close their findings as scoped, and the full scheduler
suite (135 passed / 2 ignored, including the ported backlink-cancel tests
and the bounded-model / wide randomized oracles) is green on a fresh run
with clippy `-D warnings` clean. The H3 pin is genuinely load-bearing:
the raw-first mutant fails it. Notes, none blocking: (1) the H2 dedup
deliberately does not cover the promoted insert, so a pre-existing
(legacy/manufactured) duplicate lane entry survives a promotion cycle —
it does not grow or crash (probe-verified); in a clean post-fix state no
path creates the duplicate the promoted branch would need to fear.
(2) H5's stale increment fires spuriously on the coalesce-supersede path
(the old lane head is removed before its successor is inserted, so the
lane momentarily reads as last-live-dead); compaction retains live refs
and resets the counter, so the effect is bounded accounting noise only.

## Findings

### H2 — Reserved-arm dedup: correct; promoted path safe, legacy duplicate preserved not grown

`scheduler.rs:1881-1924` (Reserved arm). The non-promoted branch now
pushes the reference only if `!reservation.queue.contains(&reference)`
(`:1913-1919`), so enqueueing to an already-parked lane (which re-pushes
the lane candidate via `push_lane_head_candidate`) can no longer create
a second `Lane` entry. Membership stays at the lane's original FIFO
position, which is the correct semantics (the entry already represents
the lane). The scan applies to `Job` refs too; the existing Job-only
`parked_in` assignment (`:1920-1924`) is unchanged and idempotent.

The promoted branch (`:1888-1912`) is intentionally untouched. Audit of
the invariant: `promote_reservations` pops exactly one occurrence from
the queue front (`:1561`), so re-inserting on re-park restores the same
count. A duplicate at insert time would require a second occurrence
already in the queue; post-fix, the only queue-insertion sites are this
arm's two branches, `release_reservation` (removes the whole
reservation), and recompute (pops, does not insert) — and a same-pass
re-pop of the same lane after its promoted re-park would need a
candidate re-push mechanism, all of which either require the
reservation's destruction (empty new queue) or cannot fire inside
`grant_ready` (no enqueue interleave in the synchronous pass).

Probe (temporary test, removed): manufactured a legacy duplicate
(queue `[Lane, Lane]`), advanced past expiry with a CRITICAL competitor
granting first so the lane re-parks via the promoted branch. Result:
no panic, competitor granted, lane count stayed **2** — preserved, not
grown to 3. So the promoted path does not break on legacy duplicates;
it also does not heal them (an extra entry can cost one extra promotion
cycle per expiry while the reservation lives). Note only: scheduler
state is runtime state, so a "legacy duplicate" can only exist if
created live; post-fix creation paths are closed as argued above. A
future `contains` guard on the promoted insert would heal even that,
at the cost of the priority-position reinsert semantics — not required.

Pin `enqueue_to_parked_lane_does_not_duplicate_queue_entry` (`:7204`)
covers the enqueue cycle directly. PASS in suite.

### H3 — `reference_weight` resolves first LIVE lane job: correct, mutant killed

`scheduler.rs:2738-2744`: the Lane arm now uses
`pending.iter().find_map(|&(_, job_id)| jobs.get(&job_id))` instead of
`pending.first()`, mirroring `push_lane_head_candidate`'s dead-head
drain. Both consumers benefit: refund recompute (`:1383`) and
`rearm_reservations` (`:1635`), matching the H3 trace (dead head Y,
live successor Z).

Mutant probe: reverted the arm to raw `pending.first()` (sha256 logged
to `target/tmp/h23569-pre-mutant.sha256` before the write) and ran the
pin — **FAILED** as required: `next_deadline` returned `At(stale
expiry)` instead of `Immediate` at `scheduler.rs:7288`, i.e. the live
successor would wait for the stale reservation expiry. Restored via
`git checkout`; sha256 identical to pre-mutant
(`92d87f27…cfc1`). Pin
`refund_recompute_wakes_live_lane_successor_behind_dead_head` (`:7243`)
preserved PASS.

### H5 — `remove_waiting` stale accounting for lane refs: correct on the pinned paths; supersede transient noted

`scheduler.rs:950-964`: when a laned job dies, the code checks whether
any *other* pending job of the lane is still in `jobs`
(`id != job && jobs.contains_key(&id)`, evaluated before `jobs.remove`
at `:976`, so the dying job is correctly still present but excluded).
Only when no live successor remains does it `saturating_add(1)` to
`stale` of every reservation whose queue contains the `Lane` ref.
Checks:

- Live successor present → no increment. Probe-verified (temporary
  test): cancel parked lane head A with B pending behind it → `stale`
  stays 0 and the `Lane` entry remains (it now represents B). The
  Job-only `parked_in` branch (`:945-949`) cannot double-count lane
  jobs (laned candidates are always parked via `Lane` refs,
  `reference_of` `:2050-2056`, so `parked_in` is never set for them).
- Last live job dies → increment fires; pin
  `cancelled_last_lane_job_counts_reservation_stale` (`:7292`) PASS.
  A missing `LaneState` also reads as no-live (`is_some_and` false) and
  increments — correct for a dead queue entry.
- Double-removal cannot double-count: a second `remove_waiting` for
  the same job returns at the `jobs.get` guard (`:934`) before the H5
  block.
- `saturating_add` used here (vs `+= 1` in the pre-existing Job branch
  at `:947`); harmless inconsistency.
- Cost: the all-reservations scan runs only when the lane's last live
  job dies; bounded by live reservation count.

Note (non-blocking): on the coalesce-supersede path the superseded lane
head is removed *before* the replacement is inserted (enqueue supersede
calls `remove_waiting` first), so the H5 check observes "no live
pending" and increments stale for an entry that, moments later,
represents the live replacement. Probe-verified lifecycle in a
one-entry queue: stale `0 → 1` after the superseding enqueue, then
`1 → 0` after the next `grant_ready` (`compact_reservations_if_needed`,
`scheduler.rs:1943-1951`, retains alive refs and resets). With a longer
queue the spurious `1` can linger until compaction triggers or a
dead-front drain's `saturating_sub(1)` (`:1375`, `:1559`) consumes it —
worst case one legitimate stale count is eaten and compaction is
delayed by one entry until expiry drains dead fronts anyway. No grant
decision reads `stale` except compaction (which only retains live
refs), so this is accounting noise, not a correctness defect. Related
legacy-only corner: with a manufactured multi-duplicate lane entry the
`contains`-based increment counts 1 per reservation regardless of
duplicate multiplicity; expiry front-drain still reclaims the entries.

### H6 — `rearm_reference` Lane arm clears head backlink: correct, symmetric

`scheduler.rs:2513-2532`: the Lane arm now resolves the first live
pending job (`find_map` over `jobs.contains_key`) and clears its
`reservation_owner`, mirroring the Job arm (`:2506-2511`) which clears
`in_blocked_heap`/`parked_in`/`reservation_owner`. The remaining
asymmetry is inert: laned jobs never carry `parked_in` (Job-ref-only
assignment, `:1920-1924`), and the lane-level `in_blocked_heap` flag is
cleared in the Lane arm as before (`:2528-2530`).

First-live-only clearing is sufficient: every assignment site writes
the backlink on the then-current first-live head (Blocked arm sets
`candidate.job`, and `pop_candidate` drains dead lane heads before a
candidate surfaces, `:1992-1999`; grant transfer and recompute resolve
first-live explicitly), and head changes that could orphan a carrier
either grant it (struct discarded, transfer to successor), cancel/
supersede it (`remove_waiting` releases the reservation via the
backlink itself, `:965-974`), or steal ownership (displaced-owner clear
at `:1840-1862`). No construction found where a live non-head job
carries a stale `reservation_owner` that `set_limits` must clear.
Pin `set_limits_clears_lane_head_reservation_owner_backlink` (`:7324`)
covers the blocked-lane-owner case via `set_limits` (same helper backs
`set_class_limits`). PASS.

### H9 — Recompute pops successor and pushes it as candidate: correct; cancel-after-recompute releases via backlink

`scheduler.rs:1403-1440`. When the recompute assigns the queue-front
successor as owner, it now `pop_front`s that entry (with
`debug_assert_eq!(popped, Some(head_ref))`, `:1411-1412`), sets the
head job's `reservation_owner` and clears `parked_in` (`:1434-1439`),
and `push_reference(head_ref, now)` (`:1440`, i.e.
`push_job_candidate`/`push_lane_head_candidate`) — all gated on the
forward assignment having succeeded (`assigned_owner`, `:1422-1424`),
so the never-fits corner (`earliest_for == None`) still assigns
nothing, clears nothing, pushes nothing.

- Owner-not-queued now matches the grant-pass model (Blocked owner is
  never in the queue; `:2063-2065` documents the same rule for
  `reservation_window`). Cancelling the successor after recompute goes
  through the `reservation_owner` branch of `remove_waiting`
  (`:965-974`) → `release_reservation`, whose queue iteration
  (`:908-917`) no longer contains the dying job — the self-wake is
  gone structurally, not just for the Job case: for a Lane successor
  the popped ref is `Lane(lane)`, and the head job's (always-`None`)
  `parked_in` clear is a no-op.
- The popped entry was live, so no `stale` decrement is owed
  (stale counts dead entries); jobs queued behind the successor remain
  parked and are woken by the eventual release, and
  `rearm_reservations` after a successor grant now paces from the new
  front instead of the just-granted successor — strictly more correct.
- If the pushed successor cannot grant immediately it re-blocks on the
  same window: `release_previous_reservation_if_changed` early-returns
  for same-window (`:1749-1751`), backlink already set, so the H1
  belt-and-braces path is not needed. If it re-blocks on a *different*
  window, the old reservation is released and its queue woken, with
  the successor (no longer queued) not self-woken.
- The `debug_assert_eq` cannot fire spuriously: between reading the
  front (`:1377`) and popping (`:1411`) nothing mutates the reservation
  (`earliest_for` borrows only window sets; scheduler is
  single-threaded, no reentrancy).
- Delayed lane successor edge checked: a queued lane head cannot be
  delayed at queue time, and even a supersede-delayed successor is
  represented by the delayed heap's own promotion
  (`promote_delayed` → `push_lane_head_candidate`), so the early
  return inside `push_lane_head_candidate` for a delayed head loses no
  wakeup; `next_deadline` still sees both the delayed node and the
  reservation `until`.

Pins/evidence: the recompute test gained queue-absence + owner asserts
(`:7068-7074`); the two ported cancel-after-recompute tests
(`refund_successor_owner_backlink_releases_on_cancel` `:7078` Job form,
`refund_lane_successor_owner_backlink_releases_on_cancel` `:7362` Lane
form) pass unchanged; the bounded safety model
(`bounded_safety_liveness_full_alphabet` `:7525`), wide randomized
liveness oracle (`randomized_liveness_no_lost_wakeup_wide_subspace`
`:7428`) and the hot-latest-wins parked-queue bound
(`hot_latest_wins_under_reservation_keeps_parked_queue_bounded`
`:5417`) all pass in the fresh full run — the queue-pop does not break
the grant-pass pacing those oracles model.

### D6 wording correction (same commit, spot-check)

Storage diffs are comment-only (`process-global` → `per-instance` in
`sqlite_v2.rs`/`turso_v2.rs`/`postgres_v2.rs`/`v2.rs`, plus the
`defects.md` HUNT-D6 row). Verified against code: each backend
constructs `fencing_counter: Arc::new(AtomicU64::new(0))` per opened
storage (`sqlite_v2.rs:90`, `turso_v2.rs:78`, `postgres_v2.rs:81`) and
clones the `Arc` into tx handles, so "per-instance, shared by handles
from the same open; cross-instance reissue after another instance's
rollback remains a narrower residual" is accurate. No behavior change
in this commit; not re-run here (storage suite evidence belongs to the
D6 review).

## Test runs

All with `TMPDIR=$PWD/target/tmp` in the worktree at `b842c616`:

- `cargo test -p teloxide-core --lib outbound::scheduler` — **PASS**,
  135 passed / 0 failed / 2 ignored (697 filtered out), fresh run after
  probe restoration. Includes the four new pins
  (`enqueue_to_parked_lane_does_not_duplicate_queue_entry`,
  `refund_recompute_wakes_live_lane_successor_behind_dead_head`,
  `cancelled_last_lane_job_counts_reservation_stale`,
  `set_limits_clears_lane_head_reservation_owner_backlink`), the H9
  queue-pop asserts in `refund_recomputes_ownerless_global_reservation_from_present_set`,
  both ported successor-cancel tests, and the safety/wide oracles named
  under H9.
- `cargo clippy -p teloxide-core --lib -- -D warnings` — **PASS**
  (no warnings).
- `cargo clippy -p teloxide-core --lib --all-features -- -D warnings`
  — **PASS** (no warnings).
- H3 mutant (raw `pending.first()` restored over the live resolution;
  read-before-write sha256 in `target/tmp/h23569-pre-mutant.sha256`):
  `refund_recompute_wakes_live_lane_successor_behind_dead_head`
  **FAILED** as required (`next_deadline` `At(…)` vs expected
  `Immediate`, `scheduler.rs:7288`); file restored byte-identical,
  sha256 `92d87f27…cfc1` verified pre/post.
- Temporary probes (added, run, removed; `scheduler.rs` restored and
  sha-verified, no production edits remain): H2-promoted legacy
  duplicate preserved at count 2, no panic, competitor grant unaffected;
  H5 live-successor cancel leaves `stale == 0` with the `Lane` entry
  retained; H5 supersede lifecycle stale `0 → 1 → 0` (see H5 note).

accept-with-notes
