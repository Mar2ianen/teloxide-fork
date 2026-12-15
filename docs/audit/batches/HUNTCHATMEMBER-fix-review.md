# HUNTCHATMEMBER fix review — commit 97197a76

Independent adversarial review of `97197a76fcf28fe751430a58025314d3f48c749b`
("test(core): IR wire differential — ChatMember status tags vs pinned IR
defaults", +111 lines in `crates/teloxide-core/src/types/chat_member.rs`,
test `status_tags_match_pinned_ir_defaults` at lines 854–962), against the
pinned Bot API 10.5.0 IR (`crates/teloxide-core/src/codegen/bot_api_ir.json`,
`source.api_version = "10.5.0"`, `source.html_sha256 =
2d8be93c21e827d3c9fba747a31f50ed83587a452ede07172f6a25321552bcb1`) and the
precedents `f80fd224` (MessageEntityKind) and `2d0641a9` (InputMedia).

Review conditions: `HEAD` = `97197a76…` at start and finish;
`chat_member.rs` clean before any mutant (`git diff` empty, sha256
`af5dc88f5cc027b98ececf114f9e772a1c927d14ac964f44e2d87d01b40191ae`).
Only pre-existing worktree dirt is the untracked `scripts/audit_inventory.py`
(not from this review, untouched). Mutant backups/logs live under the
git-ignored `target/tmp/`; production files were restored byte-identical
after each mutant (sha256 re-verified, final `git diff` on
`chat_member.rs` empty). This report is the only file created.

## Verdict

**accept-with-notes** — the commit's stated claim holds exactly: all six
`ChatMemberKind` variants serialize the `status` constant their pinned IR
element object declares, the variant list matches the enum and the IR
element set letter-for-letter (verified independently below), the
`kicked → banned` rename mutant is killed uniquely by the new test, and
no prior serde-serialize pin for Owner/Member/Left/Banned existed.
Notes (non-blocking, neither contradicts the commit's scoped claim):
(N1) the separate public `ChatMemberStatus` enum, which duplicates the
same `creator`/`kicked` renames, is not pinned — a probe mutant there
survived; (N2) the manual enumeration shares the InputMedia precedent's
structural limit (future enum-side variant addition is not
compiler-forced into the test list), though today's list is verified
complete.

## Findings

### 1. Completeness — enum vs test list vs IR (verified independently)

Production enum (`chat_member.rs:22–35`): internally tagged on `status`,
`rename_all = "snake_case"`, with explicit renames on `Owner` and
`Banned`. IR read directly by script (not via the test): the `ChatMember`
union lists exactly six elements, and each element object's `status`
field default is:

| # | Enum variant (line) | Wire tag (serde) | IR element | IR `status` default |
|---|---|---|---|---|
| 1 | `Owner(Owner)` (28) | `creator` (rename, 27) | `ChatMemberOwner` | `creator` |
| 2 | `Administrator(Administrator)` (29) | `administrator` (snake_case) | `ChatMemberAdministrator` | `administrator` |
| 3 | `Member(Member)` (30) | `member` (snake_case) | `ChatMemberMember` | `member` |
| 4 | `Restricted(Restricted)` (31) | `restricted` (snake_case) | `ChatMemberRestricted` | `restricted` |
| 5 | `Left` (32) | `left` (snake_case) | `ChatMemberLeft` | `left` |
| 6 | `Banned(Banned)` (34) | `kicked` (rename, 33) | `ChatMemberBanned` | `kicked` |

The test's variant list (lines 872–929) names the same six IR elements in
the same order and constructs the same six enum variants. The test pins
both directions of set equality that a manual list can: `variants.len()
== 6` (930), IR-side `expected.len() == 6` with a panic on duplicate IR
elements (948–950), and per-variant `expected.get(element_name)` lookup
(956–960) — a mistyped element name yields `None != Some(tag)` and fails.
IR-side growth (a 7th element in Bot API) fails loudly at line 950.
Structural limit (note N2, shared with precedent `2d0641a9`): neither
count assert reads the enum itself, so adding a variant to
`ChatMemberKind` in the future would not be compiler-forced into this
list; the exhaustive `status()` match at lines 256–263 would force
production code to acknowledge it, but not this test. Today's list is
complete as verified above.

### 2. Variant constructions — all fields explicit, no `..`

No `..` struct-update syntax appears in the new test (the only `..`
substring is the `../codegen/bot_api_ir.json` include path; grep for
`..Default` is empty). Every literal names each field, matching the
struct definitions field-for-field:

- `Owner`: 2/2 (`custom_title`, `is_anonymous`; struct lines 41–47).
- `Administrator`: 20/20 (test lines 880–899 vs struct lines 54–137,
  including `can_manage_direct_messages` and `can_send_welcome_messages`).
- `Member`: 2/2 (`until_date`, `tag`). `Restricted`: 19/19 (test lines
  906–924 vs struct lines 157–221). `Banned`: 1/1 (`until_date`).
  `Left`: unit variant, nothing to name.
- The shared `User` fixture (lines 862–871) also lists all 8 fields
  explicitly.

Rust's exhaustive struct-literal rule corroborates this: with no `..`
rest pattern, an omitted field would not compile, and the test compiles
and passes (see Test runs). No field is silently defaulted.

### 3. Mutants (run by this reviewer, restored byte-identical)

Primary mutant (as tasked): `#[serde(rename = "kicked")]` →
`"banned"` on `ChatMemberKind::Banned` only (line 33; the identical
rename on `ChatMemberStatus` at line 632 deliberately untouched).
Result: `status_tags_match_pinned_ir_defaults` FAILED with
`left: Some("banned")`, `right: Some("kicked")` at line 956; the other
5 tests in the `chat_member` filter passed. The pin kills the mutant
uniquely within that filter. Backup was taken to
`target/tmp/chat_member.rs.pre-mutant-97197a76` before mutation;
afterward the file was restored from it and sha256
(`af5dc88f…191ae`) and an empty `git diff` were re-verified. Production
code was not left mutated.

Probe mutant (note N1): the same `kicked → banned` rename applied to
the separate public `ChatMemberStatus::Banned` (line 632) **survived**:
all 6 `chat_member` tests passed. Repo-wide grep finds no test that
references `ChatMemberStatus` at all (references exist only in its own
production impl, lines 255–714), so its wire tags (`creator`/`kicked`
at lines 626/632) remain unpinned on the serialize side. This does not
falsify the commit, whose claim is scoped to `ChatMemberKind` (and
whose message explicitly scopes out the analogous `InlineQueryResult`
case), but the adjacent enum carries the same drift risk the hunt was
about; a follow-up pin of `ChatMemberStatus` against the same six IR
defaults would close it cheaply. The probe was restored byte-identical
(same sha256 check).

### 4. Duplication — serialize side was previously unpinned

Confirmed by grep against both the parent commit and the current tree:

- At `97197a76^`, `chat_member.rs` contained exactly two tests,
  `deserialize_administrator` and `deserialize_restricted`, both
  `serde_json::from_str` acceptance only (parent lines 780, 849). No
  `to_value`/`to_string` on `ChatMember` existed anywhere in `crates/`
  before this commit; the only post-commit hit is the new test itself
  (line 954).
- Acceptance fixtures elsewhere deserialize `member`/`kicked` inside
  `Update`/`ChatMemberUpdated` (`update.rs` `issue_523` and
  `mentioned_users_includes_invite_link_creator_in_member_updates`;
  `chat_member_updated.rs` test helper) — receipt only, never a
  serialize assertion, and none covers `creator` (Owner) or `left`.
- `schema_check` does check `ChatMember` via schemars
  (`rust_types_check_tests.rs:1052`), with the six element objects
  exception-removed as "checked in ChatMember"
  (`rust_types_check_codegen.rs:1360–1365`). Per the `f80fd224`
  rationale this pins generated type/schema shape, not the actual
  serde-emitted wire tag; the new test pins emitted output. (Since the
  `rename` attribute drives both directions symmetrically, pinning the
  serialize side also guards the deserialize rename — the same
  serialize-only scoping accepted for MessageEntity in `f80fd224`'s
  review.)

So the commit adds genuinely new coverage for all six variants'
serialize side, and the first IR-differential coverage for
Owner/Member/Left/Banned in either direction within `chat_member.rs`.

### 5. Form (vs precedents)

The test mirrors `2d0641a9`'s InputMedia pin closely (named-variant
list, `include_str!` of the pinned IR, per-element default lookup by
element name rather than by position), with two small strengthenings:
duplicate IR elements panic (line 948), and serialization goes through
the flattened `ChatMember { user, kind }` (line 953), i.e. through the
real public entry point, not the bare enum. No production code changed.

## Test runs

All runs with `TMPDIR=$PWD/target/tmp`, worktree
`/home/chechulin/Projects/teloxide-audit-wt`, HEAD `97197a76…`.

| Run | Command | Outcome |
|---|---|---|
| Baseline | `cargo test -p teloxide-core --lib chat_member` | PASS — 6/6 (incl. `status_tags_match_pinned_ir_defaults`, both deserialize tests, 3 `chat_member_updated` tests pulled in by the filter); 849 filtered out |
| Mutant 1 (kicked→banned on `ChatMemberKind::Banned`) | same | FAIL as intended — only `status_tags_match_pinned_ir_defaults` failed (`Some("banned") != Some("kicked")`, line 956); 5 passed. Restored; sha256 `af5dc88f…191ae` re-verified, `git diff` clean |
| Mutant 2 probe (kicked→banned on `ChatMemberStatus::Banned`) | same | SURVIVED — 6/6 passed (note N1). Restored; sha256 re-verified, `git diff` clean |
| Post-restore baseline | `cargo test -p teloxide-core --lib chat_member` | PASS — 6/6 |
| Clippy | `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings` | PASS — exit 0, no warnings |
| IR independent read | python3 script over `bot_api_ir.json` | `ChatMember` elements = the 6 names above; status defaults `creator/administrator/member/restricted/left/kicked`; `source.api_version = 10.5.0` |
| Field-count check | scripted count of `pub` fields per struct vs test literals + grep for `..` | Owner 2/2, Administrator 20/20, Member 2/2, Restricted 19/19, Banned 1/1; no `..`/`..Default` in test |

Final state: `HEAD` = `97197a76fcf28fe751430a58025314d3f48c749b`;
`chat_member.rs` sha256 `af5dc88f5cc027b98ececf114f9e772a1c927d14ac964f44e2d87d01b40191ae`,
`git diff` empty (no mutant left in production); worktree dirt limited
to the pre-existing untracked `scripts/audit_inventory.py` and this
report. Not committed.

**Verdict: accept-with-notes** (N1 `ChatMemberStatus` unpinned —
probe-survived; N2 manual-list limit shared with `2d0641a9`).
