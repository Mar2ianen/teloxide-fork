# HUNTIRTAG fix review — commit f80fd224

Independent adversarial review of `f80fd224` ("test(core): IR wire differential —
MessageEntityKind tags vs pinned Bot API IR") in worktree
`/home/chechulin/Projects/teloxide-audit-wt`. Verified `HEAD` =
`f80fd224cfc880d5f6212216c1e1d239fdd8ca44` before reviewing. The commit adds
exactly one test, `kind_tags_match_pinned_ir_enumeration`
(`crates/teloxide-core/src/types/message_entity.rs`, +74 lines, test-only).

## Verdict

accept-with-notes

The test itself is correct, complete against the current enum and pinned IR,
and kills a rename mutant on the set comparison. The notes concern the commit
body's examples (two of its three named "uncovered" kinds were already
covered) and the serialization-only scope of the new test; neither blocks
acceptance.

## Findings

### 1. Enumeration completeness — exact match (PASS)

Enum `MessageEntityKind` (`message_entity.rs:340-382`, `#[serde(tag = "type")]`,
`rename_all = "snake_case"`) has 23 variants: 22 explicit plus
`#[serde(other)] Unknown`. The explicit variants, in source order, are:
Mention, Hashtag, Cashtag, BotCommand, Url, Email, PhoneNumber, TonAddress,
BankCardNumber, Bold, Blockquote, ExpandableBlockquote, Italic, Underline,
Strikethrough, Spoiler, Code, Pre, TextLink, TextMention, CustomEmoji,
DateTime.

A programmatic extraction (script over the source) confirmed the test's
hand-written `kinds` vec contains exactly these 22, in the same order — no
variant missing, none extra; `Unknown` correctly excluded (it is the
`serde(other)` catch-all with no tag of its own). The compiler cannot catch a
vec omission, but the test is self-guarding here: `assert_eq!(kinds.len(), 22)`
plus set equality against the IR (below) means dropping any entry fails
twice over (length, then set diff). Residual gap, inherent to any pinned-IR
test: a future variant added to the enum without an IR update would pass
silently (vec and pinned IR both still 22); a variant added to both enum and
IR but not the vec fails set equality (22 vs 23), as intended.

### 2. IR side — 22 tags, correct source, correct include path (PASS)

Read independently via script from
`crates/teloxide-core/src/codegen/bot_api_ir.json`:

- `source.api_version` = `10.5.0`;
  `source.html_sha256` =
  `2d8be93c21e827d3c9fba747a31f50ed83587a452ede07172f6a25321552bcb1`.
- `objects[MessageEntity].fields[type].type.one_of` has 22 entries, all
  unique: mention, hashtag, cashtag, bot_command, url, email, phone_number,
  bank_card_number, ton_address, bold, italic, underline, strikethrough,
  spoiler, blockquote, expandable_blockquote, code, pre, text_link,
  text_mention, custom_emoji, date_time. (Order differs from the enum —
  bank_card_number/ton_address swapped, blockquote after spoiler — which the
  test correctly handles by comparing `BTreeSet`s, not sequences.)
- The snake_case serialization of the 22 Rust variants maps onto exactly
  this set (including `Url -> "url"`, `BotCommand -> "bot_command"`,
  `DateTime -> "date_time"`).
- `include_str!("../codegen/bot_api_ir.json")` in
  `crates/teloxide-core/src/types/message_entity.rs` resolves relative to the
  source file (`src/types/../codegen/...` = `src/codegen/bot_api_ir.json`),
  i.e. compile-time and cwd-independent; it cannot misresolve under
  `cargo test` from any directory. It does embed the ~2 MB IR into the test
  binary, which is acceptable for a unit test (compile stayed ~10 s).

### 3. Mutant — killed on the set comparison (PASS)

Own mutant: added `#[serde(rename = "ton_address2")]` to `TonAddress`
(backup in `target/tmp/message_entity.rs.bak`, pre-mutant sha256
`718d3256345e8e501c921055180627bc06c89f7c15a959b392182f697981ba9d`).
`kind_tags_match_pinned_ir_enumeration` failed at the final assert
(`message_entity.rs:1605`): actual set contained `"ton_address2"`, expected
`"ton_address"`, message "MessageEntityKind tags must match the pinned IR
enumeration". This confirms the author's claimed `bold -> bold2` kill
mechanism, on a different variant. Restored from backup; post-restore sha256
identical (`718d3256...`), `git diff` empty, single test passes again.
Production code was not left mutated.

### 4. Duplication vs pre-existing coverage (NOTE — commit message inaccurate)

Grep for literal `"type":"<tag>"` / `"type": "<tag>"` fixtures across
`crates/teloxide-core/src` and `crates/teloxide-core/tests`, filtered to
`MessageEntity` usage (most tags also exist on unrelated types such as
`RichTextObject`, `StickerKind`, `EncryptedPassportElement`, which do not
count):

Already pinned before f80fd224 (strong, tag-asserting):

- Bold — `bot_api_10_4_integration.rs:616` (serialization of
  `MessageEntity::bold` caption entity), `nedobot_unblock.rs:432`.
- Italic — `nedobot_unblock.rs:433` (serialization).
- CustomEmoji — `input_poll_option.rs:246` `serialize_text_entities`
  (exact-JSON serialization assertion).
- TonAddress, BankCardNumber — `bot_api_10_4_integration.rs:132-134`:
  `round_trip::<MessageEntity>` (exact `Value` equality both directions).
- TextLink, Blockquote, ExpandableBlockquote, Pre — deserialization
  `assert_eq!` tests in `message_entity.rs` itself (`recursive_kind`,
  `blockquote`, `expandable_blockquote`, `pre`).
- TextMention — deserialization via `mentioned_users` assertions in
  `message.rs` and `poll.rs` (rename would drop the user ids).
- Url — `message.rs:4515-4526` (deserializes caption entity, asserts
  `kind() == Url`).

Weak pre-existing: BotCommand appears only as a deserialization fixture in
`update.rs:1255`, where the test asserts merely `UpdateKind::Message` — the
`Unknown` fallback would mask a BotCommand tag rename on the decode side.

First covered by this test (no literal MessageEntity tag assertion found):
Mention, Hashtag, Cashtag, Email, PhoneNumber, Underline, Strikethrough,
Spoiler, Code, DateTime — plus BotCommand on the serialization side. So the
test is not redundant: 10 kinds (11 counting BotCommand serialization) gain
their first dedicated tag pin, and all 22 gain a single IR-differential pin
that also guards the `rename_all` derivation itself.

Note: the commit body claims the test catches kinds "without dedicated
serialization tests (e.g. TonAddress, BankCardNumber, ExpandableBlockquote)".
That is wrong for all three examples — TonAddress/BankCardNumber had
round-trip tests, ExpandableBlockquote a dedicated decode test. Commit-message
inaccuracy only; the test's value stands on the 10 kinds above.

Scope limitation (acceptable, recorded): the new test pins serialization
only. A hypothetical `rename(deserialize = ...)`-only divergence would not be
caught for the newly covered kinds (a plain `rename` mutant affects both
directions and is caught, as shown in §3).

### 5. Untouched neighbours

The commit touches only `message_entity.rs` (test module). The `codegen::`
suite (27 tests, including the IR `schema_check` tests) is unaffected and
green (§Test runs). No production code, IR, or generated files changed.

## Test runs

All with `TMPDIR=$PWD/target/tmp`, worktree `/home/chechulin/Projects/teloxide-audit-wt`:

| Run | Result |
| --- | --- |
| `cargo test -p teloxide-core --lib types::message_entity` | PASS — 30 passed, 0 failed, 1 ignored (exhaustive Unicode test) |
| `cargo test -p teloxide-core --lib codegen::` | PASS — 27 passed, 0 failed |
| `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings` | PASS — clean |
| Mutant `TonAddress -> #[serde(rename = "ton_address2")]`, then `... kind_tags_match_pinned_ir_enumeration` | FAIL as expected — set-diff at `message_entity.rs:1605` (`ton_address2` vs `ton_address`) |
| After restore (sha256 `718d3256...` verified, `git diff` empty) | PASS — single test ok |

Pre-existing untracked `scripts/audit_inventory.py` was present before this
review and left untouched. No commit made.
