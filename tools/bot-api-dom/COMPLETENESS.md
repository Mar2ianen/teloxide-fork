# DOM lane completeness report — Bot API 10.5

Date: 2026-12-10. Lane code: `tools/bot-api-dom/` on top of teloxide-fork
`next@c738e3c8`. This report measures the frozen snapshot only; it proves
nothing about live Telegram behavior.

## Inputs (kept distinct)

| Snapshot | Unpacked HTML SHA-256 | Used by |
| --- | --- | --- |
| teloxide-fork `docs/bot-api-10.5/api.html.gz` | `2d8be93c…bcb1` | this lane, legacy audit |
| Wayback 2026-11-23 capture (tba-schema PR #2 pilot) | `f3539380…48b9` | pilot lanes |

The DOM provider's summary output over both inputs is byte-identical
(`cee05859…`), as is Butcher's raw JSON (`9a908c…`). The HTML bytes
differ; the projections coincide on this version. Both hashes are
recorded wherever the result is cited.

## DOM lane coverage (teloxide snapshot)

Independent counter: `docs/bot-api-10.5/audit.py` HTML tables
(Python `html.parser`, separate lineage from the Rust DOM extractor).

- Objects: 426 = 387 field tables + 29 element/union listings +
  10 `unknown`. All 387 documented field tables are present.
- Methods: 194 = 185 with argument tables (997 arguments) + 9 without
  (`getMe`, `logOut`, `close`, `getWebhookInfo`, `getMyStarBalance`,
  `getAvailableGifts`, `getChatShareThemeBackdrops`,
  `getForumTopicIconStickers`, `removeMyProfilePhoto`).
- Object field tables vs independent counter: **0 drift**
  (presence, requiredness, wire type for every field).
- Method arguments vs independent counter: **0 drift**.
- References: 0 unresolved.
- Type cells: `True` ×95 object fields (+ method returns),
  `Boolean` ×181. All 95 `True` cells are `const:true` in the IR;
  none became a default. Prose bool defaults: provider-extracted ×4
  (`ReplyKeyboardMarkup.is_persistent/resize_keyboard/one_time_keyboard`,
  `answerCallbackQuery.show_alert`, all `false`) + IR-rule ×2
  (`sendPoll.is_anonymous=true`, `sendPoll.allows_multiple_answers=false`).
  The qualified defaults for `sendPoll.allows_revoting` and
  `promoteChatMember.can_restrict_members` stay in prose.
- Prose conditional rules (`field_rules`): 106 rule instances over
  2,989 fields+arguments, carried as named rules, not promoted to
  unconditional requiredness (B013: prose conditions stay conditional).
- Explicitly unsupported (`W_UNSUPPORTED_FORM`, 10): `CallbackGame`,
  `CommunityChatRemoved`, `DisabledButton`, `ForumTopicClosed`,
  `ForumTopicReopened`, `GeneralForumTopicHidden`,
  `GeneralForumTopicUnhidden`, `InputFile`, `PaidMessagesWaived`,
  `VideoChatStarted`. These have no field table or element list in the
  document; they are reported, never emitted as empty field maps.

## Multi-parser comparison (same teloxide snapshot)

Lanes: DOM (this PR), old `teloxide/tba-parser@b28b23b9` +
projection patch (tba-base), same + literal-True patch (tba-literal),
aiogram Butcher HTML adapter `aiogram@e41c321c` `crates/butcher`
(aiogram v4 line; pilot pin from tba-schema PR #2, lock `f1202677…`).
All four: 194 methods / 426 types. Agreement is not correctness: the
Python table counter above is the independent check; the C++ Bot API
implementation was not queried for contested spots in this lane, and no
SDK agreement (Butcher included) is treated as proof.

| Lane | Object drift vs counter | Method drift | Unknown objects | Prose ranges/enums/defaults |
| --- | --- | --- | --- | --- |
| DOM (this lane) | 0 | 0 | 10 explicit | carried (sentence-derived) |
| tba-base (Markdown-era) | **95** (every `True` cell → `Boolean`+default) | 0 | 10 explicit | carried |
| tba-literal (True patch) | 0 | 0 | 10 explicit | carried |
| Butcher HTML (aiogram) | 0 (wire types) | 0 | 10 as **empty field maps** | not emitted by the HTML adapter |

Pairwise field-fact diffs (projected types/requiredness):

- DOM ≡ tba-literal: 0.
- DOM vs tba-base: 95 (the `True` cells; this is the #250 loss).
- DOM vs Butcher (direction keys normalized): 286 field + 85 method
  diffs, almost all absent prose constraints in Butcher's HTML adapter
  (string lengths, integer ranges, enums, defaults) and discriminator
  representation (`constant` at occurrence level vs DOM `default` in the
  type). Butcher also discards the unknown/empty distinction above.
- Spot facts: `BotFullInfo.is_bot` and `setMySettings` return are
  literal-true in DOM, tba-literal, and Butcher; `Boolean`+default in
  tba-base. `sendPoll.is_anonymous` default `true` is present only in
  the DOM IR (explicit IR rule; all other lanes lose it).
- Legacy mirror debt fields (`Video.qualities`,
  `ReplyParameters.poll_option_id`, `BotCommand.is_ephemeral`,
  `ChatJoinRequest.query_id`) are present in **all four lanes** — the
  loss is in teloxide's `custom_v2.json` mirror (196 discrepancies per
  `docs/bot-api-10.5/audit.py`), not in any parser.
  `ChecklistTask.completed_by_chat` is present in all lanes and in the
  current mirror.

## Negative controls (new checker, `ir-builder/tests/mutations.rs`)

Each mutation of the golden IR fails the semantic checker with the
shown code (never compilation/formatting):

| Mutation | Diagnostic |
| --- | --- |
| delete required field (`BotFullInfo.is_bot`) | `E_IR_DRIFT` |
| delete optional field (`User.is_premium`) | `E_IR_DRIFT` |
| narrow range (`getUpdates.limit` max 100→99) | `E_IR_DRIFT` |
| flip requiredness (`User.first_name`) | `E_IR_DRIFT` |
| literal `True` → plain `Boolean` (`BotFullInfo.is_bot`) | `E_IR_DRIFT` |
| delete enum branch (`setMySettings` denominator) | `E_IR_DRIFT` |
| break reference (`getMe` → `BotFullInfoMissing`) | `E_UNRESOLVED_REFERENCE` (+ drift) |
| `const`+`default` together on one bool | `E_BOOL_AMBIGUOUS` |
| duplicate field | `E_DUPLICATE_NAME` |

These are the #250/#503 counterexamples (numeric narrowing, Bool
requiredness/default, literal `True`, enum/union loss) re-run on the new
path. #250 stays open until these run in CI on `next` (they do, via the
new CI step) and the Rust-side gaps close.

## Metamorphic fixtures (`ir-builder/tests/metamorphic.rs`)

Synthetic mini-documents, classes separated:

- Guaranteed-equivalent (same semantic IR): inter-block whitespace,
  HTML entity encoding (`&#39;`), attribute order, inline element
  wrapping, NBSP in prose (semantic projection).
- Order-only: union member reorder — set-equal, byte-drift by design.
- Explicit refusal: missing version paragraph; trailing whitespace
  inside the version paragraph.
- Heading padding: leading and trailing whitespace within headings
  preserves identifiers and their method/object classification. Empty and
  prose headings still do not become API names.

On the frozen Teloxide snapshot, three full-document mutations each pad
636 headings with ASCII whitespace, NBSP or an inline wrapper. The IR must
match exactly after ignoring the input hash.

Pilot #2 corpus replayed on its own pinned snapshot (`f3539380…`, seed
137, scored with pilot `integrity.normalize/differences` against the
lane's own baseline; provider at tba-schema PR #4 `f31b8eab`):

| Case | Tier | DOM result |
| --- | --- | --- |
| base | baseline | correct |
| html-entities | equivalent | correct |
| split-text-nodes | equivalent | correct (was explicit rejection; fixed by text-run merge, regression `provider/tests/split_text_nodes.rs`) |
| attribute-layout | equivalent | correct |
| ascii-return-layout | equivalent | correct |
| nbsp-return-gap | equivalent | correct |
| unicode-return-gap | equivalent | correct |
| nested-inline-return | equivalent | correct |
| unordered-scalar-union | equivalent | correct |
| lexical-combination | equivalent | correct (same split-text fix) |
| return-layout-combination | equivalent | correct |
| return-punctuation | heuristic | correct |
| return-paraphrase | heuristic | heuristic_difference (7 conditional returns; separate review, not in the equivalent gate) |
| return-punctuation-and-layout | heuristic | correct |

Equivalent tier: 10/10 correct, zero silent corruption, zero crashes.
Snapshots `f3539380…` (pilot) and `2d8be93c…` (teloxide golden) were
never mixed: the pilot replay used only the pilot bytes.

## Parallel DOM-IR subset check inside test_rust_objects

`test_rust_objects` now also runs `check_dom_ir_subset()` (template in
`rust_types_check_codegen.rs`, regenerated into
`rust_types_check_tests.rs`) over 8 documented fields in 7 objects:
`BotFullInfo.is_bot`, `User.is_bot`, `User.is_premium`,
`Video.qualities`, `ReplyParameters.poll_option_id`,
`BotCommand.is_ephemeral`, `ChatJoinRequest.query_id`,
`ChecklistTask.completed_by_chat`. Legacy check runs first and is
unchanged; the DOM check reads `expected-ir.json` and asserts presence
of required **and** optional fields, requiredness, and wire type
(`True` vs `Boolean` included).

Divergences in this subset, each explained:

- `Video.qualities`, `ReplyParameters.poll_option_id`,
  `BotCommand.is_ephemeral`, `ChatJoinRequest.query_id`: documented and
  present in DOM IR, absent from the legacy `custom_v2.json` mirror —
  the old check structurally cannot report them (mirror lag, part of
  the 196-entry debt list; not a parser finding).
- `BotFullInfo.is_bot`: HTML `True` cell → DOM `const:true`+required;
  mirror carries `Boolean+default:true`; Rust `User.is_bot` is plain
  `bool`. The subset check pins the IR side; the Rust gap stays the
  known #250 debt (`W_RUST_LITERAL_GAP`), not re-litigated here.
- `User.is_bot` (`Boolean`, required) is the deliberate contrast case
  proving `True`≠`Boolean` in the same table.
- `ChecklistTask.completed_by_chat`: present in HTML, DOM IR, mirror,
  and Rust — no divergence.

Sensitivity proof: unit tests `dom_subset_rejects_deleted_required_field`
and `dom_subset_rejects_deleted_optional_field` mutate the loaded IR in
memory and require the subset checker to fail. End-to-end: deleting
`BotFullInfo.is_bot` from `expected-ir.json` makes `test_rust_objects`
fail with `DOM IR subset check failed: DOM IR missing documented field
BotFullInfo.is_bot`; the golden was restored byte-identical
(`d834768d…`) and the test passes again. Other readers (`schema.ron`
method generation) and all pre-existing gates are untouched.

## Lowering spot-check (real generated code)

`check` with the teloxide root verifies, against current generated Rust:
`GetMe => BotFullInfo`, `SetMySettings => True` — pass. And pins one
known gap with `W_RUST_LITERAL_GAP`: IR constrains `BotFullInfo.is_bot`
to literal `true`; `User.is_bot` is a plain `bool` in Rust. If either
side changes, the checker errors (`E_RUST_GAP_SET_CHANGED`) instead of
drifting silently. Full lowering parity across the 426 types is **not**
checked; that is the follow-up slice, gated on replacing the
`custom_v2.json` reader (`crates/teloxide-core/src/codegen/schema_check/`),
whose other reader (`schema.ron`) is inventoried in
`crates/teloxide-core/src/codegen/AGENTS.md`.

## Full-coverage mirror pins (replacement readiness)

Beyond the subset inside `test_rust_objects`, the ir-builder `check`
(with teloxide root) now recomputes three full drift sets and compares
them to pins: objects DOM↔`custom_v2.json` == the 196-entry audit debt
file (exact string set); methods DOM↔mirror == `method-mirror-drift.json`
(69 entries: newtypes, 11 mirror-only synthetic methods, 2 real mirror
losses, 8 multipart); methods DOM↔`schema.ron` == `ron-drift.json`
(405 entries: teloxide newtypes, sibling destination splits, multipart
derivation, scalar widths, `patch_ty` overrides). `test_rust_objects`
also recomputes the full 196-object pin in-process. Any change fails
with `E_DRIFT_PIN_CHANGED`. Reader inventory, override tables and the
ordered cutover sequence: `REPLACEMENT-READINESS.md`.

## Flipped: schema.ron is generated in-tree (2026-12-10)

Proven first in a scratch copy, then flipped in-tree:
`crates/teloxide-core/schema.ron` is now the `emit-ron` candidate
(byte-identical re-emission enforced by CI `ron-diff`;
`ron-candidate-drift.json` empty). Payloads/requester regenerated
from it: 25/25 codegen tests pass (incl. `ron_check`),
`cargo test -p teloxide-core --lib` passes (682 tests), facade
compiles, and the regenerated non-doc surface is identical to the
pre-flip output (non-doc line multiset equal across all 182 payload
files, `requester.rs`, `local_macros.rs`) — only doc comments changed
to the HTML-derived baseline. Initial scratch failures (`patch_ty`
double-apply, sibling/`TargetMessage` destination encoding, multipart
E0119 conflicts) became generator rules driven by override data.

## Schema-side swap to DOM IR (test_rust_objects + ron_check)

`get_api_schema()` now converts the DOM IR golden to the legacy
checker structs (`True` cells become `Bool{default:Some(true)}` for
checker parity; the const distinction stays pinned by the DOM
subset/full-object checks). Surfacing documented facts the mirror
hid, now fixed in Rust types: `Message.gift_upgrade_sent` (new
MessageKind), required `PollOption.persistent_id`/`UniqueGift.gift_id`,
`UniqueGiftOrigin::{GiftedUpgrade,Offer}`, `Link`+`PollMedia.link`,
`InputMediaLink`+`InputPollOptionMedia::Link`, optional
`InputRichBlockMap` zoom/width/height. Pinned checker exceptions for
legacy oneOf-handling limits: `Link`, `InputMediaLink`,
`BotSubscriptionUpdated`, `RichText`, `RichBlock`, `InputRichBlock`
removed from checking; `InputRichMessageMedia.media` ignored;
11 synthetic methods excepted in `ron_check`. Verification:
schema_check tests pass, teloxide-core lib 682 pass, workspace lib
tests pass, DOM lane check pass.

## JSON-IR flip (PR1, base e713df42)

`schema::get()` now lowers the embedded canonical IR
(`src/codegen/bot_api_ir.json`, byte-identical to the DOM lane
golden, CI `cmp`) plus `schema_overrides.json` directly to
`Schema`; `patch_schema`/`patch_ty` apply once as before.
`schema.ron` deleted; ir-builder candidate/ron-diff tooling and
pins removed (single lowering implementation in teloxide-core).
Equivalence: regeneration in base and candidate worktrees
(`TELOXIDE_CODEGEN_WRITE=1`, pinned rustfmt) produces identical
bytes for payloads/ (207 files), payloads.rs, requester.rs and
local_macros.rs; repeat regeneration in candidate is stable.
Negative controls on the embedded IR: deleting required
`BotFullInfo.is_bot` fails the DOM subset assert; literal
True->Boolean fails it too; dropping a union alternative
(`ReplyParameters.chat_id`) fails the full-object drift pin;
swapping sendMessage field order fails codegen stale-file assert
naming `send_message.rs`. No RON in normal dependency edges
(`cargo tree`); packaged teloxide-core builds standalone.
Elements-kind union removal is covered by the DOM lane golden
check, not by test_rust_objects (recorded boundary).

## Boundary / not verified

- `test_rust_objects` DOM check covers the 8-field subset against
  documented expectations plus the full 196-pin object drift;
  IR↔Rust-type lowering beyond the existing slice is follow-up.
- Live Telegram behavior; C++ server semantics for contested facts.
- The 196 legacy mirror discrepancies as Rust impact (per-field Rust
  lowering audit is follow-up work).
- Provider crate MSRV: built with rustc 1.100.1 and 1.102.0-nightly;
  no pin shipped. CI here uses the workspace nightly.
- P0-07 (tba-schema) remains open: this lane uses a research snapshot
  under its draft boundaries; starting integration is not approval of
  the whole contract. No upstream (aiogram) publication was made.
