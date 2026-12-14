# B1 review — independent adversarial re-check of `B1-core-types.md`

Reviewed code: worktree HEAD `0a2fb2bf` (docs-only), i.e. `origin/next` tip
`60ef6e74` for `crates/teloxide-core/src/types.rs` + `types/**`.
B1 was written against `00e24f93`. Between the two bases exactly 11 files in
scope changed (`chat.rs`, `chat_shared.rs`, `direct_messages_topic.rs`,
`input_media.rs`, `input_rich_message.rs`, `message_origin.rs`, `poll_media.rs`,
`shared_user.rs`, `sticker.rs`, `transaction_partner.rs`, `update.rs`;
+588/−198 lines, all of it presence-policy attributes, iterator refactors,
borrowed getters, `TopicId` widening, one new accessor and tests). Every
verdict below was re-derived from the current tree with independent greps
(run 2026-12-14, `cargo test -p teloxide-core --lib -- types::` → **426 passed,
1 ignored**, vs B1's 405+1 at the old base).

Verdict meanings: **confirmed** = defect holds in current code as described;
**corrected** = substance partly right, but count/scope/mechanism wrong or
already fixed between the bases; **refuted** = false in current code.

## Verdicts

### B1-D01 — corrected (severity stands for the incoming subset only)

Own recount: **35 `serde(tag = …)` attributes in 29 files** (B1's "35 tagged
enums" conflates attributes with enums). Four of the 35 sites are already
protected at decode time and must not be counted as exposed:

- `MessageEntityKind` — `#[serde(other)] Unknown`, `message_entity.rs:339,380-381`.
- `KeyboardButtonPollType` — derive lists `Serialize` only (`keyboard_button_poll_type.rs:11`);
  manual `Deserialize` maps omitted/unknown `type` to `Any` (`:27,70`).
- `KnownRichTextObject` (private, `rich_message.rs:228-229`) — wrapped by manual
  `RichTextObject` dispatch with `Unknown(Value)` (`rich_message.rs:171,209-222`).
- `RichBlockKind` (`rich_message.rs:590-591`) — wrapped by manual `RichBlock`
  dispatch with `Unknown(Value)` (`rich_message.rs:521-524,543-579`); only a
  direct `RichBlockKind` decode (public type, unusual) hard-fails.

Two further attributes are not enums in their own right: the macro template
`input_rich_message.rs:57` (generates the rich-media wire enum) and the outer
`InlineQueryResult` wrapper (`inline_query_result.rs:20-23`, `serde(from=…)`,
delegating to the inner raw enum at `:197-199` — one effective enum, two attrs).
Net: **29 effective derive-governed enums without any fallback**. Of those,
≈21 are server→client reachable (`ReactionType` `reaction_type.rs:8-10`,
`MessageOrigin` `message_origin.rs:10-11`, `BackgroundType`/`BackgroundFill`,
`ChatMemberKind` `chat_member.rs:25-26`, `ChatBoostSource`, `PaidMedia`,
`OwnedGift`, `RevenueWithdrawalState`, `StoryAreaType`, `TransactionPartner`/
`TransactionPartnerUserKind`, `PassportElementErrorKind`, `PublicChatKind`
`chat.rs:59-60`, `ChatFullInfoPublicKind`, `StickerKind`/`StickerType`,
`ChatShareTheme`/`EmojiType`, `WidgetQueryType`, plus bidirectional
`MenuButton`/`BotCommandScope`) where B1's high severity is justified, and
≈8 are client-constructed only (`InputMedia`, `InputPaidMedia`,
`InputProfilePhoto`, `InputStoryContent`, `InputPollMedia`,
`InputPollOptionMedia`, `InlineQueryResult` raw) where a hard failure on an
unknown tag is defensible. Update-level degradation is confirmed:
`decode_update_kind` routes per-variant decode errors to
`UpdateKind::Error(Value::Object(raw))` (`update.rs:743-761`).

### B1-D02 — confirmed

Duplicate-key rejection exists only on `UniqueJsonValue`/`UniqueKeyMap` paths
(`unique_json_value.rs:8-14,112-119`). `RichText`/`RichTextObject`/`RichBlock`
dispatch on plain `Value::deserialize` (`rich_message.rs:97,212,543`), so
duplicate keys collapse last-wins in the `Map` before dispatch. In
`InputMessageContent`, non-`rich_message` fields use `fields.insert(…, …)`
(overwrite, `input_message_content.rs:83`) while a duplicate `rich_message`
is rejected (`:86-88`).

### B1-D03 — confirmed

Exactly one `#[serde(deny_unknown_fields)]` in scope (`update.rs:371`, the
`StoredUpdateDeserialize` envelope). `MessageApiKwargs` preserves top-level
extras of common messages only; its doc states nested unknown fields are not
preserved (`message.rs:837-848`, field at `:1145`).

### B1-D04 — confirmed

`Percentage` rejects >100 on decode and panics in `from_u8`
(`percentage.rs:17-27,32-35`); `Rgb` rejects >24-bit wire values
(`rgb.rs:76-84`) while `Rgb::from_u32` truncates documentedly (`rgb.rs:36-48`).
Elsewhere ranges are doc-only: `Dice.value: u8` (`dice.rs:15-18`, tolerance
pinned by tests), gradient `rotation_angle: u16` 0–359 documented
(`background_fill.rs:41-43`), `Birthdate.day/month: u8` 1–31/1–12
(`birthdate.rs:9-14`), `StarAmount.nanostar_amount: Option<i32>`
(`star_amount.rs:12-18`).

### B1-D05 — corrected (panic mechanism overstated for the URL-parse sites)

Confirmed part: `BotFullInfo::username()` panics via `expect` when
`username` is `None` (`bot_full_info.rs:69-71`, doc at `:67` has no
`# Panics` section; `mention()`/`tme_url()` chain through it at `:93-101`;
safe `_opt` variants at `:73-89` are not referenced from the panicking docs).
`User.username` is a plain `Option<String>` (`user.rs:25`).

Corrected part: the four `parse().unwrap()` sites — `User::tme_url`
(`user.rs:70`), `BotFullInfo::tme_url` (`bot_full_info.rs:100`),
`Message::url_of` (assumption comment + unwrap, `message.rs:3436-3440`),
`Story::url` (`story.rs:29-32`) — are practically unreachable as panics.
In every template the scheme and host are fixed literals and the
username lands in path/query position, where the WHATWG URL parser
(`url` crate) strips tab/LF/CR and percent-encodes spaces/controls/\`&\`/\`?\`/\`#\`
instead of erroring; B1 names no failing input and none is constructible
from these templates. The real defect is semantic, not a crash: missing
validation/percent-encoding lets `/ ? # & \` change URL meaning
(`domain={username}` query injection in `Story::url`, path injection in
`t.me/{username}`, `Some("")` yielding `https://t.me/`). Severity for the
parse sites is low; the `BotFullInfo` expect chain keeps the finding at
medium overall. B1 also missed that `User::preferably_tme_url`
(`user.rs:76-78`) inherits the same interpolation.

### B1-D06 — corrected (fixed between the bases)

Accurate at `00e24f93`, no longer present at `60ef6e74`: all four
`MessageOrigin` variants now declare required `date`
(`message_origin.rs:14,22,30,41`, `#[serde(with = …)]` with no `default`),
and the file gained tests pinning rejection of missing/invalid dates
including through the containing `Message` (`message_origin.rs:65-114`).

### B1-D07 — confirmed

Shape exclusivity (`select_input_content_shape(...) != 8`) runs only when
`rich_message` is present (`input_message_content.rs:101-114`). The legacy
path (`decode_existing`, `:130-153`) checks only html/widget combinations
and falls through to untagged `LegacyInputMessageContent` with `Text` first
(`:28-36`), so a mixed `message_text`+location payload decodes as `Text`
and silently drops the location fields.

### B1-D08 — confirmed (and now explicitly against local policy)

`UniqueJsonValue` hard-codes `human_readable: true` (`unique_json_value.rs:117`);
`UniqueBinaryJsonValue` (`:123-132`) is used only by `wire_decode.rs:193` and
`input_message_content.rs:92`. Singleton-map number reconstruction delegates
to `Number::deserialize(&values)` (`unique_json_value.rs:227-234`, comment
acknowledges the private marker); tests spell `$serde_json::private::Number`
literally (`:293-314`). `crates/teloxide-core/src/types/AGENTS.md` states
"Do not depend on private markers" — B1-D08 is a direct violation of that
instruction, which B1 did not cite. The correct pattern exists at
`wire_decode.rs:190-196`.

### B1-D09 — confirmed (threat-model caveat)

`shared_outcome` reads the whole reader into an unbounded `Vec<Bytes>` with
1 KiB chunks and no cap before upload (`input_file.rs:569-603`, loop
`:579-592`); the sole-owner path streams (`:528-537`); the doc warns only
that it "may read the whole … into memory" (`:193-194`). B1's framing as an
attacker-driven DoS vector overstates the model — the `AsyncRead` is
application-supplied (`InputFile::read`, `:198-200`), so exploitation needs
an app that feeds an untrusted/unbounded reader *and* clones/retries the
value. The unbounded-materialization defect itself is real.

### B1-D10 — confirmed (documented contract wart)

Attachment id is a per-value `OnceCell<Arc<str>>` (`input_file.rs:47`),
initialized lazily in `id()` (`:218-221`); pre-init clones diverge, a
filename override does not reset the id, and `Eq` ignores the id
(`:116-128`, also stated in struct docs `:38-40`; divergence admitted at
`:208-217`). B1 is accurate; note the behavior is documented, which lowers
its severity from B1's medium toward low.

### B1-D11 — confirmed

`MessageEntityKind::Unknown` is a unit variant behind `#[serde(other)]`
(`message_entity.rs:339,376-381`); it drops the original tag and payload and
re-serializes as `"unknown"`. The only test asserts decode fallback
(`message_entity.rs:1190-1198`), no round-trip.

### B1-D12 — confirmed (low, self-described as unmeasured)

Whole-payload buffering at `message.rs:296,303-305,1385` (message + nested
media), `update.rs` buffering + `stacker::maybe_grow` at `:82,732` (B1 cited
`:714` at the old base), per-node `Value`+`from_value` in rich types
(`rich_message.rs:97,212,543`, `serialize_rich_text_object` allocating a
`Value` at `:295-310`), and `Utf16OffsetMap::new` rebuilt on every parse
(`message_entity.rs:290,317`; callers `message.rs:3561,3574`).

### B1-D13 — confirmed at HEAD; remediation exists only on unmerged branches

File-wide `#![allow(clippy::large_enum_variant)]` still stands in `message.rs:1`,
`update.rs:1`, `inline_query_result.rs:1`, plus item-level allows at
`external_reply_info.rs:38`, `encrypted_passport_element.rs:27`,
`poll_media.rs:66`. There is **no `size_of` assertion anywhere in `types/**`**
(own grep: 0 hits). Boxing at HEAD remains selective: recursive
`reply_to_message: Option<Box<Message>>` (`message.rs:978,1074`),
`pinned: Box<MaybeInaccessibleMessage>` (`message.rs:1268`),
`OwnedGift::{Regular,Unique}(Box<_>)` (`owned_gift.rs:14-15`),
`TransactionPartner::{User,Chat}(Box<_>)` (`transaction_partner.rs:17-18`),
`RichBlock::Known(Box<RichBlockKind>)` (`rich_message.rs:521,574`).

On the boxing series: every types-boxing commit reachable in this clone
(`3d08a2b9` richblock-kind, `91d63c3f` internal-enum-boxing, `6cd69986`
inline-result-content, `9b14c962` sparse-message-fields, `19b3a500`/
`d87bb7ae` pollmedia, `83fdcd75`/`dffc6dfc`/`a5eb3d47`/`8fad9b95` batchE1–E4)
lives **only** on `origin/opt/*` (and `origin/preserve/*` mirror) branches —
`git merge-base --is-ancestor` against `60ef6e74` is false for all of them.
The merged PR #721 (`97b88c50`) boxed outbound `AcquireInner` payloads, not
types; merged #718–#725 in this ancestry are unrelated teloxide docs/style
PRs. So B1-D13 was accurate at `00e24f93` and remains accurate at
`60ef6e74`; its recommendation is being executed on open branches, not landed.

### B1-D14 — confirmed

`BareChatId::to_bot_api` carries `#[allow(unused)]` (`chat_id.rs:96-97`) and
has no production caller in the crate (own grep outside `chat_id.rs`:
empty); only tests call it (`chat_id.rs:147-149,244`).

### B1-D15 — confirmed (B1 missed a fourth `#[path]`)

`chat_permissions_inheritance.rs` via `chat_permissions.rs:4`,
`ephemeral_address_policy.rs` via `ephemeral_message_parameters.rs:17`,
`message_link_policy.rs` via `message.rs:3356-3357` — none declared in
`types.rs`, while `message_policy`/`update_policy`/`wire_policy`/
`inaccessible_message_policy` are (`types.rs:343,404,425,308`). B1 missed
`#[path = "types/utf16_offset_tests.rs"]` at `types.rs:411`. The
re-export-before-declaration block at `types.rs:5-15` also stands.

### B1-D16 — confirmed (evidence enumeration incomplete, count right)

Own grep: 15 `TODO`/`FIXME` code markers (`background_fill.rs:42`,
`encrypted_credentials.rs:24`, `inline_query_result_gif.rs:35`,
`inline_query_result_mpeg4_gif.rs:20,38`, `message.rs:105,2832,2845,3352,4401`,
`reply_keyboard_markup.rs:1,68,123`, `seconds.rs:30`, `update.rs:1007`) plus
4 intentional doctest `todo!()`s (`chat_member.rs:238`, `sticker_set.rs:36`,
`sticker.rs:145`, `transaction_partner.rs:124`). B1's evidence list omits
`message.rs:2832,2845` and `update.rs:1007`. The `sender_chat` FIXME stands
with its assertion commented out (`message.rs:4401-4403`), and the stale IR
comment naming `schema.ron`/`custom_v2.json` stands (`dice.rs:34-36`) against
`crates/teloxide-core/AGENTS.md:9` (canonical IR is `bot_api_ir.json`;
`schema.ron` no longer exists).

### B1-D17 — confirmed

`"invalid timestump"` at `types.rs:487`, pinned verbatim at
`non_telegram_types/until_date.rs:99`.

### B1-D18 — corrected (Factually understated; `False` is live crate-wide)

The `cfg_attr(test, derive(schemars::JsonSchema))` pattern is unchanged
(own count: 653 mentions in 220 files). `True` has both the derive and
`schemars(with = "bool")` (`unit_true.rs:8-9`); `False` (`unit_false.rs:6`)
lacks **both** — stronger than B1 states. But B1's "not used anywhere else
in the scope" must not be read as dead code: within `types/**` it is unused,
yet crate-wide it is the `ok: false` literal of `TelegramResponse`
(`net/telegram_response.rs:5,23`; `net/request.rs:16,204,240`) and public
API via `types.rs:212,401`.

### B1-D19 — confirmed

No `#[non_exhaustive]` attribute exists on any type in scope (own grep hits
only `types/AGENTS.md:14` guidance and `finish_non_exhaustive()` Debug calls
at `input_file.rs:294,297`). The `ChatAction` compile-fail doctest documenting
breakage stands (`chat_action.rs:11-27`).

### B1-D20 — corrected (transaction sub-claim fixed on rebase)

`ButtonRequest::serialize` still clones payloads into an owned raw struct
(`keyboard_button.rs:232-238`); `PaidMedia::photo()` still clones the last
`PhotoSize` (`paid_media.rs:99`, cf. borrowed `live_photo()` right below).
But `TransactionPartnerUserKind` gained borrowed `*_ref` getters
(`transaction_partner.rs:140-172`, pointer-identity test `:332-345`) between
the bases — exactly the remedy B1 proposed for that sub-item (owned getters
remain at `:175-207`).

### B1-D21 — confirmed

`UpdateKind` derives `Debug` (`update.rs:96`), so `Error(Value)` (`:233`)
prints the full preserved payload, while `QuarantinedUpdate`
(`update.rs:295-303`), `MessageApiKwargs` (`message.rs:851-855`) and
`UnknownMessageContent` (`message.rs:1015-1023`) deliberately redact to
counts/lengths.

### B1-D22 — confirmed

`ChatId::to_bare` fabricates classifications outside known ranges:
`id > MAX_USER_ID → User` and fallthrough `→ Channel(MAX − id)`
(`chat_id.rs:66-79`, forward-compat comment `:75`); `MIN_USER_ID = 0`
(`chat_id.rs:113`) makes `ChatId(0)` a "user". The pinning test stands
(`chat_id.rs:160-170`, `i64::MIN` → channel, `MAX_USER_ID+1` → user; verified
passing — no overflow panic at `i64::MIN`).

### B1-D23 — confirmed (RichBlock has the same dual-list pattern)

Four parallel rich-text lists stand: tag string match
(`is_known_rich_text_type`, `rich_message.rs:174-205`, 28 tags),
`KnownRichTextObject` (`:228-258`), `From` conversion (`:259ff`),
`serialize_rich_text_object` (`:295-310`) — against the single-table
`rich_text_wrapper!` precedent (`:378`). B1 could have added the identical
pair for blocks: manual tag match (`rich_message.rs:548-572`) vs
`RichBlockKind` (`:590`).

## Missed findings

### B1R-01 — "Complete" panic inventory is incomplete (low)

B1's production panic inventory misses three sites, all verified in current
code: the two justified `expect`s in `InputFile::shared_outcome`
(`input_file.rs:600-601` — plausibly missed because a mid-file
`#[cfg(test)]` module at `:313` precedes them); the documented
`Percentage::from_u8` assert (`percentage.rs:29-35`, `# Panics` present —
justified, but absent from a "complete" list); and an undocumented assert in
the `KeyboardButtonRequestUsers::max_quantity` setter (`:78-83`, doc states
the 1–10 range, no `# Panics` section), which panics on a plain argument.

### B1R-02 — Second fabricated-default site, cousin of B1-D06 (low)

`FileMeta.size` silently defaults to `u32::MAX` when `file_size` is absent
(`file.rs:91-97`); the field doc (`:86`) does not mention it (rationale only
in the code comment `:88-90` and test `file.rs:131-147`). Unlike B1-D06 this
sentinel is conspicuous, intentional and test-pinned (upstream issues cited
in the test) — but B1's D06-pattern sweep missed it entirely.

### B1R-03 — Explicit-null emitters present at B1's base, fixed on rebase

At `00e24f93`, `ChatPrivate` (serde helper), `ChatShared`, `SharedUser`
lacked `skip_serializing_none` and therefore emitted explicit `null`s for
absent optionals; `Sticker.needs_repainting`/`premium_animation` lacked
skip-if attributes. B1's presence discussion (`skip_serializing_none` on
"most structs") never enumerated these violators. At `60ef6e74` all are
fixed with canonical-omission tests (`chat.rs:185`, `chat_shared.rs:9`,
`shared_user.rs:9`, `sticker.rs:64,81`).

### B1R-04 — `TopicId` width defect at B1's base, fixed on rebase

B1 never mentions `TopicId`. At `00e24f93` it was `TopicId(pub i32)`
(`direct_messages_topic.rs`), rejecting the Bot API's wider (≤52-bit) topic
identifiers. At `60ef6e74` it is `TopicId(pub i64)` (`:33`) with
representability tests and a `compile_fail` doctest documenting the widening.
Residual at HEAD (documented, consistent with B1-D04's tolerance side):
values are "not validated against the 52-bit bound on decode".

### B1R-05 — `files()` Vec allocation per call at B1's base, fixed on rebase

`InputMedia::files/files_mut`, `InputPollMedia`/`InputPollOptionMedia::files*`
and `InputRichMessageMediaContent::files*` each materialized a `Vec` on every
call at `00e24f93` — hot-path multipart collection that B1-D12's allocation
sweep missed. At `60ef6e74` all are allocation-free iterator chains with
field-order tests (`input_media.rs:862,875`, `poll_media.rs:93,108,139,153`,
`input_rich_message.rs:314,326`).

### B1R-06 — Two doc typos B1 missed (trivial)

`types.rs:482` reads "a `choro::DateTime`" (for `chrono`); `StickerType`'s
doc calls itself "Dataless version of [`StickerType`]" (`sticker.rs:98`,
should reference `StickerKind`, cf. `:70`).

## Overall

B1 is substantially accurate: 18 of 23 defects confirm verbatim in current
code, and its two headline structural claims (no `unsafe` anywhere — own
grep 0; single `deny_unknown_fields` — own grep 1) reproduce exactly.
The disagreements are concentrated where the tasking predicted:

- **B1-D01's "34/35" does not survive recounting.** 35 is an attribute
  count, not an enum count: 4 sites are already fallback-protected
  (incl. the manual `KeyboardButtonPollType` B1's own architecture section
  describes), 1 is a macro template, and 2 attributes implement 1 enum —
  leaving 29 exposed enums, ≈21 of them incoming-reachable. The defect is
  real and remains the batch's most important forward-compatibility issue,
  but B1 overstates the exposed set by roughly a third and assigns
  high severity to client-constructed enums where hard failure is defensible.
- **B1-D05's crash mechanism is wrong for the parse sites.** The
  `BotFullInfo::username()` expect panic is real and undocumented; the four
  URL `unwrap()`s cannot be made to panic through the username because the
  host/scheme are literals and WHATWG parsing encodes rather than rejects
  path/query content. Injection/semantic-wrongness stands. A severity
  split (medium for the expect chain, low for the interpolations) is more
  accurate than B1's uniform medium.
- **B1-D13 is confirmed as a statement about HEAD, with the PR context
  corrected:** the boxing remediation B1 recommends exists only on unmerged
  `origin/opt/*` branches (verified non-ancestors of `60ef6e74`); nothing in
  merged PRs #717–#725 changed types enum sizes, and no `size_of` pin exists.

Rebase divergences (B1 accurate at `00e24f93`, stale at `60ef6e74`):
B1-D06 is fully fixed (required dates + tests); B1-D20 is half fixed
(borrowed transaction getters added); test totals reconcile exactly
(405 + 21 rebase-added tests = 426 passed, 1 ignored; files without tests
138 → 134 as `message_origin`, `direct_messages_topic`, `chat_shared`,
`shared_user` gained tests). Two B1 residue items are *new* missed findings
only because the rebase fixed them after B1 was written (B1R-03/04/05);
B1R-01/02/06 are misses against the current tree itself.

B1's statistics table contains two systematic miscounts (word-grep instead
of attribute-grep): `#[serde(flatten)]` is **46**, not 91 (word count 90
now, 91 at old base — unchanged by the rebase), and `#[serde(untagged)]` is
**22 in 13 files**, not 26 (word count 25 now). The remaining counters
reproduce: 35 `serde(tag)` attrs / 29 files, 1 `serde(other)`, 1
`deny_unknown_fields`, 653 `schemars` mentions in 220 files, 0 `unsafe`,
237 `.rs` files; `skip_serializing_none` grew 332 → 335 (+3 files) exactly
accounted for by the rebase; total lines 38,630 → 39,020 (+390 = rebase net
diff in scope). The `pub struct`/`pub enum` counts (B1: 464/82) do not
reproduce under a plain grep (504/86 today); methodology-sensitive and
immaterial to any verdict.

Net assessment: keep B1 as the batch record with the corrections above —
D01 and D05 downgraded in scope/mechanism, D06 closed by the rebase, D18
and D20 corrected, stats table amended. No defect is refuted outright;
one (D06) is already remediated upstream of this review.
