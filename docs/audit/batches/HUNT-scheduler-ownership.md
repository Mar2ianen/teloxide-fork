# HUNT — outbound scheduler ownership invariants ( analogous class, other paths )

Scope: `crates/teloxide-core/src/outbound/scheduler.rs` at HEAD `d00ee292`
(reconciled with `next 0935526e`; the only delta vs `next` in this file is
`recompute_ownerless_reservation_after_refund` + its backlink assignment and
the call from `complete`). READ-ONLY hunt: no production code was edited, no
mutants were created. Existing suite run as baseline only:
`TMPDIR=<wt>/target/tmp cargo test -p teloxide-core --lib outbound::scheduler`
— PASS, 129 passed / 0 failed / 2 ignored.

Invariants under hunt (all file:line in `scheduler.rs` unless noted):

- **FWD/BACK owner:** `Reservation.owner == Some(reference)` (`:339`, assigned
  `:1809` grant-pass Blocked arm, `:1391` refund recompute) iff the represented
  job carries `job.reservation_owner == Some(window)` (`:106`, set `:1811`,
  `:1415`). For a `Lane` reference the represented job is the current lane
  head; `reference_of` (`:1986-1992`) maps a laned candidate to `Lane(lane)`,
  an unlaned one to `Job(job)`.
- **PARKED:** `job.parked_in == Some(window)` (`:102`) iff the window's
  `Reservation.queue` (`:341`) contains the job's reference. Note the asymmetry
  built into the code: the Reserved arm sets `parked_in` only for
  `CandidateRef::Job` (`:1856-1860`); lane heads parked via a `Lane` ref never
  carry `parked_in`.
- **STALE:** `Reservation.stale` (`:342`) counts queue entries whose job died
  while parked; it is incremented in `remove_waiting` from `parked_in`
  (`:945-949`) and consumed by `compact_reservations_if_needed` (`:1878-1888`)
  and the front-drain loops (`:1531-1537`, `:1355-1361`).

"Confirmed-by-inspection" below means the pointer divergence follows
deterministically from the cited code on the given trace (severity/intent is
noted separately). "Speculative" means no external divergence could be
constructed beyond the internal pointer state.

---

## H1 — Lane-owner backlink is lost when the owning head is granted; successor re-block does not restore it (equal `until`), so cancelling or window-changing the successor never releases the old reservation

Confidence: highest. This is the same class as the fixed recompute backlink
bug, but on the natural grant path, for `Lane` owners only.

Sequence (global window cap 1 / 60 s, all `Global` scope, NORMAL, `Serial`
lane `L`; times t0, t1 = t0+61s):

1. `enqueue X` (unlaned), `grant_ready(t0) == [X]` — Global consumed.
2. `enqueue A(lane L)`, `enqueue B(lane L)`, `enqueue D`, `enqueue E`
   (unlaned). `grant_ready(t0) == []`:
   - lane head A: `Blocked{until t0+60, reserve Global}`; FWD
     `reservations[Global].owner = Lane(L)` (`:1809`), BACK
     `A.reservation_owner = Global` (`:1811`), reservation `until = t0+60`.
   - D, E: `Reserved`, queue `[Job(D), Job(E)]`, `parked_in = Global` (`:1858`).
3. `grant_ready(t1)`: `promote_blocked` pushes lane A; `promote_reservations`
   (expired) pops D from the queue and pushes it as candidate. Heap order
   (same effective, A sequence < D sequence) pops A first:
   - A `Pass` → `grant()` (`:2113`): `jobs.remove(A)` at `:2114` **discards
     A's `Job` struct including `reservation_owner`**; nobody transfers the
     backlink to successor B (`B.reservation_owner == None` since enqueue,
     `:745`). FWD owner stays `Lane(L)` — semantically now B's lane.
   - `rearm_reservations(&[Global], t1)` (`:1796` → `:1606`): queue front is
     now E (w1), so `reservation.until = t1+60` (`:1633`). Owner is **not**
     touched here (`:1632-1634` writes only `until`).
   - D popped: reservation active, `owner_is(D) == false` → `Reserved`,
     `was_promoted` → re-inserted at queue front (`:1828-1852`):
     queue `[Job(D), Job(E)]`.
4. `complete(A, Success, t1)` → lane free, B pushed as lane candidate.
5. `grant_ready(t1)`: B popped. Admission: reservation active but
   `reservation_owner_is(B)` is true (FWD `Lane(L)` == `reference_of(B)`), so
   B is exempt from `Reserved` (`:2022-2026`); Global is full (A's t1 debit)
   → `Blocked{until t1+60, reserve Global}`.
   - `release_previous_reservation_if_changed(B, Global)` (`:1800` → `:1717`):
     previous window read from **B's backlink** (`:1724-1725`) is `None` →
     early return (`:1729`). (Here it is a no-op either way — same window.)
   - Blocked arm ownership guard (`:1807`):
     `until (t1+60) > reservation.until (t1+60)` is **false** (rearm in
     step 3 set exactly A's expiry, which is also B's earliest fit) and
     `owner.is_none()` is false → the assignment block is skipped entirely:
     FWD owner remains `Lane(L)`, but the backlink assignment
     `job.reservation_owner = Some(window)` (`:1810-1812`) never runs for B.
     **Divergence: FWD `owner == Lane(L)` represents B, `B.reservation_owner
     == None`.**
6. `cancel(B, t1)` → `remove_waiting(B)` (`:933`): B's `reservation_owner`
   is `None`, so the owner-release branch (`:950-958`) never fires — unlike
   the documented contract "`owner` … when it dies the hold is released and
   the parked queue is woken immediately" (`:332-334`).

Predicted observable divergence (in-module state immediately after step 6):
`reservations` still contains `Global { owner: Lane(L), until: t1+60,
queue: [Job(D), Job(E)] }` with `D.parked_in == E.parked_in == Global`;
`snapshot().reservations == 1`; `grant_ready(t1) == []` and
`next_deadline(t1) == At(t1+60)` — a phantom reservation owned by a lane whose
only pending job was just cancelled. The correct path (release on B's death)
would remove the entry and push D/E as candidates in the same tick (D would
then re-block as `Job(D)` owner until t1+60, E re-park). End behaviour
converges at t1+60 (`promote_reservations` drains/pop), so the externally
visible effect is the phantom hold + lost immediate wake of the parked queue
until expiry, plus a wrong owner pointer for any refund in between
(`rearm_reservation_owner` would try to wake `Lane(L)` via `:1315-1329`).

Manifestation 1b — window change (same root cause, via
`release_previous_reservation_if_changed`): Global cap 1/10 s, Chat1 cap
1/120 s. A(lane, chat1) blocks with reserve=Global, D/E(chat2) park in Global.
At t0+121 A is granted (consumes Global+Chat1), D re-parks (was_promoted),
E behind it; `complete(A, Success, t0+131)` frees the lane (Global debit
expired, Chat1 debit live). B (lane successor) pops: Global fits, Chat1
doesn't → `Blocked{reserve Chat1}`. `release_previous_reservation_if_changed`
reads B's backlink `None` (`:1724-1729`) and returns **without releasing the
Global reservation**, even though FWD `reservations[Global].owner == Lane(L)`
== `reference_of(B)`. B becomes Chat1 owner (backlink overwritten to Chat1,
`:1811`); the Global entry (`owner Lane(L)`, queue `[E]`, `until` already
past) lingers, E stays parked through this pass, and E is only promoted by
the next tick's `promote_reservations` (`next_deadline` reports Immediate from
the stale `until`, `:2589-2591`). The release helper keys solely off the
candidate job's own `reservation_owner`, never off the forward
`owner == reference_of(candidate)` — that is the exact gap H1 exploits
whenever the backlink carrier changed since the FWD assignment.

Both pointers: FWD set `:1809` (A) / read `:1724-1725`, `:950-958`;
BACK set `:1811` (A, discarded `:2114`) / missing for B at `:1807-1812`;
rearm owner-untouched `:1632-1634`.

---

## H2 — Enqueueing to a lane whose head is parked duplicates the lane's queue membership (no `parked_in` backlink exists for lanes to dedup against)

Sequence (Global cap 1/60 s):

1. `enqueue X`, `grant_ready(t0) == [X]` (Global consumed).
2. `enqueue O` (unlaned), `grant_ready(t0) == []` → O `Blocked`, FWD
   `owner = Job(O)`, `until t0+60`.
3. `enqueue A(lane L)` (Serial), `grant_ready(t0) == []` → lane candidate A
   popped (`pop_candidate` clears `lane_state.in_candidate_heap`,
   `:1924`), `Reserved` → queue `[Lane(L)]` (`:1854`). A carries **no**
   `parked_in` (`:1856-1860` sets it only for `Job` refs).
4. `enqueue B(lane L)` (`Fifo`) — lane branch unconditionally calls
   `push_lane_head_candidate(L, now)` (`:769`). Its guards are only
   `has_capacity` (`:1161`), `in_blocked_heap` (`:1164`) and
   already-queued/delayed (`:1199`); there is no parked-membership check
   (the lane state has no parked flag at all). Head A is live and ready, so a
   **second representation** of the parked lane is pushed into the candidate
   heap, on top of the `Lane(L)` entry already sitting in the reservation
   queue.
5. `grant_ready(t0)`: lane candidate A pops again → `Reserved` →
   `was_promoted == false` → `queue.push_back(Lane(L))` (`:1854`) with **no
   dedup scan**. Queue is now `[Lane(L), Lane(L)]`.

The same duplicate arises via coalesce replacement of the parked lane head
(`ReplacePending` supersedes A: `remove_waiting(A)` at `:698` leaves the
`Lane(L)` queue entry in place — lane refs are never stale-marked, see H5 —
then B inherits A's lane order `:727-730` and step 4-5 repeat), and via any
enqueue to a parked lane after its head was cancelled (push drains the dead
head `:1171-1177` and candidatures the successor while the old `Lane(L)`
queue entry still represents the lane).

Predicted observable divergence: reservation queue length grows by one
duplicate `Lane(L)` per (enqueue-to-parked-lane + `grant_ready`) cycle while
the reservation stays active; `promote_reservations` pops the duplicate on a
later tick (`:1538-1568`) and pushes the then-current lane head again —
consuming that lane's queue slot twice, waking a lane successor out of its
queue turn (Bounded/OrderedStart lanes), and never counting either entry in
`stale` (H5), so `compact_reservations_if_needed` cannot reclaim them
(`:1880` requires `stale > 0`). Invariant broken: queue membership for a lane
ref is not unique — there is no lane analogue of `job.parked_in` to enforce
"at most one entry per reference", and the Reserved arm (`:1853-1860`) only
tracks it for `Job` refs.

Both pointers: queue entry created `:1854` (reference from `reference_of`
`:1990`); missing backlink: `parked_in` set gate `:1856-1860` (Job-only);
duplicate push from `:769` → `:1215-1219`, guards `:1161-1201`.

---

## H3 — `reference_weight` reads `pending.first()` for lanes, so a dead lane head with a live successor makes the refund recompute (and rearm) skip the live successor entirely

Sequence (Global cap 3/60 s, all NORMAL Global):

1. t0: `enqueue X, R, S` (unlaned w1 each), `grant_ready(t0) == [X, R, S]`
   (3/3 consumed; R, S stay in flight as later refund holders).
2. `enqueue O` (unlaned w2), `grant_ready(t0) == []` → O blocked,
   FWD `owner = Job(O)`, `until t0+60`, `O.reservation_owner = Global`.
3. `enqueue Y(lane L, w1)`, `enqueue Z(lane L, w1)`;
   `grant_ready(t0) == []` → Y `Reserved`, queue `[Lane(L)]` (Y parked via
   lane ref, `pending = [(0,Y),(1,Z)]`).
4. `cancel(Y, t0)`: parked lane head dies. `remove_waiting`: `parked_in` is
   `None` → no stale increment (`:945-949`); lane not blocked → no
   `push_lane_head_candidate` call (`:968-1001` lane branch only fires on
   `in_blocked_heap`), so `pending.first()` is now the **dead** Y entry and
   Z (live successor) sits behind it. No reservation release (Y was not the
   owner).
5. `complete(R, NoRequest, t0+10)` → refund: `rearm_reservation_owner`
   wakes O (alive owner, `:1301-1313`); recompute skips (owner alive,
   `:1349-1351`). `cancel` already done; order the cancels/refunds as:
   refund R, refund X (t0+20, wakes O again), **then** `cancel(Y)` — same
   pending state.
6. `grant_ready(t0+20)`: O pops (owner-exempt), Global fits (X,R refunded,
   S w1 + O w2 = 3/3) → O granted. `jobs.remove(O)` discards its backlink;
   FWD `owner = Job(O)` (dead), `until` still t0+60.
   `rearm_reservations(Global)`: queue front `Lane(L)`,
   `reference_weight(Lane(L))` → `pending.first()` = dead Y → `None`
   (`:2639-2643`) → `continue` (`:1612-1614`): `until` unchanged.
7. `complete(S, NoRequest, t0+20)` → refund of the last live debit:
   - `rearm_reservation_owner(Global)`: owner `Job(O)` is gone from `jobs`
     → Job branch `rearm == false` (`:1302-1313`).
   - `recompute_ownerless_reservation_after_refund(Global)` (`:1341`):
     `owner_gone == true` (dead Job, `:1343-1346`); dead-front drop loop
     keeps `Lane(L)` because `reference_alive(Lane)` is true via Z
     (`:1355-1359`, `:2624-2626`); `head_ref = Lane(L)`; then
     `reference_weight(head_ref)` again hits dead `pending.first()` → `None`
     → **early return** (`:1368-1370`). The FWD assignment
     `reservation.owner = Some(head_ref)` (`:1391`) and the backlink
     assignment (`:1415`) never run — note the head-job resolution further
     down (`:1406-1411`) *does* use `find_map` over live pending jobs and
     would have found Z; only the earlier weight gate uses `.first()`.

Predicted observable divergence: after step 7, `grant_ready(t0+20) == []`
(capacity is actually free: S refunded, used = O's w2 of 3, Z w1 fits) and
`next_deadline(t0+20) == At(t0+60)` (stale reservation `until`, `:2590`),
owner still the dead `Job(O)`, Z has no backlink and is not a candidate.
Z only grants at t0+60 when `promote_reservations` resolves the lane via
`find_map` (`:1558-1562`) — the one consumer that skips dead heads correctly.
Bounded lost wakeup (delay until the stale expiry), same shape as the old
B3R-08 F4 residual but through the lane head, surviving the new recompute
because its front-drop loop uses `reference_alive` (successor-aware) while
its weight lookup uses `pending.first()` (not successor-aware). The identical
flaw in `rearm_reservations` (`:1611-1614`) is what left `until` stale already
in step 6.

Both pointers: FWD owner stuck at `:1809` (O) / skipped assignment `:1391`;
BACK missing at `:1415`; weight source `:2639-2643` vs correct resolution
`:1406-1411` and `:1558-1562`.

---

## H4 — Coalesce-superseding a lane owner head releases the hold, unlike granting it (lane-ref ownership does not survive replacement, only grant)

Sequence (Global cap 4/60 s; trace shape from the B3 owner-release review):

1. `enqueue a` (unlaned w2, `ReplacePending` not needed), `grant_ready(t0)
   == [a]` — residual 2.
2. `enqueue j1(lane L, w3, ReplacePending{user_key: 9})`,
   `grant_ready(t0) == []` → j1 `Blocked{reserve Global}`, FWD
   `owner = Lane(L)` (`:1809`), `j1.reservation_owner = Global` (`:1811`).
3. `enqueue p` (unlaned w2, HIGHEST), `grant_ready(t0) == []` → p fits the
   residual capacity but is `Reserved`-parked behind j1's hold,
   queue `[Job(p)]`.
4. `enqueue j2(lane L, w3, ReplacePending{user_key: 9})` — same slot, same
   weight (passes the `:687` check): supersede path calls
   `remove_waiting(j1, now)` (`:698`) **before j2 exists**. j1 carries the
   backlink, so `release_reservation(Global, Lane(L))` fires (`:950-958`):
   the whole reservation is removed (`:907`) and p is pushed as a candidate
   (`:916`). Only then is j2 inserted (inherits j1's sequence `:691`,
   lane order `:697/:727-730`, ready_at `:696/:721`; fresh
   `reservation_owner = None`, `:745`) and pushed as lane head (`:769`).
5. `grant_ready(t0)`: heap order pops p (HIGHEST) before j2 (NORMAL).
   p is no longer `Reserved` (reservation gone) and fits the residual 2 →
   **p grants**, consuming the capacity j2 needed; j2 re-blocks and creates
   a fresh reservation.

Contrast with the grant path for the same lane ownership: when j1 is
*granted* instead of superseded, `grant()` leaves FWD `owner = Lane(L)`
in place, `rearm_reservations` re-paces `until` (`:1633`), and the successor
head inherits the owner's exemption and protection (the behaviour verified
as correct in B3R08 F5(b)). Supersede destroys that protection even though
the owner *reference* (`Lane(L)`) is still alive through j2 — `reference_alive`
would be true before and after. For `Job` owners "owner died → release" is
the documented contract (`:332-334`); for a `Lane` ref the candidate that
died (j1) and the candidate that owns (the lane, now j2) are different
things, and the two head-replacement paths (grant vs supersede) treat them
oppositely.

Predicted observable divergence: p (parked newer traffic) overtakes the
replacement lane head j2 and consumes the residual window; j2's anti-
starvation hold is lost for this cycle. Mechanism is deterministic;
whether it is a *defect* vs intended "superseded candidate = dead owner"
semantics is the maintainer's call — ranked below H1–H3 for that reason.

Both pointers: FWD `Lane(L)` set `:1809`, released via BACK-carrier
construction `:951-954` → `:958`, removal `:907`; j2 fresh BACK `None`
`:745`, lane-order/sequence inheritance `:691-697`.

---

## H5 — `Reservation.stale` is never incremented for parked lane refs (stale accounting gates on the Job-only `parked_in`)

Sequence: Global cap 1/60 s. X granted; O (unlaned) blocks as owner;
A(lane L) parks (queue `[Lane(L)]`, step 3 of H2). Then
`cancel(A, t0)` (successor B pending behind A, or A last in lane):

- `remove_waiting(A)`: `A.parked_in == None` (lane refs never set it,
  `:1856-1860`) → the stale increment at `:945-949` does not fire.
- The `Lane(L)` queue entry stays. If B lives, the entry is "alive" and now
  represents B (intended); if A was the last lane job, the entry is dead
  (`reference_alive == false`) but `stale` still does not count it.
- `compact_reservations_if_needed` requires `stale > 0 && stale*2 >= len`
  (`:1880`) — a queue of dead/duplicate lane refs (compounded by H2) with
  `stale == 0` is **never** compacted while the reservation lives; dead lane
  refs behind a live front survive every rearm (rearm only reads the front,
  `:1611`) and are only dropped when they reach the front at expiry
  (`:1531-1537`). Worse, that front-drain decrements `stale` with
  `saturating_sub(1)` for *any* dead front (`:1536`, same pattern in the
  recompute `:1360`), including lane fronts that never contributed an
  increment — it can eat the count contributed by a genuinely stale `Job`
  entry behind it, further delaying compaction. The dead lane's
  `LaneState` also lingers in `lanes` (pending contains the dead entry, so
  `is_idle` is false) until some push drains it (`:1171-1177`).

Predicted observable divergence: unbounded-in-principle growth of a hot
reservation queue under lane churn (create lane → park → cancel last job →
repeat, each cycle leaving one dead `Lane` ref behind a live front), i.e.
exactly the growth `compact_reservations_if_needed` exists to prevent
(`:1875-1877` doc), defeated because the accounting input is Job-only.
Bounded in practice by reservation expiry + front-drain at promotion.

Both pointers: stale increment gate `:945-949` on `parked_in` (`:102`); set
site Job-only `:1856-1860`; decrement sites `:1536`, `:1360`; compaction
gate `:1880`.

---

## H6 — `rearm_reference` for `Lane` refs does not clear the head job's `reservation_owner` on `set_limits`/`set_class_limits`

Sequence: A(lane L head) is reservation owner (`owner = Lane(L)` `:1809`,
`A.reservation_owner = Global` `:1811`), D parked. `set_limits(...)`
(`:2329`) → `rearm_blocked_and_parked(now)` (`:2401`): the blocked heap is
taken and the whole `reservations` map is dropped (`:2408-2413`), so every
FWD pointer vanishes. Re-arming a blocked `Job` ref clears both flags
(`in_blocked_heap`, `parked_in`, `reservation_owner = None`, `:2421-2425`).
Re-arming the blocked `Lane(L)` ref only clears `lane_state.in_blocked_heap`
and re-pushes the lane head (`:2428-2432`) — **A's `reservation_owner`
remains `Some(Global)` with no forward reservation behind it**.

Predicted observable divergence: BACK-without-FWD divergence persists until
A re-blocks (`release_previous_reservation_if_changed` clears it at
`:1731-1735` after a no-op guarded release), is granted (struct discarded,
`:2114`), or dies (`remove_waiting` release attempt `:958` no-ops against
the absent/mismatched FWD via the guard at `:903-905`). No wrong grant was
constructed from this alone: `release_reservation`'s owner-equality guard
makes the stale backlink inert, and admission keys off FWD
(`reservation_owner_is`, `:2106-2111`), not the backlink. Internal-invariant
break only, but it is exactly the `owner <-> reservation_owner` pairing the
fixed recompute bug violated, on the settings-update path (also reachable
via `set_class_limits` → same helper, `:2500`).

Both pointers: FWD dropped wholesale `:2408`; BACK set `:1811`, cleared for
Job refs `:2424`, not cleared for Lane refs `:2428-2432`.

---

## H7 — Owner steal in the Blocked arm overwrites FWD `owner` without clearing the loser's backlink

Sequence: reservation W exists with `until = T`, owner O (Job, or lane head
of L1) blocked until ≤ T. After T (expired but retained — active holds
cannot be stolen because admission returns `Reserved` for non-owners,
`:2022-2026`), a higher-priority candidate C pops first in a `grant_ready`
pass and re-blocks on W with `until_C > T`:

- `release_previous_reservation_if_changed(C, W)` (`:1800`): C's previous
  backlink is some other window or `None` — O is never touched.
- Ownership guard `until_C > reservation.until` (`:1807`) true →
  `reservation.owner = Job(C)` (`:1809`), `C.reservation_owner = W`
  (`:1811`). **O's `reservation_owner` still equals `W`** — no clearing of
  the previous owner anywhere in `:1802-1814`.
- O (still pending, now a candidate in the same pass) pops later:
  reservation active, `owner_is(O) == false` → `Reserved`-parked. The loser
  now simultaneously carries `parked_in = W` (Job case, `:1858`) and the
  stale `reservation_owner = W` while FWD owner is C.

Predicted observable divergence: purely internal while O lives — O's cancel
release attempt (`:950-958`) is a guarded no-op (`:903-905`, owner mismatch),
so C's hold is correctly *not* released; O's window-change re-block clears
the stale backlink (`:1731-1735`), and O's death/grant discards it. No lost
wakeup or phantom release constructed; listed because the FWD↔BACK pairing
is broken for the loser's whole pending lifetime and any future consumer
that trusts the backlink without the FWD guard (as `remove_waiting`'s
construction at `:951-954` almost does) would inherit the bug.

Both pointers: FWD overwrite `:1809`; BACK set for C `:1811`; loser BACK
stale from its own earlier `:1811`; guard that saves it `:903-905`.

---

## H8 — After a `Job` owner is granted, `rearm_reservations` keeps the dead owner and transfers no backlink to the successor (external effect speculative)

Sequence: O (unlaned) owns Global (`owner = Job(O)`, BACK on O); D, E park.
At expiry O is granted (`:2114` discards O and its backlink).
`rearm_reservations(&[Global])` (`:1796`) sets `until` from queue front E
(`:1632-1634`) and leaves `owner = Job(O)` — a dead reference — in the map,
with D/E carrying `parked_in` only. The successor backlink is only ever
created later by (a) the refund recompute on a *refund* (`:1391/:1415`, our
fix — not on natural expiry), (b) the successor re-blocking and winning the
`:1807` guard, or (c) never, if the successor keeps being `Reserved`-
reparked behind the rearm-extended `until`.

Predicted observable divergence: none constructed beyond the internal state
(`owner` dead, no successor BACK) — the promote→Reserved-repark cycle
(`:1828-1852`) paces the queue correctly without an owner backlink, and
admission's FWD check (`:2106-2111`) treats the dead owner as "someone
else", which is the safe direction. The one place this *would* bite is a
refund arriving while the successor is merely parked: that path is now
covered by `recompute_ownerless_reservation_after_refund` for `Job` fronts
(except the lane-weight flaw H3). Hence speculative: the divergence is real
in the pointer graph, but every observable consequence found traces back to
H1/H3 rather than to this persistence itself.

Both pointers: FWD `Job(O)` set `:1809`, survives grant `:2114` (owner not
written in `rearm_reservations` `:1632-1634`); BACK discarded with O at
`:2114`, successor BACK never set at `:1811` (guard) nor `:1415` (no refund).

---

## H9 — Recompute successor-owner is simultaneously queue front and owner; cancelling it self-wakes the dying job/lane head before removal

Sequence: refund recompute assigns the live queue front S as owner
(FWD `:1391`, BACK `:1415`) but S **remains in the queue** (the recompute
never pops it; for a `Job` front `S.parked_in == W` also remains) — the only
state where owner ∈ queue, whereas the grant-pass owner is in the blocked
heap, never the queue. `cancel(S)` before the next `grant_ready`:

- `remove_waiting(S)`: `parked_in` branch increments `reservation.stale`
  (`:947`); `reservation_owner` branch calls `release_reservation(W, S)`
  (`:950-958`) **before** `jobs.remove(S)` (`:961`).
- `release_reservation` iterates the queue (`:908-917`), which still
  contains S's own reference: it clears S's `parked_in` and calls
  `push_reference(S)` → `push_job_candidate(S)` (`:1579`) while S is still
  in `jobs` — a spurious candidate-heap entry for a dying job (lane variant:
  `push_lane_head_candidate` for the still-live dying head). Then S is
  removed; the entry is counted stale only when popped (`:1899`).

Predicted observable divergence: transiently inflated `snapshot().candidates`
between the cancel and the next `grant_ready`, plus one
`stale_candidates += 1` at pop (the `had_candidate_entry` snapshot at `:937`
predates the self-push, so no double count at cancel time). Self-healing —
the lane variant re-keys to the successor at pop (`:1928-1968`) — so impact
is accounting churn, not a lost/duplicated grant. Listed for completeness
of the analogous class (release path mutating the dying job's heap flags).

Both pointers: FWD/BACK set `:1391/:1415` with queue membership retained
`:341`; self-push `:908-917` → `:1579/:1580` before removal `:961`.

---

## Checked and found consistent (no candidate)

- **Cancel of a lane owner via `remove_waiting` construction matches the
  grant-pass assignment** when the backlink carrier is the current head:
  grant-pass `reference_of` (`:1986-1992`, used at `:1809`) and
  `remove_waiting`'s reconstruction from `job_struct.meta.lane`
  (`:938`, `:951-954`) both produce `Lane(lane)` for the same lane; the
  backlink is set on exactly `candidate.job`, the head at Blocked time
  (`:1810-1812`). All mismatches above come from head *changes* after that
  assignment (grant H1, steal H7, set_limits H6), not from the construction.
- **Lane head cancel/supersede with backlink present**: release fires
  (`:950-958`), queue wakes (`:916`), successor gets a fresh blocked wake
  node with generation bump (`:968-991`) or the lane flag is cleared when no
  successor survives (`:992-1000`). Correct.
- **`release_previous_reservation_if_changed` with the backlink present**
  (Job owner moving windows, e.g. the cross-window refund re-block test):
  old hold released and queue woken (`:1730`), backlink cleared (`:1733`),
  new owner assigned only behind the `:1807` guard. Correct — H1's gap is
  specifically the `previous == None` early return at `:1729` when FWD
  ownership exists without a backlink.
- **`promote_reservations` with a live owner and a dead lane queue-head**:
  drains only truly dead refs (`:1531-1537`); a lane ref with a live
  successor is popped and resolved via first-live `find_map` (`:1558-1562`),
  and `push_lane_head_candidate` drains the dead head entry (`:1171-1177`).
  The `promoted` tuple carries the successor job id, so the Reserved
  re-park matching (`:1824-1826`) works. Correct — the broken consumers are
  the weight-based ones (H3), which use `pending.first()`.
- **Owner-granted `Job` successor pacing** (H8): dead FWD owner is inert;
  no lost wakeup constructed outside H3's refund path.
- `grant()` lane-head `pop_first` (`:2119`) is consistent because
  `pop_candidate` drains dead lane heads before returning (`:1928-1934`).

Final line: 8 confirmed-by-inspection / 1 speculative candidates.
