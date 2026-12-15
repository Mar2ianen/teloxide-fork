# HUNT D7 fix review — commit ce823850 (InMem per-key tx validation)

Subject: `ce82385013b45ce30f02184c42412699dbeeccdd` ("fix(storage): hunt D7 —
per-key InMem tx commit validation"), worktree
`/home/chechulin/Projects/teloxide-audit-wt`. Context:
`docs/audit/batches/HUNT-storage-conformance.md` §D7,
`docs/audit/defects.md` HUNT-D7D10. Review started at HEAD `ce823850`
(verified `git log --oneline -1` and a clean `v2.rs`); during the review a
concurrent session advanced HEAD to `0dc56e7b` (unrelated docs commit).
`ce823850` remains an ancestor and `git diff ce823850 HEAD --
crates/teloxide-storage/src/v2.rs` is empty, so all runs below are against
the reviewed `v2.rs` content.

## Verdict

**accept-with-notes**

No blocking defect was found. The slow path is a sound per-written-key
validation (entry `version+value`, lease `fencing+deadline+released`)
applied in two phases — validate everything, then insert — so disjoint
writes merge, written-key conflicts fail with nothing applied, and empty
commits poison nobody. The three new pins kill a restored global-only
mutant, all pre-existing pins survive, and the full specified suite is
53/53 with clippy clean in both feature combinations. Notes below are
coverage/efficiency observations, not correctness defects; residual
cross-backend unification stays an open conformance decision exactly as
`defects.md` HUNT-D7D10 records ("PARTIALLY FIXED").

## Findings

### 1. Per-key diff covers every write; no map-removal path exists

- Dirty detection (`v2.rs:1139-1170`) compares the complete structs:
  `InMemEntry { value, version }` by both fields and
  `InMemLease { fencing, deadline, released }` by all three fields. No
  field is omitted. Entry `version` is monotonically incremented by every
  successful entry mutation and never reset, so external ABA
  (delete+recreate with identical bytes) still differs from base — probed
  explicitly (see Test runs, ephemeral probe 5).
- The diff iterates the *working* map, which is sound only if keys can
  never leave it. Audited every mutating path used by `InMemTx`
  (`v2.rs:1216-1398`, all delegating to the shared helpers at
  `v2.rs:696-840`): `put` → `mem_put` (insert-or-bump),
  `remove`/`remove_if_version` → tombstone (`value=None`, version bump),
  `insert_if_absent` → insert-or-bump, `replace_if_version` → bump,
  `acquire` → `leases.insert` (replace with new fencing),
  `renew` → deadline assign, `release` → `released=true` tombstone
  (D1 semantics). A grep for `entries.remove`/`leases.remove`/`retain`/
  `clear`/`drain`/`swap_remove` over `v2.rs` finds none; the only map
  replacement is `std::mem::take` inside commit itself. Failed/no-op ops
  (`Changed`, `Existing`, `acquire=None`, `renew/release=false`,
  remove-absent) mutate nothing and create no spurious entry
  (`mem_observe`/`get` are read-only), so they correctly produce no
  dirty keys.
- Consequence for the "renew-to-identical-deadline" corner: leases have
  no version counter besides fencing, so a renewal that reproduces the
  exact base `deadline` would not register as dirty. That is semantically
  harmless — the retained live value then equals the working value for
  that key, so dropping it changes nothing. Acquire/release always move
  fencing/`released`, so they are always detected. Non-finding.

### 2. Merge-only-dirty application is atomic by construction

- Validation loops (`v2.rs:1151-1170`) only collect `dirty_entries` /
  `dirty_leases` vectors; the first live-vs-base mismatch returns
  `Err(VersionConflict)` before any insertion. The single insertion/bump
  block (`v2.rs:1171-1180`) runs only after *both* loops complete.
  Partial application on a second error is therefore impossible by
  construction, regardless of `HashMap` iteration order, and the
  entry+lease cross-map case is covered by the same two-phase order.
- Only dirty keys are inserted into live state; non-dirty keys keep their
  live (possibly externally updated) values, so disjoint external writes
  merge instead of being overwritten by the stale snapshot. The whole
  commit holds the snapshot lock and then the state lock
  (`v2.rs:1124-1125`), so no external mutation can interleave between
  validation and application; `finished` is set before locking, so
  escaped tx ops cannot mutate the snapshot mid-commit.
- Ephemeral probes confirmed the unpinned arms: multi-key tx with the
  second key externally changed applies nothing; entry-valid +
  lease-conflicting tx applies nothing (external lease stays live, tx
  lease release correctly `false`).

### 3. Generation bump discipline

- Slow path bumps `generation` iff `applied_any` (non-empty dirty set);
  empty/read-only/no-op commits apply nothing and bump nothing
  (`v2.rs:1171-1180`). Every dirty entry/lease differs from base by
  construction, so a bump-on-apply always marks a real live change,
  preserving the invariant "generation unchanged ⟺ live == base" that
  the fast path relies on. (All autocommit mutators bump exactly on real
  change — `put` always, `remove`/`insert`/CAS on `Applied`/`Inserted`,
  lease ops on success — including one benign spurious bump: repeat
  `release` of an already-released lease returns `true` and bumps
  without changing state, which merely diverts siblings to the correct
  slow path.)
- Fast path still bumps unconditionally, including for an empty tx at
  unchanged generation (`v2.rs:1126-1131`). The commit message's claim
  checks out: the bump no longer poisons anyone, because a sibling begun
  before it now takes the slow path and merges per-key (pinned by
  `empty_tx_commit_does_not_poison_sibling_tx`, whose empty commit itself
  goes through the fast path and forces the sibling onto the slow path).
  The empty fast-path bump is vestigial but harmless — worst case it
  costs siblings the fast path. For dirty fast-path commits the bump is
  load-bearing (prevents a pre-dirty sibling from fast-path overwriting
  merged state). Non-finding, minor efficiency note only.

### 4. Pins retained and added

- Existing: `tx_commit_conflicts_when_storage_changed_since_begin`
  (same-key entry conflict still `Err`, external value preserved),
  `tx_cas_within_snapshot`, `tx_lease_capabilities_match_expiry_and_fencing`
  (acquire/renew/release/expiry inside tx),
  `tx_commit_applies_atomically_and_rollback_discards`,
  `tx_op_created_before_rollback_fails_after_rollback` (write+read
  escaped futures and owner-drop variant) — all pass unchanged.
- Coverage notes (non-blocking): no *permanent* pin covers (a) multi-key
  or entry+lease atomicity when the second dirty key conflicts,
  (b) lease same-key conflict at commit, or (c) slow-path merges for
  `remove`/`remove_if_version`/`insert_if_absent`/`replace_if_version`/
  `renew`/`release` (permanent slow-path pins cover only `put` and
  `acquire`). All arms were exercised by ephemeral probes below and
  passed; adding one multi-key atomicity pin permanently is recommended,
  highest value first.
- Efficiency note (non-blocking): `begin()` now clones entries/leases
  twice (snapshot + base, `v2.rs:1105-1111`), doubling per-tx copy cost
  versus the pre-fix single snapshot. Acceptable for the InMem backend's
  simplicity trade-off; no measurement was recorded in the commit.

### 5. Scope honesty

The change is correctly scoped to InMem (D7) plus trait-doc text
(`v2.rs:629-637`) stating per-backend isolation. `defects.md`
HUNT-D7D10 says "PARTIALLY FIXED … Remaining cross-backend outcome
unification … is still a conformance-contract decision", matching
§D7–D10; nothing in the commit overclaims unification for PG READ
COMMITTED, SQLite/Turso-WAL blocking, or Turso-MVCC doom.

## Test runs

All cargo invocations with `TMPDIR=$PWD/target/tmp`, worktree
`/home/chechulin/Projects/teloxide-audit-wt`.

| Run | Command | Result |
|---|---|---|
| Baseline suite | `cargo test -p teloxide-storage --features sqlite-storage-nativetls,turso-storage,postgres-storage-nativetls,redis-storage --lib` | PASS — 53 passed, 0 failed, 3 ignored (live PG/Redis contract tests) |
| Clippy all-features | `cargo clippy -p teloxide-storage --all-features --lib --tests -- -D warnings` | PASS — clean |
| Clippy no-default | `cargo clippy -p teloxide-storage --no-default-features --lib --tests -- -D warnings` | PASS — clean |
| Global-only mutant | slow path replaced by unconditional `Err(VersionConflict)` on generation mismatch; same suite command | KILLED as required — exactly the 3 new pins failed (`tx_disjoint_external_put_does_not_conflict_commit`, `empty_tx_commit_does_not_poison_sibling_tx`, `tx_lease_disjoint_external_put_does_not_conflict_commit`), 50 passed, 3 ignored; pre-existing same-key pin still passed |
| Ephemeral probes (added, run, reverted) | `cargo test … --lib probe_` — 5 probes: multi-key second-conflict atomicity, entry+lease same-key-conflict atomicity, slow `remove`+CAS+`insert_if_absent`+`renew` merge, slow `remove_if_version`+`release` merge, same-bytes external put (ABA) still conflicts | PASS — 5/5 |
| Post-restore suite | same suite command after restoring `v2.rs` | PASS — 53 passed, 0 failed, 3 ignored |

Mutant/probe hygiene: `v2.rs` was backed up to
`target/tmp/v2.rs.ce823850.bak` before mutation (sha256
`3423bb48933f50d18773c913333857a2635e5fad0eadd496c4b604815d75c2bb`,
matching the pre-mutant file; `git status` clean for the file). After
each experiment the backup was copied back and the sha256 re-verified
identical; final `git diff` on production sources is empty (the
pre-existing untracked `scripts/audit_inventory.py` was present before
this review and left untouched). No commit was made and no production
change was left in place.
