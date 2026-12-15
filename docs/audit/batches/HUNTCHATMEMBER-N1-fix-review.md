# Independent review — HUNTCHATMEMBER N1 fix (c9c0c50b)

Commit under review: `c9c0c50be080d01ec321c50cfdacfb70b8f3a58b`
("test(core): pin ChatMemberStatus tags too (ChatMember review N1)").
Worktree verified at `HEAD=c9c0c50b` before any mutation.

## Verdict

accept

The extension in `status_tags_match_pinned_ir_defaults` pins the standalone
`ChatMemberStatus` enum (not only `ChatMemberKind`) against the same pinned
IR defaults, and an independent rename mutant on `ChatMemberStatus::Owner`
is killed by exactly the new `ChatMemberStatus` assertion. This closes
review note N1 from the `97197a76` review.

## Findings

### Pre-mutant state

- `HEAD` is `c9c0c50be080d01ec321c50cfdacfb70b8f3a58b`.
- The commit's code change is confined to
  `crates/teloxide-core/src/types/chat_member.rs` (+22 lines inside the
  existing test; the other file in the commit is the prior review document).
- Before the mutant, `chat_member.rs` was clean: empty `git status` /
  `git diff` for the file, sha256
  `40a01fb395606184b96944113798bb4bbf02ca1e99c011167e2cbab24ef51acb`.
  (Pre-existing untracked `scripts/audit_inventory.py` was present before
  this review and was not touched.)

### The extension pins `ChatMemberStatus`, zipped in order against IR defaults

In `crates/teloxide-core/src/types/chat_member.rs`,
`status_tags_match_pinned_ir_defaults` (test at line 854):

- `variants` (lines 872-929) lists the six `ChatMemberKind` element names in
  the order `ChatMemberOwner`, `ChatMemberAdministrator`,
  `ChatMemberMember`, `ChatMemberRestricted`, `ChatMemberLeft`,
  `ChatMemberBanned`. The test asserts `variants.len() == 6` (line 930) and
  builds `expected` from `bot_api_ir.json` (lines 932-950), asserting the IR
  `ChatMember` union has exactly 6 elements, each with a `status` field
  whose `type.default` is recorded with no duplicates.
- The existing first loop (lines 952-961) serializes each `ChatMemberKind`
  (wrapped in `ChatMember`) and compares its `status` tag against
  `expected[element_name]`.
- The new block (lines 963-983) is separate and pins `ChatMemberStatus`
  itself: it declares
  `statuses = [ChatMemberStatus::Owner, ::Administrator, ::Member,
  ::Restricted, ::Left, ::Banned]` (lines 967-974, same order as
  `variants`), then `variants.iter().zip(statuses)` serializes each
  standalone status value with `serde_json::to_value(status_kind)`
  (line 976 — a bare string for this unit-variant enum; no `ChatMember`
  wrapper, no `ChatMemberKind`) and asserts
  (lines 978-982):

  ```rust
  assert_eq!(
      Some(status),
      expected.get(*element_name).copied(),
      "ChatMemberStatus for {element_name} must match pinned IR default"
  );
  ```

  So each `ChatMemberStatus` tag is compared against the IR default for
  the element name it is zipped with. The two enums therefore cannot drift
  apart on the serialize side without failing this test.

### Direct read of the pinned IR (`bot_api_ir.json`)

Read directly by parsing `crates/teloxide-core/src/codegen/bot_api_ir.json`:
the `ChatMember` union has exactly 6 elements, and their `status` field
defaults map as follows (element -> IR default -> zipped status variant ->
expected serialized tag):

| IR element | IR `status` default | `ChatMemberStatus` (zip position) | Expected tag |
|---|---|---|---|
| `ChatMemberOwner` | `creator` | `Owner` | `creator` |
| `ChatMemberAdministrator` | `administrator` | `Administrator` | `administrator` |
| `ChatMemberMember` | `member` | `Member` | `member` |
| `ChatMemberRestricted` | `restricted` | `Restricted` | `restricted` |
| `ChatMemberLeft` | `left` | `Left` | `left` |
| `ChatMemberBanned` | `kicked` | `Banned` | `kicked` |

This matches the task's stated sequence
`creator/administrator/member/restricted/left/kicked`. The two non-default
tags are exactly the explicit renames on the enum
(`#[serde(rename = "creator")]` on `ChatMemberStatus::Owner`, line 626,
and `#[serde(rename = "kicked")]` on `::Banned`, line 632; the parallel
renames on `ChatMemberKind` are at lines 27 and 33), since
`rename_all = "snake_case"` alone would yield `owner`/`banned`.

### Independent mutant: `ChatMemberStatus::Owner` `creator` -> `owner`

One mutant was applied, scoped to the standalone enum only:

```diff
 public enum ChatMemberStatus {
-    #[serde(rename = "creator")]
+    #[serde(rename = "owner")]
     Owner,
```

- Single hunk at line 626 (`@@ -623,7 +623,7 @@` on `ChatMemberStatus`);
  the `ChatMemberKind::Owner` rename at line 27 continued to read
  `"creator"` (verified in the diff and by direct excerpt before running).
- Result: `status_tags_match_pinned_ir_defaults` FAILED with a panic at
  `crates/teloxide-core/src/types/chat_member.rs:978:13`:

  ```text
  assertion `left == right` failed: ChatMemberStatus for ChatMemberOwner must match pinned IR default
    left: Some("owner")
   right: Some("creator")
  ```

  The failure is on the new `ChatMemberStatus` assert (line 978), not the
  pre-existing `ChatMemberKind` assert (line 956): execution had already
  passed the entire `ChatMemberKind` loop with the untouched Kind rename,
  and the remaining five tests in the filtered suite still passed
  (5 passed, 1 failed). This confirms the new pin attributes the tag to
  `ChatMemberStatus` specifically — the gap recorded as N1 (a rename mutant
  on this enum previously survived) is closed.
- Restoration: the rename was reverted to `"creator"`; sha256 returned to
  exactly `40a01fb395606184b96944113798bb4bbf02ca1e99c011167e2cbab24ef51acb`
  and `git status`/`git diff` for `chat_member.rs` are empty. The file is
  byte-identical to its pre-mutant (committed) state.
- No other mutants were applied in this review. The author's own
  `kicked` -> `banned` mutant recorded in the commit message is consistent
  with the code inspected here but was not re-run; the `creator` mutant
  above independently exercises the same assert on the other explicit
  rename.

### Minor observation (non-blocking)

The `statuses` array length is implicit in the literal (six elements, in
the same order as the length-asserted `variants` and the length-asserted
IR element set); there is no separate `statuses.len()` assert. As committed
the zip pairs all six values correctly (verified by inspection, by the IR
table above, and by the mutant kill), so this is not a defect in
`c9c0c50b`; it is only a theoretical truncation risk if a future edit
shortened the literal. Noted for completeness; does not affect the verdict.

## Test runs

All runs: `TMPDIR=$PWD/target/tmp cargo test -p teloxide-core --lib chat_member`
(worktree `/home/chechulin/Projects/teloxide-audit-wt`, `target/tmp` created
under the worktree).

| Run | State | Result |
|---|---|---|
| Baseline (at `c9c0c50b`, before mutant) | unmodified `chat_member.rs` | PASS — 6 passed, 0 failed (849 filtered out), including `status_tags_match_pinned_ir_defaults` |
| Mutant (`ChatMemberStatus::Owner`: `"creator" -> "owner"`, line 626 only) | single-line diff, Kind untouched | FAIL as expected — 5 passed, 1 failed: `status_tags_match_pinned_ir_defaults` panicked at `chat_member.rs:978` with `left: Some("owner")`, `right: Some("creator")`, message contains `ChatMemberStatus for ChatMemberOwner` |
| Post-restore (mutant reverted, sha256 verified identical to pre-mutant) | unmodified `chat_member.rs` | PASS — 6 passed, 0 failed (849 filtered out) |

Verdict: accept
