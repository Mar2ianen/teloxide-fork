# Replacement readiness — DOM lane vs legacy codegen inputs

State at teloxide PR #510 head (provider tba-schema PR #4 `f31b8eab`,
tree `4ff3c584…`; golden IR `d834768d…` over frozen snapshot
`2d8be93c…`). This document records what is proven, what is pinned, and
the ordered steps that remain. It does not perform the cutover and does
not close #238/#250 or decide P0-07.

## Readers of the legacy inputs

| Legacy input | Reader | Role today |
| --- | --- | --- |
| `crates/teloxide-core/custom_v2.json` | `codegen::schema_check::api_schema::get_api_schema` → `test_rust_objects` (generated) | verifies hand-written Rust types against the mirror |
| `…/custom_v2.json` | `codegen::schema_check::ron_check` | verifies `schema.ron` methods against the mirror |
| `crates/teloxide-core/schema.ron` | `codegen::schema::get` (+ `patch::patch_schema`, `patch::patch_ty`) → proc macros in `payloads.rs`, `local_macros.rs`, `requests/requester.rs` | compile-time generation of payloads and requester methods |

## Equivalence evidence (all pinned, all re-run in CI)

`ir-builder check` with the teloxide root now verifies, beyond the
golden IR itself:

1. **Objects DOM ↔ mirror**: drift set computed from the IR equals the
   audit debt pin `docs/bot-api-10.5/legacy-object-field-debt.json`
   exactly (196 entries). `test_rust_objects` recomputes the same set
   in-process (full coverage, not only the 8-field subset).
2. **Methods DOM ↔ mirror**: drift pinned in `method-mirror-drift.json`
   (69 entries). Categories: teloxide newtype references in the mirror
   (`UserId`, `ThreadId`, `ChatId`, `BusinessConnectionId`,
   `ParseMode`, `EffectId`, `TopicId` — HTML says `Integer`/`String`);
   mirror-only synthetic methods (11 `*Inline` variants,
   `getChatMembersCount`, `kickChatMember`, `sendGiftChat`); two real
   mirror losses (`promoteChatMember.can_send_welcome_messages`,
   `editEphemeralMessageCaption.show_caption_above_media`); multipart
   heuristic mismatches (8).
3. **Methods DOM ↔ schema.ron**: drift pinned in `ron-drift.json`
   (405 entries). Categories:
   - teloxide newtypes (`RawTy`): `BusinessConnectionId` ×52,
     `UserId` ×44, `ThreadId` ×34, `ParseMode` ×26, `ReplyMarkup` ×25,
     `EffectId` ×24, `TopicId` ×22, `MessageId` ×20, `ChatId` ×14,
     `Seconds`, `OwnedGiftId`, `CustomEmojiId`, … — a replacement
     generator needs this exact override table, param-scoped.
   - sibling encoding of conditional destinations (18 `sibling:`
     entries): `editMessage*`, `stopMessageLiveLocation`,
     `setGameScore`, `getGameHighScores` split `chat_id`/`message_id`
     vs `inline_message_id` and `Message` vs `True` returns into
     method pairs. DOM IR carries the conditional-requiredness rules
     (`field_rules`, B013) that justify the split; the generator must
     encode the same split or keep the sibling table as data.
   - multipart (32): provider heuristic `multipart=true` for
     file-sending methods where RON lists `[]` (generation derives it
     downstream), and RON-explicit lists for `answer*Query.result` /
     `savePreparedInlineMessage.result` where the heuristic says false.
     Replacement must derive the param list from IR `rules`
     (`MultipartReference`) plus these 5 explicit entries.
   - scalar widths (`u32`/`i64`/…) and `Url`/`DateTime` are RON-side
     choices; `patch_ty` has 11 entries (3 `Url`, 8 `DateTime`) that a
     replacement must carry as explicit overrides with the same list.
4. **Doc generation inputs**: `DOC_PATCHES` (19 `Target::` entries in
   `patch.rs`) fix doc links/descriptions at generation time. DOM IR
   descriptions are provider-extracted text including link targets;
   the replacement doc emitter needs the `intra_links` rewriting and
   this patch table as data, or the generated rustdoc changes.

## Mutation sensitivity of the new checks

Deleting a documented required field (`BotFullInfo.is_bot`) or optional
field (`Video.qualities`) from the IR fails `test_rust_objects` via the
DOM check (`DOM IR missing documented field …`), and unit tests pin
both cases. Changing any drift set (new or resolved) fails the
ir-builder mirror checks with `E_DRIFT_PIN_CHANGED` until the pin file
is updated deliberately. Regenerate pins only via
`tba-dom-ir drift <pinned.html> <teloxide-root> <tool-dir>` and review
the diff as a contract change.

## Candidate generation (implemented, not yet wired in)

`tba-dom-ir emit-ron` generates a candidate `schema.ron` from the DOM
IR plus `ron-overrides.json` (extracted from the current RON and
`patch.rs` by `extract_overrides.py`: 494 param/return type overrides
covering newtypes and scalar widths, the 11 `patch_ty` entries,
validation hooks, sibling markers, explicit multipart lists, and
`tg_category`/`tg_doc`/`tg_categories`/`api_version`). The structural
diff against the current file is pinned in `ron-candidate-drift.json`
(845 entries) and enforced in CI by `tba-dom-ir ron-diff`. Residual
categories, all expected:

- doc rendering: 701 `doc-md` + 142 `doc-links` — IR now carries link
  targets and a markdown rendering (`description_md`); measured:
  plain-text+link-wrap (701) beats md-rendering (728) against the
  hand-written RON docs, whose wording diverges from the current
  HTML (e.g. `sendMessage.chat_id`). Adopting HTML docs changes
  generated rustdoc text; that change is pinned here deliberately,
  not forced to zero by per-doc overrides.
- `patch_ty` applied by the candidate (6 param types differ from the
  pre-patch file exactly as `patch.rs` prescribes).
- sibling encoding is now generated: synthetic `*Inline`/alias
  methods are emitted from override data, destination params follow
  the sibling/destination override tables (incl. `getGameHighScores`
  synthetic `TargetMessage`).
- multipart derivation was measured and rejected: explicit lists
  conflict with manual `MultipartPayload` impls (E0119); candidate
  emits explicit lists only from overrides, `[]` otherwise.
- notes (2 methods).

## Ordered cutover (each step reversible, legacy readers removed last)

1. **Objects check source swap** — `test_rust_objects` reads DOM IR
   instead of `custom_v2.json` as the schema side; Rust-side checking
   (exceptions, renames, flattening) stays. Gate: same exceptions list,
   drift pin becomes the IR↔HTML golden (already enforced by the lane).
2. **ron_check source swap** — compare `schema.ron` against DOM IR
   methods (the `ron-drift.json` pin becomes the expected set).
3. **schema.ron generation** — candidate generator implemented (see
   above); diff against current `schema.ron` in CI is pinned to the
   residual categories. Scratch proof (2026-12-10): teloxide-core
   built and fully tested against the candidate RON in a scratch copy
   (682 lib tests pass, teloxide facade compiles); after regenerating
   payloads/requester from the candidate, the non-doc line multiset of
   all 182 payload files plus `requester.rs`/`local_macros.rs` is
   identical to current output — the only generated-output diff is
   doc comments. Remaining to flip the source: doc link
   targets in the IR landed (doc residual measured at 843 entries —
   hand-edit wording variance, see above) and an
   explicit decision on sibling/`TargetMessage` destination encoding;
   then flip `codegen::schema::get` source behind the same diff gate.
4. **Mirror deletion** — remove `custom_v2.json`/`schema.ron` only
   after steps 1–3 run in CI on `next` and a full regeneration +
   workspace test pass shows no generated-code churn beyond the
   intended contract changes (each such change needs its own entry,
   e.g. under #357 for breaking ones like the `is_bot` literal).

## Remaining blockers / not verified

- Rust-type lowering exceptions (renames, ignored fields, discriminator
  handling) are teloxide policy with no HTML source; the DOM check
  pins IR↔mirror, not IR↔Rust, beyond the existing lowering slice.
- Enum lowering: HTML `one_of` values are hand-modelled Rust enums in
  `types/`; DOM IR carries the values, generation of those enums is
  out of scope for the payloads replacement.
- Provider governance: P0-07 (tba-schema) still open; the snapshot is
  research-pinned, not an approved production dependency.
- MSRV/toolchain: ir-builder builds on the CI nightly; no MSRV claim.
- Live behavior and C++ server semantics were not tested.
