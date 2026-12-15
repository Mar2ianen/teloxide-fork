# Independent review: mutation batch 2 (5d6e6f6c) + IR-tag InputMedia (2d0641a9)

Reviewed commits: `5d6e6f6c` ("test(outbound): mutation batch 2 —
fairness/liveness/conservation 8/8", parent `6a6276b9`) adds the C3
pin in the `scheduler.rs` test module and
`docs/audit/batches/HUNT-mutation-scheduler2.md`) and `2d0641a9`
("test(core): IR wire differential — InputMedia variant tags vs
pinned IR defaults", adds one test in
`crates/teloxide-core/src/types/input_media.rs`). HEAD verified
`2d0641a9`. Pre-review cleanliness: `scheduler.rs` sha256
`723c8cce…0249`, `outbound/scheduler/window.rs` `54255134…9fe`,
`input_media.rs` `050cf3d7…55a`, all clean. One pre-existing
untracked file (`scripts/audit_inventory.py`), untouched. Both
commits are test/doc only; no production semantics in either diff.

## Verdict

accept-with-notes

The sampled batch-2 kills reproduce exactly under my own mutants
(L1, C1), the C3 pin honestly pins both legs of the carry-over
(blocking debit and refund-by-job after rebuild), F3's
killed-by-hang classification is corroborated by standalone
assertion failures and the hanging test is now identified, and the
InputMedia pin is complete against the IR elements I read
independently from `bot_api_ir.json`, with my rename mutant killed
by the pin. Notes: the hanging F3 test was not named in the batch
doc (identified here), the commit-message rationale for excluding
ChatMember/InlineQueryResult is imprecise (F6), and F1/F2/L2/C2
were not re-executed in this review (F7). None blocks a test-only
commit.

## Findings

### F1 (verified): L1 and C1 reproduce with my own variants

- **L1 next_deadline-ignores-blocked (my variant):** deleted the
  blocked-heap consideration in `next_deadline`
  (`scheduler.rs:2810-2812`, the `blocked.peek().filter(!permanent)`
  arm). Suite: 145 passed, **1 failed** — exactly the claimed
  `permanent_block_does_not_hide_later_finite_deadline`
  (`ExternalEvent` vs `At(finite_deadline)`). Restored byte-identical.
- **C1 refund-noop (my variant):** made
  `RollingWindow::refund` (`window.rs:65`) return `false`
  immediately. Suite: 122 passed, 24 failed, including all three
  claimed killers (`bounded_model_priority_fifo_cancel_and_refund`,
  `blocked_arm_restores_owner_backlink_on_equal_until`,
  `class_chat_window_is_removed_on_idle_refund_completion`). The
  batch table lists first failures only, so the longer list is
  consistent. Restored byte-identical.

### F2 (verified): C3 pin is honest on both legs; carry-over-drop mutant kills it uniquely

My mutant dropped the global carry-over loop in `set_limits`
(`scheduler.rs:2584-2586`): 145 passed, **1 failed** — exactly
`set_limits_rebuild_preserves_inflight_global_debit`, panicking at
the "carried-over in-flight debit must still block" assert
(`scheduler.rs:7711`). The batch's "unique" claim holds.

Trace of the pin against source, to exclude alternative
explanations for its second leg:

1. `limits(1)` capacity-1 global window; `x` granted at `t0`
   consumes `(t0, 1, Some(x))`. `set_limits(limits(1), t0)`
   collects that event (`collect_events`, longest window after
   prune) and re-inserts it via
   `insert_at(now=t0, at=t0, weight=1, job=Some(x))`
   (`window.rs:199-206`): `at > t0-1s` cutoff, so the triple is
   inserted unchanged, `used=1`.
2. `y` (global scope) cannot be granted: `1+1 > capacity 1`.
   Chat/class refund branches in `complete` (`scheduler.rs:2454-2487`)
   are inapplicable (global scope, no chat key; no class windows
   in `limits(1)`), and no time passes (all instants are `t0`), so
   neither expiry/prune nor any other window family can free the
   slot.
3. `complete(x, NoRequest, t0, t0)` takes the in-flight weight,
   calls `global_windows.refund(now, x, 1)` (`scheduler.rs:2451`)
   → `RollingWindow::refund` finds the entry by
   `owner == Some(job) && debited == weight` (`window.rs:67-78`),
   removes it, `used` 1→0; `y` is then granted exactly.

To prove the second leg is not vacuous I also ran a
`insert_at(now, at, weight, None)` variant (debit preserved, job
identity dropped): the pin passes the blocking assert but fails
at `scheduler.rs:7721` (`left: [], right: [JobId(1)]`) — the
refund leg specifically pins job preservation in the carry-over.
Restored byte-identical after both variants.

### F3 (verified, with identification): F3 killed-by-hang is acceptable; hanging test identified

My mutant zeroed the aging boost in `effective_priority`
(`scheduler.rs:450`, `let boost = 0;`).

- Full suite, `--test-threads=1`, `timeout -k 5s 120s`: exit 124.
  37 ok, two failures before the hang
  (`aging_prevents_background_starvation`,
  `compaction_resets_stale_counter_without_retriggering` — two of
  the three named killers), and the last started test line is
  `delayed_lane_head_blocks_later_lane_jobs …` with no result.
- That test alone under the same mutant (`timeout 30s`): exit
  124, no result — **the hanging test is
  `outbound::scheduler::tests::delayed_lane_head_blocks_later_lane_jobs`**.
  The batch doc explicitly did not isolate it; it is named here.
- The third named killer,
  `hot_latest_wins_slot_keeps_its_scheduling_age`, fails fast
  standalone under the mutant (panic `scheduler.rs:3796`), so it
  is a genuine killer reachable after the hang point in
  single-threaded order only if the hang is removed; in the
  author's parallel run it was observable as a first failure.

Mechanism: in `promote_aging`'s Lane arm (`scheduler.rs:1199-1210`),
when the recomputed effective priority does not exceed the lane's
`candidate_effective`, the event is re-armed via `schedule_aging`
at `ready_at + quantum` — already in the past for this test
(`t0+1s` event vs `now=t0+5s`) — so it pops again immediately and
forever when the boost never materializes. The Job arm
(`scheduler.rs:1174-1175`) simply continues. This is a
mutant-induced spin (boost is zero by construction here); whether
any baseline-valid policy can present `effective <=
candidate_effective` at a past event for a lane head is a separate
question this review did not settle, and no baseline hang is
claimed.

Classification assessment: killed-by-hang is acceptable here
because the kill does not rest on the timeout alone — the same
mutant produces assertion failures in three named tests (two
observed in the threads=1 prefix, one standalone). A hang-only
kill with no failing assertion would be weaker evidence (it can
also indicate a mutant that breaks test infrastructure); that is
not the case here. Orphaned test processes after each `timeout`
were checked and killed (`pkill`, `ps` clean).

### F4 (verified): InputMedia pin is complete vs the pinned IR; my rename mutant is killed by the pin

Independent read of `crates/teloxide-core/src/codegen/bot_api_ir.json`
(`source.api_version = 10.5.0`, `html_sha256` pinned at line
55997): the `InputMedia` union has exactly 6 elements, and each
element object's `type` field default is: Animation→`animation`,
Audio→`audio`, Document→`document`, LivePhoto→`live_photo`,
Photo→`photo`, Video→`video`. The Rust enum
(`input_media.rs:83-92`) has the same 6 variants under
`#[serde(tag = "type")] #[serde(rename_all = "snake_case")]`,
producing the same strings. The pin derives its expected map from
the IR at test time (count asserted `== 6`, duplicate element
asserted absent) and compares each variant's serialized `type`
tag; it hardcodes no tag strings.

My mutant added `#[serde(rename = "anim")]` to the `Animation`
variant: `types::input_media` run 8 passed, 2 failed —
`variant_tags_match_pinned_ir_defaults` panicked with
`Some("anim")` vs `Some("animation")` (`input_media.rs:1107`),
alongside the pre-existing `animation_serialize`. Restored
byte-identical (sha256 `050cf3d7…55a`).

Minor completeness note (not a defect): the variant list in the
pin is hand-written, so a Rust-only enum addition (IR unchanged)
would not be caught by enumeration; IR-side growth is caught by
the `expected.len() == 6` assert. This matches the tier of the
earlier MessageEntityKind pin reviewed in 6a6276b9.

### F5 (checked): batch-doc baselines and diff hygiene

The truncated baseline hashes in `HUNT-mutation-scheduler2.md:4`
match the parent blobs exactly (`scheduler.rs` pre-pin
`243210565270…`, `window.rs` `54255134cb11…` — the latter
unchanged at HEAD). `git diff --check` on 5d6e6f6c flags only a
new blank line at EOF of the batch doc (cosmetic, line 26);
2d0641a9 is clean.

### F6 (note): ChatMember/InlineQueryResult exclusion — scope is conscious, commit rationale is imprecise

The 2d0641a9 message says those tags "are struct-field defaults
rather than enum tags". Verified against source, that contrast is
imprecise on the Rust side: `ChatMemberKind` is an internally
tagged enum (`#[serde(tag = "status")]`, flattened into
`ChatMember`, `chat_member.rs:18,25`) with renames `creator` /
`kicked` (`:27,33`), and `InlineQueryResult` is tagged both as
the public enum (`#[serde(tag = "type")]`,
`inline_query_result.rs:20`) and as the raw wire enum
(`:197`, reached via `#[serde(from = raw, into = raw)]` at `:23`).
On the IR side the discriminators are indeed field defaults on
each element object — but so are InputMedia's, so that does not
distinguish them.

The real structural reasons a 1:1 pin does not transfer, which do
justify the scope: (a) ChatMember's tag field is `status`, with
flattening and two non-mechanical renames; (b) InlineQueryResult
has 20 IR elements collapsing onto 13 wire tags — cached and
non-cached pairs share a `type` via the untagged `*Kind` enums
(`inline_query_result.rs:139-193`), so an element→variant map
needs grouping logic a naive enumeration cannot express. It is
true that the current pin does not cover either union (it looks
up only the `InputMedia` IR object). Existing partial coverage:
`schema_check` shape entries exist for `ChatMember`
(`rust_types_check_tests.rs:1052`) and `InlineQueryResult`
(`:2375`), with the `ChatMember*` element objects excepted as
checked via `ChatMember` (`rust_types_check_codegen.rs:1360-1365`);
ChatMember unit tests cover deserialization of administrator and
restricted only. The residual gap (serialized `status` renames,
InlineQueryResult tag grouping) is consciously scoped out by the
commit; recording it as a follow-up candidate would be more
accurate than the struct-field-defaults rationale.

### F7 (note): evidence tiers in the 8/8 headline

Per task scope I re-executed L1, C1, C3 (both variants), F3, and
the IR rename, but not F1/F2/L2/C2; those kills rest on the batch
doc's table (which discloses the C2 anchor fix and the
C3-survivor-then-pin history, and the F3 hang tier). The headline
"8/8" therefore mixes one hang-tier kill (F3, corroborated per
F3 above) with assertion kills. Acceptable for a hunt record with
the disclosures present; a future batch should record
anchor+replacement per mutant (as in review 255c6063's note) so
all kills are re-derivable from the artifact.

## Test runs

All runs in the worktree at HEAD `2d0641a9`, with
`TMPDIR=$PWD/target/tmp` and `timeout` wrappers; mutant logs and
backups under gitignored `target/tmp/`. Every mutant was restored
from a pre-mutant copy and sha256-verified identical
(`scheduler.rs 723c8cce…`, `window.rs 54255134…`,
`input_media.rs 050cf3d7…`) before the next run.

| Run | Outcome |
|---|---|
| Baseline `cargo test -p teloxide-core --lib outbound::scheduler` | PASS — 146 passed, 2 ignored |
| Baseline `cargo test -p teloxide-core --lib types::input_media` | PASS — 10 passed |
| My L1 mutant (blocked arm removed from `next_deadline`) | FAIL as expected — 145 passed, 1 failed (`permanent_block_does_not_hide_later_finite_deadline` only); restored |
| My C1 mutant (`RollingWindow::refund` early `return false`) | FAIL as expected — 122 passed, 24 failed incl. all 3 claimed killers; restored |
| My C3 mutant (global carry-over loop dropped in `set_limits`) | FAIL as expected — 145 passed, 1 failed (`set_limits_rebuild_preserves_inflight_global_debit` only, :7711); restored |
| My C3b variant (`insert_at(..., None)` job dropped) | FAIL as expected — pin fails at refund leg (:7721), proving job-preservation is pinned; restored |
| My F3 mutant (boost zeroed), full suite `--test-threads=1`, 120s | TIMEOUT (exit 124) — 37 ok, 2 FAILED (`aging_prevents_background_starvation`, `compaction_resets_stale_counter_without_retriggering`); last started: `delayed_lane_head_blocks_later_lane_jobs` |
| F3 mutant, `delayed_lane_head_blocks_later_lane_jobs` alone, 30s | TIMEOUT (exit 124) — hanging test identified; orphans cleaned |
| F3 mutant, `hot_latest_wins_slot_keeps_its_scheduling_age` alone, 30s | FAIL fast (:3796) — third named killer genuine standalone; restored |
| My IR mutant (`Animation` rename `"anim"`) | FAIL as expected — 8 passed, 2 failed incl. `variant_tags_match_pinned_ir_defaults` (`Some("anim")` vs `Some("animation")`); restored |
| Independent IR parse (`bot_api_ir.json`, python) | InputMedia 6 elements; defaults animation/audio/document/live_photo/photo/video — matches enum and pin |
| Final baseline re-run (post-restore) | PASS — scheduler 146 passed, input_media 10 passed |
| `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings` | PASS (exit 0) |
| `git diff --check` per commit | 5d6e6f6c: blank line at batch-doc EOF (cosmetic); 2d0641a9: clean |

Not re-executed: batch mutants F1, F2, L2, C2 (assessed from the
batch table and disclosures, F7).

**Final: accept-with-notes.** Both commits are test/doc only,
the sampled kills and the C3/IR pins reproduce under independent
mutants, the F3 hang is identified and corroborated, and
production files are byte-identical to HEAD after this review
(`git diff` empty; only the pre-existing untracked
`scripts/audit_inventory.py` remains). Commit not made, per task.
