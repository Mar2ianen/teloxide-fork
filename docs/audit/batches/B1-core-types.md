# B1 — Core types (`teloxide-core/src/types.rs`, `teloxide-core/src/types/**`)

Audit batch B1, Teloxide Fork. HEAD audited: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`.
This is a static code audit of the Bot API types subsystem. No source files outside
this report were modified.

## Scope

- In scope (read in full or in structured sections, plus grep-wide statistics):
  `crates/teloxide-core/src/types.rs` (723 lines) and
  `crates/teloxide-core/src/types/**` — 237 `.rs` files, 37,907 lines
  (233 `.rs` files at the top level plus 4 in the `non_telegram_types/` and
  `percentage/` subdirectories; the 238th file in the tree is
  `types/AGENTS.md`).
  Total audited surface: 38,630 lines of Rust.
- Key files read entirely: `types.rs`, `message_entity.rs`, `utf16_offset.rs` +
  `utf16_offset_tests.rs`, `wire_decode.rs`, `wire_policy.rs`,
  `unique_json_value.rs`, `message_policy.rs`, `update_policy.rs` and the other
  `*_policy.rs` helpers, `input_file.rs`, `chat_id.rs`, `user_id.rs`,
  `recipient.rs`, `seconds.rs`, `percentage.rs`, `rgb.rs`, `live_period.rs`,
  `dice.rs`, `background_fill.rs`, `star_amount.rs`, `rich_message.rs`,
  `input_message_content.rs` (decoder portion), `chat.rs`, `user.rs`,
  `bot_full_info.rs`, `story.rs`, `chat_permissions.rs`, `until_date.rs`,
  `mime.rs`, `mask_position.rs`, `unit_true.rs`, `unit_false.rs`,
  `message_id.rs`, `thread_id.rs`, `bot_subscription_updated.rs`,
  `keyboard_button_poll_type.rs`, `maybe_inaccessible_message.rs`,
  `inaccessible_message.rs`, `poll_answer.rs`, `message_reaction_updated.rs`.
- Large files read by major sections (struct definitions, manual
  (de)serializers, getters, tests): `message.rs` (5,217 lines),
  `update.rs` (2,018 lines), `inline_query_result.rs` (1,523 lines),
  `input_media.rs` (1,045 lines), `input_rich_message.rs` (1,040 lines),
  `chat_full_info.rs` (1,020 lines), `input_message_content.rs` (899 lines),
  `chat_member.rs` (852 lines), `rich_message.rs` (847 lines).
- Remaining ~200 files: sampled (headers, derives, serde attributes, getters)
  plus `grep`-based statistics over the whole tree (derives, `#[serde(...)]`
  attributes, `unsafe`, `TODO`/`FIXME`, `unwrap`/`expect`, `#[cfg(...)]`,
  test attributes).
- Related tests read/grepped: all `#[cfg(test)]` modules inside the scope
  (406 test functions by attribute count), and external test files in
  `crates/teloxide-core/tests/` that exercise types (see Test coverage).
- Out of scope: payloads/requests generation, transport, dispatcher,
  framework crates, and the code generator itself. Cross-references to them
  are noted only where a types file depends on them (e.g. a macro defined
  outside the scope, `crate::local_macros`).
- Executed verification (this audit only):
  `TMPDIR=<wt>/target/tmp cargo test -p teloxide-core --lib -- types::`
  → **PASS: 405 passed, 0 failed, 1 ignored** (the ignored test is the
  exhaustive Unicode scalar-space check, `message_entity.rs:913`).
  External integration tests under `crates/teloxide-core/tests/` were
  **not run** in this batch (read only).

Generation statistics (grep over the scope, HEAD above):

| Metric | Count |
|---|---|
| `.rs` files in `types/**` | 237 |
| Lines in `types/**/*.rs` (+ `types.rs`) | 37,907 (+723) |
| `pub struct` / `pub enum` / `pub type` declarations (grep) | 464 / 82 / 3 |
| Files containing a `Serialize, Deserialize` derive | 207 of 237 |
| Files with a manual `impl Deserialize` | 20 (35 impl blocks incl. helpers) |
| Files with `DO NOT EDIT` / generated-file markers | 0 |
| `unsafe` blocks | 0 |
| `#[serde(tag = ...)]` occurrences | 35 |
| `#[serde(other)]` occurrences | 1 |
| `#[serde(untagged)]` occurrences | 26 (in 13 files) |
| `#[serde(flatten)]` occurrences | 91 |
| `deny_unknown_fields` occurrences | 1 |
| `skip_serializing_none` (serde_with) occurrences | 332 (153 files) |
| `schemars` mentions (all `cfg_attr(test, ...)`) | 653 (220 files) |
| `TODO`/`FIXME` matches | 19 (incl. 4 `no_run` doctest `todo!()`) |
| Inline test functions (`#[test]`/`#[tokio::test]`) | 406 in 99 files; 138 files have none |

## Architecture

### Purpose and responsibility

`teloxide-core/src/types` owns the public Telegram Bot API value model:
request/response payload objects, incoming update objects, typed identifiers,
discriminator enums, and the wire (de)serialization rules for all of them.
`types.rs` is a flat re-export hub: it declares ~233 modules and re-exports
their public items, plus four hand-written serde helper modules
(`serde_opt_date_from_unix_timestamp`, `serde_date_from_unix_timestamp`,
`option_url_from_string`, `option_msg_id_as_int`, `vec_msg_id_as_vec_int`,
`types.rs:476-723`) and the `prefix_giveaway_message_id` prefix helper
(`types.rs:480`).

### Codegen vs hand-written

The files in this scope are **hand-maintained, not generated in place**:
no file carries a `DO NOT EDIT`/generated marker (grep: 0 hits), and the bulk
of the code is serde derives with hand-written doc comments linking the
official Bot API docs (e.g. `user.rs:5-7`, `chat.rs:6-7`).

What exists instead of file-level codegen:

1. **Declaration-style local macros** for repetitive wire/public type pairs:
   `input_media_wire!` (`input_media.rs:40-78`),
   `rich_wire_struct!` / `rich_tagged_input!`
   (`input_rich_message.rs:8-76`, the latter invoking `tagged_wire!` at
   `input_rich_message.rs:62`, a macro defined outside this scope in
   `crate::local_macros`), and the `rich_text_from!` / `rich_text_wrapper!` /
   `rich_text_link!` / `rich_text_block!` family (`rich_message.rs:368-421,618-630`).
2. **Clustered manual (de)serializers** for the few shapes serde derives
   cannot express order-independently or safely: `Message`/`MediaKind`
   (`message.rs:291-478,1380-1458`), `Update`/`UpdateKind`/`StoredUpdate`
   (`update.rs:40-84,709-863`), `InputMessageContent`
   (`input_message_content.rs:50-154`), `InputRichMessage` wire decoding
   (`input_rich_message.rs:201-258`), `RichText`/`RichTextObject`/`RichBlock`
   (`rich_message.rs:92-119,207-366,538-579`), `KeyboardButtonPollType`
   (`keyboard_button_poll_type.rs:27-93`), `InputPollOption`, `ButtonRequest`,
   `MaybeInaccessibleMessage`, `PollAnswer`/`MessageReactionUpdated`
   actor selection, `BotSubscriptionState`, `LivePeriod`, `Percentage`,
   `Rgb`/`Argb`, `True`/`False`, `UntilDate`, `Mime`.
3. **Pure policy modules extracted from the serde code** so the rules can be
   tested (and, per their module docs, extracted for formal verification)
   independently of serde: `message_policy.rs` (discriminator codes,
   compatibility pairs, field-ownership matrix), `update_policy.rs`
   (update-id state machine, stored-update envelope actions),
   `wire_policy.rs` (actor shape/key selection, used by `PollAnswer` and
   `MessageReactionUpdated`), `inaccessible_message_policy.rs`
   (`date == 0`, `inaccessible_message_policy.rs:13-15`),
   `chat_permissions_inheritance.rs`, `percentage/percentage_policy.rs`,
   `message_link_policy.rs`, `ephemeral_address_policy.rs`,
   `utf16_offset.rs` (boundary-table binary search, kept "independent of
   string iteration so it can be translated separately",
   `utf16_offset.rs:1-4`).

Two in-code comments tie the hand-maintained files to an external codegen IR:
`dice.rs:25-37` and `background_fill.rs:62-75` record frozen Bot API 10.5
fixtures and state that the current codegen IR does not represent dependent
numeric ranges, so these ranges are intentionally *not* enforced at runtime.
There is no generator output in this scope to diff against; sync between
these files and any canonical IR is manual (see Open questions).

### Serialization model

The dominant pattern (207/237 files) is:

```rust
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct User { /* pub fields, Option for optional Bot API fields */ }
```

Conventions that follow from the derives and attributes (counts above):

- **Presence/null conflation.** `Option<T>` fields deserialize identically
  from absent and from explicit `null`, and serialize by omission when
  `None` (`skip_serializing_none`, 332 hits). Plain `bool` flags use
  `#[serde(default, skip_serializing_if = "std::ops::Not::not")]`:
  absent = `false`, and `false` is omitted on serialize. Wire presence is
  therefore *not* preserved by round-tripping through these structs.
- **Flattened kind enums.** Most objects are `Struct { id, #[serde(flatten)] kind }`
  (91 `flatten` hits), e.g. `Chat` (`chat.rs:11-17`), `Message`
  (`message.rs:39-103`), `MessageEntity` (`message_entity.rs:16-25`).
- **Discriminators, three mechanisms.**
  (a) Internally tagged serde enums (`tag = "type"` etc., 35 occurrences),
  e.g. `ReactionType` (`reaction_type.rs:8-35`), `MessageOrigin`
  (`message_origin.rs:10-47`), `ChatMember` status, `BackgroundType`.
  (b) Untagged enums (26 occurrences) whose meaning depends on serde trying
  variants in declaration order — e.g. `ChatKind::Public` before
  `ChatKind::Private` (`chat.rs:21-26`), the raw cached/non-cached pairs in
  `InlineQueryResult` (`inline_query_result.rs:136-220`), `Recipient`
  (`recipient.rs:12-21`). Serde buffers untagged/flatten content, which is
  also where duplicate-key information can be lost (see B1-D02).
  (c) Hand-written order-independent dispatch over a duplicate-checked
  `serde_json::Value` for `MessageKind`, `MediaKind`, `UpdateKind` and the
  rich-input decoder (see below).
- **Aliases are rare** (`alias` attribute: 12 hits), e.g. renamed fields via
  `#[serde(rename = ...)]` (130 hits).

### Unknown-data handling (four tiers, inconsistent)

1. **Whole-payload preservation.** `UpdateKind::Error(Value)`
   (`update.rs:233`) captures any undecodable or unknown update payload as a
   raw JSON value; `decode_update_kind` (`update.rs:724-781`) routes
   zero/multiple known keys and per-variant decode failures there instead of
   erroring. `UpdateKind::Malformed(QuarantinedUpdate)` (`update.rs:245,250-253`)
   additionally preserves the original raw JSON text for payloads rejected
   by polling transport, with a strict single-`update_id` check
   (`update.rs:454-490`). `StoredUpdate` (`update.rs:305-452`) is a
   *persistence* envelope (format/version/kind, `deny_unknown_fields` at
   `update.rs:371` — the only occurrence in the scope) that round-trips
   both forms without mistaking them for Telegram wire format.
2. **Opaque-content preservation.** `MessageKind::Unknown`
   (`message.rs:183,1001-1051`) keeps unrecognized content fields as a
   `Map<String, Value>` plus separately typed `MessageCommonMetadata`, with
   guards that known fields cannot be smuggled into the opaque map
   (`message.rs:879-921,1030-1038`). `MessageCommon.api_kwargs`
   (`message.rs:1141-1145`) captures extra *top-level* fields of recognized
   common messages only; its own doc states nested media/service/header
   unknown fields are *not* preserved (`message.rs:837-846`).
3. **Variant-level preservation.** `RichBlock::Unknown(Value)`
   (`rich_message.rs:519-524`), `RichTextObject::Unknown(Value)`
   (`rich_message.rs:170-171`), `BotSubscriptionState::Unknown(String)`
   (`bot_subscription_updated.rs:14-24`) preserve future discriminators.
   `MessageEntityKind::Unknown` (`message_entity.rs:376-381`) falls back via
   `#[serde(other)]` but stores no payload (see B1-D11).
   `KeyboardButtonPollType` deliberately *reinterprets* omitted/unknown
   `type` as `Any` (`keyboard_button_poll_type.rs:58-63,84`) rather than
   preserving it.
4. **Default drop.** Every other derived struct silently ignores unknown
   fields on decode and loses them on re-serialize (only one
   `deny_unknown_fields` in the scope, on the private stored-update
   envelope). See B1-D03.

### Duplicate keys and conflicting discriminators

Duplicate *decoded* JSON keys are a stated correctness concern
(`unique_json_value.rs:8-14`). Enforcement exists on the hand-written paths:

- `UniqueJsonValue` (`unique_json_value.rs:112-119`) builds a `Value` tree
  while rejecting duplicate keys recursively; used by `MessageKind`
  (`message.rs:296`), `MediaKind` (`message.rs:1385`), `Update`
  (`update.rs:71`) and `UpdateKind` (`update.rs:715`).
- `wire_decode::UniqueKeyMap` / `buffer_until_tag`
  (`wire_decode.rs:94-129,252-299`) reject duplicates for the rich-input
  decoder, including a late-`type`-tag buffering path that preserves raw
  JSON (`wire_decode.rs:235-250`).
- `InputRichMessage::from_wire` pre-validates with
  `validate_unique_json_keys` (`input_rich_message.rs:228-232`).

Elsewhere (derived structs, `RichText`/`RichBlock` plain-`Value` dispatch,
non-rich `InputMessageContent` fields) duplicates are governed by serde's
default buffering/merging behavior. See B1-D02/B1-D07.

Dispatch policy for messages is centralized in `message_policy.rs` +
`message.rs:506-784`: exactly one content discriminator must be present,
with three documented compatibility pairs — animation/document → animation,
venue/location → venue, photo/live_photo → live_photo
(`message_policy.rs:126-172`) — every other combination is
`CONFLICTING_DISCRIMINATORS` and a hard decode error (`message.rs:691-693`).
Auxiliary fields (`caption`, `entities`, …) must be owned by the selected
variant (`message_policy.rs:174-220`, enforced at `message.rs:704-710`).
Updates instead require exactly one known kind key, otherwise
`UpdateKind::Error` (`update.rs:725-727`).

### Typed IDs and numeric wrappers

- `ChatId(pub i64)`, `UserId(pub u64)`, `StoryId(pub u64)`,
  `BusinessConnectionId(pub String)`, `RequestId(pub i32)` are
  `#[serde(transparent)]` numbers/strings. `MessageId(pub i32)` is *not*
  transparent: it (de)serializes as a `{"message_id": n}` object
  (`message_id.rs:16-30`, with an explanatory comment at `:18-27`), with
  `option_msg_id_as_int`/`vec_msg_id_as_vec_int` helpers (`types.rs:619-723`)
  for the integer contexts. `ThreadId` serializes as a bare number via its
  raw `i32` (`thread_id.rs:38-64`) — the opposite choice, documented in
  place.
- `ChatId::to_bare` (`chat_id.rs:66-79`) decodes Bot API marked ids into
  MTProto bare peers using hard-coded range constants (`chat_id.rs:109-114`);
  out-of-range values are *guessed* into User/Channel (see B1-D22).
  Cross-type `PartialEq<UserId> for ChatId` and symmetric impl exist
  (`chat_id.rs:88-92`, `user_id.rs:64-69`).
- Enforced-range wrappers: `Percentage` (0–100, rejects >100 on decode and
  panics in `from_u8`, `percentage.rs:17-57`), `Rgb` (rejects >24-bit wire
  values, `rgb.rs:76-84`; `Rgb::from_u32` silently truncates instead,
  `rgb.rs:36-46`, documented), `LivePeriod` (0x7FFFFFFF sentinel ↔
  `Indefinite`, `live_period.rs:60-105`), `Seconds` (transparent `u32`),
  `True`/`False` (bool-valued unit types rejecting the opposite boolean,
  `unit_true.rs:23-52`, `unit_false.rs:18-52`).
- Dates are `i64` Unix seconds via `serde_timestamp` (`types.rs:484-488`),
  rejecting timestamps outside `chrono`'s range; `UntilDate` adds the
  `0 = Forever` sentinel with documented normalization
  (`until_date.rs:6-19`). One exception: `MessageOrigin` dates carry
  `#[serde(default, ...)]` (see B1-D06).

### UTF-16 entity offsets

Telegram entity `offset`/`length` are UTF-16 code units
(`message_entity.rs:20-24`). Conversion is scalar-boundary based, not
grapheme based:

- `Utf16OffsetMap::new(text)` (`message_entity.rs:57-78`) builds a sorted
  `(utf16_offset, utf8_byte_offset)` boundary table with one entry per
  Unicode scalar (plus the end boundary), capacity-tuned for short/long
  strings. Lookup is binary search in `utf16_offset::byte_offset_in`
  (`utf16_offset.rs:5-19`); `byte_range_in` (`utf16_offset.rs:26-47`)
  rejects zero-length ranges and `checked_add` overflow. Offsets inside a
  surrogate pair are absent from the table, hence rejected — verified
  against an independent oracle in tests including a pinned Unicode 17
  corpus (`message_entity.rs:393-394,883-999`) and an external differential
  test (`tests/utf16_lean_differential.rs`).
- Three parsers with deliberately different strictness:
  `MessageEntityRef::parse` = lossy (`message_entity.rs:277-332`): malformed
  ranges are dropped, *except* zero-length entities at a valid boundary are
  kept as empty ranges (legacy behavior, `:321-325`).
  `parse_checked` (`:283-308`) rejects zero-length as `Empty`, overflow as
  `Overflow`, anything else unmappable as `InvalidBoundary`, reporting the
  original entity index. `MessageEntityRef::text()` slices
  `&message[range]` (`:229-231`) and is safe because the private fields can
  only be built by these parsers. `Message::parse_entities` /
  `parse_caption_entities` use the lossy parser (`message.rs`, `parse_entities`).
- `MessageEntity` itself performs **no validation at construction or
  deserialization**: `offset`/`length` are bare `usize` (`message_entity.rs:21-24`),
  all `const fn` builders accept any values (`:120-217`). Validity is only
  decidable against a text, at parse time.

### InputFile

`InputFile` (`input_file.rs:43-50`) is a Clone+Debug (not Serialize-derive)
enum-backed source: async reader (`Read`), local path, in-memory `Bytes`,
URL, or Telegram `file_id`. It serializes to `attach://{uuid}` for local
sources or verbatim URL/file-id otherwise (`:261-310`); standalone JSON
deserialization goes through `parse_file_reference` (`:66-99`), which
accepts only http(s) URLs with a host or bare file-id-shaped strings and
rejects `attach://`. Equality compares filename + source, with readers
compared by `Arc` identity and the lazy attachment id ignored
(`:116-128`). Reader-backed clones share one outcome channel: the first
consumer either streams (sole owner) or buffers the whole reader and
publishes `Ready/Failed/Cancelled` to later clones (`:528-603`). A
wasm32/emscripten+`workers` variant replaces streaming with
`into_fetch_part` (memory-only uploads) (`:394-415`).

### Architecture diagram

```mermaid
flowchart TD
    subgraph IN["Incoming wire (JSON)"]
        W["getUpdates / webhook payload"]
        U["Update manual visitor<br/>update.rs:40-84"]
        MK["MessageKind manual classifier<br/>message.rs:291-478"]
        MD["MediaKind manual classifier<br/>message.rs:1380-1458"]
    end
    subgraph DUP["Duplicate-key gate"]
        UJ["UniqueJsonValue<br/>unique_json_value.rs:112-238"]
    end
    subgraph POL["Pure policy modules"]
        MP["message_policy.rs<br/>discriminator + ownership"]
        UP["update_policy.rs<br/>id state / stored envelope"]
        WP["wire_policy.rs +<br/>inaccessible_message_policy.rs"]
    end
    subgraph MODEL["Typed model (237 files)"]
        T["Structs + tagged/untagged enums<br/>(serde derives)"]
        G["Getters on Message/Chat/User/..."]
        ENT["MessageEntity + Utf16OffsetMap<br/>message_entity.rs / utf16_offset.rs"]
    end
    subgraph UNK["Unknown-data tiers"]
        E1["UpdateKind::Error(Value)"]
        E2["MessageKind::Unknown + api_kwargs"]
        E3["Rich*::Unknown(Value) /<br/>BotSubscriptionState::Unknown(String)"]
        E4["default: unknown fields dropped"]
    end
    subgraph OUT["Outgoing wire"]
        S["Serialize derives / manual Serialize"]
        IF["InputFile multipart parts<br/>input_file.rs"]
        RICHI["InputRichMessage wire decode<br/>via wire_decode.rs"]
    end
    subgraph STORE["Persistence (not Bot API wire)"]
        SU["StoredUpdate envelope<br/>update.rs:305-452"]
        QU["QuarantinedUpdate raw JSON"]
    end

    W --> U --> UJ
    U --> MP
    MP --> MK --> MD
    MD --> T
    U -->|"exactly one kind key"| T
    U -->|"0 / multiple / malformed"| E1
    MK -->|"no known discriminator"| E2
    T -->|"future type tag"| E3
    T -->|"future fields"| E4
    ENT --> G
    WP --> T
    T --> S --> IF
    RICHI --> T
    U -.->|"malformed with valid id"| QU
    QU --> SU
    T -.-> SU
```

## Contracts & invariants

Derived from the code (not from external docs). "Enforced" means the code
rejects or cannot represent the violation; "conventional" means it is
documented/typed as `Option`/doc-comment only.

**Presence and defaults**

- `Option<T>`: absent ≡ `null` on decode; omitted on encode when `None`
  (via `skip_serializing_none` on most structs, 332 hits). Enforced by serde.
- `bool` flags with `#[serde(default, skip_serializing_if = Not::not)]`:
  absent ≡ `false`; `false` omitted on encode. Enforced by serde.
- Required non-`Option` fields: missing → decode error, except where
  `#[serde(default)]` is present (311 `default` hits). The notable silent
  case is `MessageOrigin.date` (B1-D06).
- Presence of three `ChatPermissions` fields (`can_manage_topics`,
  `can_react_to_messages`, `can_edit_tag`) *is* semantically preserved via
  `Option<bool>` + `present_bool` (`chat_permissions.rs:281-295`) and
  inheritance rules (`chat_permissions_inheritance.rs:9-16`): omitted
  `can_manage_topics` inherits `can_pin_messages`, `can_react_to_messages`
  inherits `can_send_messages`, `can_edit_tag` inherits `can_pin_messages`;
  explicit values win; encoding always emits effective booleans
  (`chat_permissions.rs:297-319`). This presence-awareness is the exception,
  not the pattern.

**Discriminators**

- Message content: exactly one discriminator; conflicts are a hard error
  except the three compatibility pairs (animation/document, venue/location,
  photo/live_photo), which canonicalize to animation/venue/live_photo
  respectively (`message_policy.rs:126-172`, `message.rs:772-784` also
  validates the losing alias payload). Classification is key-order
  independent (`message.rs:671-714`).
- Auxiliary media fields are owned per selected variant; orphaned known
  fields are rejected (`message.rs:704-710`, matrix tested at
  `message_policy.rs:289-366`).
- Updates: exactly one known kind key is required for a typed variant;
  zero/multiple/unknown/malformed → `UpdateKind::Error(Value)` with the
  object preserved, *not* a decode error (`update.rs:724-781`). Duplicate
  decoded `update_id` is a hard error (`update.rs:61-66`); duplicate other
  keys are rejected while buffering (`update.rs:68-70`).
- Internally tagged enums: `tag` must be present and a known string variant
  (serde derive); there is no fallback variant in 34 of 35 tagged enums
  (B1-D01). Untagged enums: first matching variant in declaration order
  wins (serde semantics relied upon at `chat.rs:21-26`,
  `inline_query_result.rs:136-220`).
- `MaybeInaccessibleMessage`: a message whose `date` timestamp is `0`
  decodes as `Inaccessible` and reserializes with `date: 0`
  (`maybe_inaccessible_message.rs:43-60`, `inaccessible_message.rs:27-40`);
  any other date decodes as `Regular`. Decoding goes through a full
  `Message` first, so the minimal `{chat, message_id, date}` shape works
  only because it parses as `MessageKind::Empty`.
- Actor selection: when both `user` and a chat actor field are present, the
  chat wins (`wire_policy.rs:24-47`); neither present is a decode error in
  `PollAnswer`/`MessageReactionUpdated` (`poll_answer.rs:46-52`,
  `message_reaction_updated.rs:64-72`).

**Numbers, dates, ranges**

- Wire integers are range-checked by the Rust field type at decode
  (`u8`/`i32`/`u64` overflow in JSON → serde error). Semantic Bot API
  ranges in doc comments (e.g. `Birthdate` day 1–31 `birthdate.rs:9-12`,
  dice values `dice.rs:15-17`, `StarAmount.nanostar_amount`
  `star_amount.rs:15-18`, gradient rotation 0–359
  `background_fill.rs:41-43`) are **not** enforced except for `Percentage`
  and `Rgb` (B1-D04).
- Unix timestamps: `i64` seconds through `serde_timestamp`
  (`types.rs:484-488`); values outside `chrono::DateTime` range are decode
  errors (`invalid timestump`, B1-D17). Fractional seconds are truncated
  on serialize (`DateTime::timestamp()`), so sub-second precision is lost
  in round-trip for all date fields. `UntilDate::Date(epoch)` serializes
  to `0` and decodes to `Forever` (documented, `until_date.rs:9-19`).
  Negative (pre-1970) timestamps are accepted everywhere.
- `UpdateId::as_offset` returns `i64` (`u32 as i64 + 1`) so `u32::MAX`
  does not wrap (`update.rs:694-707`).

**Entities / UTF-16**

- Offsets/lengths are UTF-16 code units; conversion accepts only Unicode
  scalar boundaries (surrogate interiors rejected), including boundaries
  inside grapheme clusters/ZWJ sequences (`message_entity.rs:884-910` tests).
- `parse` (lossy) never panics and may silently drop entities; it keeps
  zero-length entities at valid boundaries. `parse_checked` rejects
  zero-length, overflow, and unmappable ranges with typed reasons and the
  original index (`message_entity.rs:97-115,283-308`).
- `Utf16OffsetMap::range` rejects zero-length (`utf16_offset.rs:31-33`);
  `byte_offset` accepts the end boundary (`message_entity.rs:87-94`).

**Unknown and malformed input**

- Unknown *fields*: dropped by default everywhere except
  `MessageCommon.api_kwargs` (top level only) and the top-level object of
  `UpdateKind::Error`/`MessageKind::Unknown` (B1-D03).
- Unknown *update kinds* / malformed known-kind payloads: preserved as
  `UpdateKind::Error(Value)` (message_id not duplicated inside it,
  `update.rs:225-233`). Unknown *message content*: `MessageKind::Unknown`
  with opaque content and no typed getters (`message.rs:175-183`).
- Unknown discriminators inside typed objects (reaction/message-origin/
  background/chat-member/…): hard decode error of the containing object;
  only at `Update` level does this degrade to `Error(Value)` (B1-D01).
- `MessageApiKwargs` and `UnknownMessageContent` cannot be constructed
  (via their public APIs) with known Bot API field names
  (`message.rs:875-889,906-921,1025-1038`); their `Debug` impls expose only
  field counts (`message.rs:851-855,1015-1023`), unlike `UpdateKind::Error`
  (B1-D21).

**Construction-time invariants (mostly absent)**

- Most structs have all-`pub` fields (464 `pub struct` declarations), so
  invalid states (e.g. `Dice { value: 255 }`, `MessageEntity` with
  overflowing offsets, `ChatId(0)`) are freely constructible; validation
  happens, if at all, at decode. Exceptions with private fields and
  guarded constructors: `InputRichMessage` (exactly one of
  blocks/html/markdown enforced even at decode, `input_rich_message.rs:80-94,243-252`),
  `MessageApiKwargs` (guarded insert), `UnknownMessageContent::try_new`,
  `QuarantinedUpdate::new` (strict id check, `update.rs:263-274`),
  `StoredUpdate::try_from_update` (id-match check, `update.rs:321-340`).
- No public type in the scope carries `#[non_exhaustive]` (see B1-D19).

**InputFile**

- `Eq`: filename + source must match; readers compare by shared identity;
  two distinct reader-backed values are unequal even with equal bytes
  (`input_file.rs:116-130`). There is no `Hash` impl.
- `Serialize` is one-way for local sources: it emits `attach://…`, which
  `parse_file_reference` refuses to decode (`input_file.rs:87-89,304-310`).
- The attachment id is lazy (`OnceCell`, `input_file.rs:47,218-221`) and
  *not* therefore stable across pre-initialization clones (B1-D10,
  documented at `input_file.rs:208-217`).

**Panic paths in production code (complete inventory by grep)**

Justified by an invariant proved at the call site (still `unwrap`/`expect`):

- `Seconds::chrono_duration` (`seconds.rs:31-35`): `u32` always fits
  `chrono::Duration::try_seconds`.
- `UserId::url` (`user_id.rs:18-20`): formatting a `u64` into a fixed
  `tg://` template always parses.
- `StoredUpdate` decode `expect("checked above")` ×3 (`update.rs:431-437`):
  presence guaranteed by `stored_update_action` (`update_policy.rs:52-75`).
- `decode_update_kind` (`update.rs:729-732`): count checked immediately above.
- `wire_decode::buffer_until_tag` `unreachable!` (`wire_decode.rs:274-278`):
  guarded by the preceding `all(Value)` check.

Not justified by a type invariant (wire/user-controlled data reaches them) —
see B1-D05: `User::tme_url` (`user.rs:69-71`), `BotFullInfo::username`
(`bot_full_info.rs:69-71`, undocumented panic; `_opt` variants exist at
`:73-89`), `BotFullInfo::tme_url` (`:99-101`), `Message::url_of`
(`message.rs:3398-3440`), `Story::url` (`story.rs:20-33`).

There is **no `unsafe` code anywhere in the scope** (grep: 0 matches), so
there are no unjustified-`unsafe` findings; memory-safety risk is limited
to logic panics, stack growth on deeply nested payloads (mitigated in
`Update` by `stacker::maybe_grow`, `update.rs:82,714`), and allocation
behavior (B1-D09, B1-D12).

**Features/targets (inside the scope)**

- The only non-test `#[cfg]` feature gate in the scope is
  `feature = "workers"` combined with `target_os = "emscripten"` /
  `target_arch = "wasm32"` in `input_file.rs` (17 occurrences, e.g.
  `:1,10-17,349-415`): on wasm32 non-emscripten targets and on
  emscripten+workers, reader/path uploads are compiled out and
  `InputFile::file`/`read` fail at send time instead. All other files are
  target- and feature-independent within the scope.
- `#[cfg_attr(test, derive(schemars::JsonSchema))]` appears in 220 files
  (653 hits): JSON Schema derivation is a *test-only* surface of this
  crate, not available to downstream builds (B1-D18).
- External crates used by the scope (by `use` grep): `serde`, `serde_json`,
  `serde_with`, `chrono`, `derive_more`, `reqwest` (`Url`, multipart),
  `url`, `mime`, `rgb`, `bytes`, `tokio`, `futures`, `tokio_util`,
  `takecell`, `rc_box`, `once_cell`, `stacker` (in `update.rs`), plus
  dev-only `schemars`, `proptest`, `cool_asserts`, `pretty_assertions`.
  `serde_json::value::RawValue` is used in `wire_decode.rs:7`,
  `update.rs:7`, `input_message_content.rs:3` — i.e. the crate must enable
  serde_json's raw-value support somewhere outside this scope.

## Defects

Severity scale: **critical** = exploitable/memory-unsafe/crash-on-normal-use;
**high** = broad correctness or forward-compatibility failure on realistic
inputs; **medium** = incorrect or lossy behavior in bounded situations,
panic on controllable data, or contract inconsistency that can drop data;
**low** = maintenance hazard, minor perf cost, cosmetic/contract wart.

| ID | Severity | Evidence (file:line) | Description | Recommendation |
|---|---|---|---|---|
| B1-D01 | high | `crates/teloxide-core/src/types/reaction_type.rs:8-35`; `message_origin.rs:10-47`; `background_type.rs:11-17`; `chat_member.rs:25`; sole fallback at `message_entity.rs:380`; catch-all only at `update.rs:734-741` | 34 of 35 internally-tagged enums have no unknown-variant fallback (only `MessageEntityKind` has `#[serde(other)]`). A single new Telegram discriminator value (new reaction type, message origin, background type, member status…) fails decoding of the whole containing object. At `Update` level this degrades to `UpdateKind::Error(Value)` (raw preserved, typed access lost, `update.rs:738`); in standalone/payload responses it is a hard error. | Add payload-preserving `Unknown` variants to evolving tagged families (precedent: `RichBlock::Unknown(Value)` `rich_message.rs:519-524`, `BotSubscriptionState::Unknown(String)` `bot_subscription_updated.rs:14-24`), or explicitly document and test the hard-fail contract per type. |
| B1-D02 | medium | `unique_json_value.rs:8-14,112-119`; `message.rs:296,1385` (enforced); contrast `rich_message.rs:97,212,543` (plain `Value`); `input_message_content.rs:79-84` vs `:86-88` | Duplicate-decoded-key rejection exists only on the `UniqueJsonValue`/`UniqueKeyMap` paths. `RichText`, `RichTextObject` and `RichBlock` dispatch on plain `serde_json::Value`, so duplicate keys (e.g. two `"type"` keys) collapse last-wins inside the `Map` before dispatch, silently merging fields from both occurrences. In `InputMessageContent`, non-`rich_message` fields are inserted with `Map::insert` (overwrite, no duplicate check, `input_message_content.rs:83`) while `rich_message` duplicates are rejected (`:86-88`). | Route every manual `Value`-based dispatch through `UniqueJsonValue` (human-readable) / `UniqueBinaryJsonValue` (binary), selected by `is_human_readable()` as in `wire_decode.rs:185-196`; add duplicate-key tests for rich text/block paths. |
| B1-D03 | medium | `update.rs:371` (only `deny_unknown_fields` in scope); `message.rs:837-846,1141-1145` | Unknown fields are silently dropped by every derived struct (no capture, no deny). Preservation promises are partial and documented only for messages: `MessageApiKwargs` captures extra top-level fields of `MessageCommon` only — nested media, service-payload and header unknown fields are lost (`message.rs:841-845`). Any decode→encode round-trip (e.g. persistence via `StoredUpdate` for *known* kinds) is lossy for future fields. | State the per-family preservation promise in docs (or add capture maps mirroring `MessageApiKwargs`); add round-trip tests pinning exactly which unknown fields survive. |
| B1-D04 | medium | `percentage.rs:33-34,45-52`; `rgb.rs:76-84`; contrast `dice.rs:15-17`, `background_fill.rs:41-55`, `star_amount.rs:12-18`, `birthdate.rs:9-12` and pinning tests `background_fill.rs:93-143`, `dice.rs:63-72` | Documented numeric ranges are enforced for `Percentage` (0–100) and `Rgb` (24-bit) but are doc-only elsewhere: `Dice.value: u8` accepts 0–255 (tests pin 0/7/65/255 decoding), gradient `rotation_angle: u16` accepts 360–65535, `colors: Vec<Rgb>` accepts any count, `Birthdate.day/month` accept 0–255, `StarAmount.nanostar_amount` accepts any `i32`. A future/out-of-range `Percentage` (101) hard-fails the whole object decode while an out-of-range dice value is retained — the opposite failure modes for two incoming server fields. | Decide and document a per-field policy (invariant wrapper vs tolerant plain integer) and apply it consistently; where tolerance is intentional, say so in the field doc (dice/background_fill tests already record the rationale). |
| B1-D05 | medium | `user.rs:25,69-71`; `bot_full_info.rs:69-71,99-101`; `message.rs:3398-3440` (assumption comment `:3436-3439`); `story.rs:29-32` | URL helpers `parse().unwrap()` a string built from an unvalidated, publicly-settable username: `User.username` is a plain `Option<String>` field (`user.rs:25`) also filled from wire data. Control/space characters make `Url::parse` fail → panic in a getter; `&`, `?`, `#`, `/` in a username silently change URL meaning (query/path injection in `Story::url`'s `domain={username}` template). `BotFullInfo::username()` additionally panics via `expect` when `username` is `None`, undocumented (safe `_opt` variants exist, `bot_full_info.rs:73-89`). `Message::url_of` is a public function taking arbitrary `Option<&str>` while its justification assumes Telegram's username regex. | Validate/percent-encode usernames (or build URLs via path-segment APIs), return `Option`/`Result` from these helpers, and document remaining panics with `# Panics` sections; steer callers to the `_opt` variants. |
| B1-D06 | medium | `message_origin.rs:14,22,30,41`; contrast `message.rs:66-68`; no tests in `message_origin.rs` | All four `MessageOrigin` variants declare `#[serde(default, with = "serde_date_from_unix_timestamp")]` on a non-`Option<DateTime<Utc>>`. A missing `date` therefore silently becomes `DateTime::default()` (Unix epoch) instead of a decode error — fabricating a plausible-looking 1970 origin date that then flows into `Message::forward_date()` etc. Every other date field in the scope is required or `Option`. The file has no tests at all. | Drop the `default` (make `date` required, consistent with `Message.date`) or make it `Option<DateTime<Utc>>`; add missing/null/valid tests. |
| B1-D07 | medium | `input_message_content.rs:28-36,101-114,130-153`; external test only for rich path `crates/teloxide-core/tests/rich_input_wire.rs:60` | `InputMessageContent` shape exclusivity is enforced only when `rich_message` is present (`select_input_content_shape`, `:101-114`). The legacy path decodes via serde-untagged `LegacyInputMessageContent` (Text first, `:28-36`), so a payload carrying e.g. both `message_text` and `latitude`/`longitude` decodes as Text and silently ignores the location fields; `decode_existing` (`:130-153`) only cross-checks html/widget combinations. This contradicts the strict policy applied to messages (`message.rs:691-710`). | Apply the eight-shape exclusivity check to all paths (including legacy), and add pairwise-conflict tests for non-rich shapes. |
| B1-D08 | medium | `unique_json_value.rs:117,130,225-234`; `message.rs:296,303-305`; `update.rs:715,736-739`; `wire_decode.rs:185-196` (correct pattern) | The manual dispatchers are JSON-centric: `MessageKind`/`MediaKind`/`UpdateKind` buffer through `UniqueJsonValue` (hard-coded `human_readable: true`, `unique_json_value.rs:117`) and then `serde_json::from_value`, so non-human-readable formats (bincode/RON/etc.) go through JSON `Value` semantics. Number reconstruction for singleton maps is delegated to `Number::deserialize(&values)` (`unique_json_value.rs:227-234`), i.e. it relies on serde_json's private `$serde_json::private::Number` marker protocol (tests at `unique_json_value.rs:279,293-316` spell that private key literally); a serde_json internal change silently alters singleton-object decoding. The binary-safe variant exists (`UniqueBinaryJsonValue`, `:123-132`) but is used only by the rich-input path. | Dispatch on `is_human_readable()` everywhere (pattern at `wire_decode.rs:190-195`), or document these types as JSON-only; avoid dependence on the private number-marker convention. |
| B1-D09 | medium | `input_file.rs:193-199,569-594` (read loop `:577-592`) | The shared-reader path of `InputFile` reads the entire `AsyncRead` to EOF into a `Vec<Bytes>` with 1 KiB chunks and **no size bound** before any upload starts (`shared_outcome`, `input_file.rs:569-603`). Cloning a reader-backed file (or sending it twice) therefore materializes the whole file in RAM; an unbounded/slow reader is an OOM/DoS vector proportional to attacker-controlled length. The sole-owner path streams correctly (`:528-537`), so the hazard appears exactly when the API is used as documented for reuse. | Document the memory cost at `InputFile::read` (partially done, `:193-194`); consider a configurable cap, disk spill, or a loud warning when the shared path is taken. |
| B1-D10 | medium | `input_file.rs:46-50,208-221,261-276,304-310` | The multipart attachment id lives in a per-value `OnceCell<Arc<str>>`. Clones made *before* first serialization initialize independently and serialize with **different** `attach://` ids for the same logical file (acknowledged in the doc at `:212-217`); a filename override does not reset an existing id, and equality ignores the id entirely (`:116-128`). Two clones of one pre-init `InputFile` used in a single request produce two distinct attachment names for (possibly) the same part, with server interpretation explicitly not guaranteed. | Store the id behind a shared `Arc<OnceCell<…>>` (like the reader's `Arc<TakeCell<…>>`, `:420-431`) or assign ids eagerly for local sources; align `Eq` docs with the new identity semantics. |
| B1-D11 | medium | `message_entity.rs:338-381` (fallback `:376-381`); test `message_entity.rs:1190-1198` | `MessageEntityKind::Unknown` captures neither the original `type` tag nor the variant payload. A future entity such as `{"type":"new_kind","language":"rust",...}` decodes to `Unknown` and serializes back as `{"type":"unknown",...}` with the extra fields dropped. The existing test asserts only the decode fallback, not a round-trip — unlike the rich types whose tests do assert round-trips (`rich_message.rs:794-820`). | Store `Unknown { tag: String, fields: Map<String, Value> }` (precedent: `RichTextObject::Unknown(Value)`) or document the lossy contract and pin it with a round-trip test. |
| B1-D12 | low | `message.rs:296,303-305,1385`; `update.rs:59-72,715`; `rich_message.rs:97-111,295-310,543-575`; `message_entity.rs:287-331` | Whole-payload buffering at every dispatch level: `MessageKind` materializes the full message as `Value`, then re-decodes the selected variant from it; `MediaKind` buffers again nested inside; `Update` buffers every non-id field; each `RichText`/`RichBlock` node does `Value::deserialize` + `from_value`, and `serialize_rich_text_object` allocates an intermediate `Value` per object (`rich_message.rs:304-309`). Nested `reply_to_message` chains repeat this per level. `Utf16OffsetMap` likewise rebuilds its boundary `Vec` on every `parse_entities`/`parse_caption_entities` call. | Measure first; longer-term, extend the streaming `buffer_until_tag` approach (`wire_decode.rs:252-299`, currently rich-input only) to message/update dispatch, and cache the offset map per text where the API allows. |
| B1-D13 | low | `message.rs:1`; `update.rs:1`; `inline_query_result.rs:1`; `encrypted_passport_element.rs:27`; `external_reply_info.rs:38`; `poll_media.rs:66`; selective boxing e.g. `message.rs:978,1074`, `owned_gift.rs:13-14` | `clippy::large_enum_variant` is suppressed file-wide in the three largest enums instead of boxing their largest payloads. `MessageKind`/`UpdateKind`/`InlineQueryResult` are therefore as large as their biggest variant (`MessageCommon`, `Message`, media results), inflating every stack copy/clone of an update or message. Boxing is applied inconsistently (recursive `reply_to_message` and a few gifts are boxed; top-level variants are not). | Add `size_of` assertions in tests to pin enum sizes; consider boxing the largest variants (breaking change — needs approval) or document the accepted cost. |
| B1-D14 | low | `chat_id.rs:94-105` (`#[allow(unused)]` at `:96`); callers only in tests `chat_id.rs:147-149,244`; rationale comment `:238-245` | `BareChatId::to_bot_api` is dead code in production builds, kept alive with `#[allow(unused)]` solely so tests can exercise the round-trip (mutant-killing). It still ships in the `pub(crate)` API surface and must be maintained. | Mark it `#[cfg(test)]` (tests are in the same module) or drop the allow and reference it from a production path; keep the round-trip tests. |
| B1-D15 | low | `chat_permissions.rs:4-5`; `ephemeral_message_parameters.rs:17-19`; `message.rs:3356-3357`; `types.rs:5-15,428-457` | Three policy modules are **not** declared in the `types.rs` module tree (`chat_permissions_inheritance.rs`, `ephemeral_address_policy.rs`, `message_link_policy.rs` are among the 233 top-level files but have no declaration in `types.rs`). They are pulled in via `#[path = "..."] mod ...` inside sibling files, so module listings/grep for `mod` miss them. `types.rs` also re-exports some modules at the top (`:5-15`) whose `mod` declarations sit in a late block (`:428-457`). Pure maintenance/discoverability hazard. | Declare all modules centrally in `types.rs` (as `pub(super)`/`pub(crate)` where needed) and remove the `#[path]` attributes. |
| B1-D16 | low | `background_fill.rs:42`; `encrypted_credentials.rs:24`; `inline_query_result_gif.rs:35`; `inline_query_result_mpeg4_gif.rs:20,38`; `message.rs:105,3352,4401`; `reply_keyboard_markup.rs:1,68,123`; `seconds.rs:30`; stale IR reference `dice.rs:34-36` | 15 real `TODO`/`FIXME` markers remain (plus 4 intentional `no_run` doctest `todo!()`s, e.g. `chat_member.rs:238`). Notable: a documented known bug class at `message.rs:4401` (sender_chat loss), missing getters `message.rs:3352`, an unchecked base64 TODO at `encrypted_credentials.rs:24`, and a stale comment claiming the codegen IR is `schema.ron`/`custom_v2.json` (`dice.rs:34-36`), which the crate's current guidance says no longer exists. | Triage each marker into a tracked issue with an owner; update the stale IR comment to the current canonical IR name; convert the `message.rs:4401` FIXME into a failing-then-passing regression test. |
| B1-D17 | low | `types.rs:487`; pinned at `non_telegram_types/until_date.rs:99` | The timestamp decode error reads `"invalid timestump"` (typo for *timestamp*) and a test asserts the typo'd string verbatim, making any future fix a breaking change for string-matching consumers. | Fix the string in both places in one change and note it in the changelog. |
| B1-D18 | low | `user.rs:10` (pattern in 220 files, 653 hits); `unit_true.rs:8-9` vs `unit_false.rs:6-8` | `JsonSchema` is derived only under `cfg(test)`, so downstream users can never generate schemas for these types from a normal build — schema support exists purely as an internal testing aid (a few types assert on it, e.g. `chat_permissions.rs:508-512`). `False` additionally lacks the `schemars(with = "bool")` attribute its sibling `True` has, and `False` is not used anywhere else in the scope (only its own tests). | Decide whether schemars is a public feature (then gate it properly) or test-only (then document that); align `False` with `True` either way. |
| B1-D19 | low | `chat_action.rs:5-56` (compile-fail doctest documenting the breakage); grep: no `#[non_exhaustive]` attribute on any type in scope; guidance `types/AGENTS.md:14` | None of the 464 structs / 82 enums is `#[non_exhaustive]`. Every new Telegram enum variant (e.g. `ChatAction::ChooseSticker`) or struct field is a breaking change for downstream exhaustive matches/literals — acknowledged in `chat_action.rs` docs but unresolved in the type design. Retrofitting is itself breaking, so this needs an explicit compatibility decision. | Record a decision: accept breakage per Bot API release (current de-facto policy), or plan a `#[non_exhaustive]` migration for *new* evolving enums first, per `types/AGENTS.md:14`. |
| B1-D20 | low | `keyboard_button.rs:214-240` (clones `:232-238`); `transaction_partner.rs:139-166`; `paid_media.rs:97-100` | Several hot-path helpers deep-clone payloads they could borrow: `ButtonRequest::serialize` clones the request payload into an owned raw struct on every serialization (`keyboard_button.rs:232-238`); `TransactionPartnerUserKind::{gift_purchase,invoice_payment,paid_media_payment,premium_purchase}` clone whole sub-structs instead of returning references (`transaction_partner.rs:139-166`); `PaidMedia::photo()` clones the last `PhotoSize` (`paid_media.rs:99`). | Borrow in the raw wire struct (`RawRequest<'_>` with references); add `*_ref` getters returning `&T` (keeping owned getters for compatibility). |
| B1-D21 | low | `update.rs:96-97,233` (derived `Debug` incl. `Error(Value)`); contrast `message.rs:196,851-855,1015-1023`, `update.rs:295-303` | `Debug` redaction is inconsistent: `UnknownMessageContent`, `MessageApiKwargs` and `QuarantinedUpdate` deliberately hide payload contents (counts/lengths only), but `UpdateKind::Error(Value)` uses derived `Debug`, printing the full preserved payload — which for malformed known-kind updates can contain passport/credential/payment fields — into any log that formats an `Update`. | Give `UpdateKind` a manual `Debug` that summarises `Error` by field count/shape only, matching the other opaque carriers. |
| B1-D22 | low | `chat_id.rs:66-79,109-114`; asserting test `chat_id.rs:160-170` | `ChatId::to_bare` fabricates a classification for ids outside every known range: `> MAX_USER_ID` → `User`, anything below the channel range (down to `i64::MIN`) → `Channel(MAX_MARKED_CHANNEL_ID − id)` with a computed bare id (`chat_id.rs:76-77`, comment `:75` calls this forward-compatibility). `ChatId(0)` classifies as `User(UserId(0))` via `MIN_USER_ID = 0` (`:113`). Downstream `is_user()`/`url_of` then act on a guessed peer kind. | Return an explicit `Unknown`/raw outcome for out-of-range ids (or document the guess on each `is_*` method); the current tests pin the guess for `i64::MIN`/`MAX_USER_ID+1`. |
| B1-D23 | low | `rich_message.rs:174-205,227-293,312-366` | The 28-variant rich-text table is maintained as four parallel hand-written lists — string match (`is_known_rich_text_type`), the private tagged `KnownRichTextObject` enum, the `From` conversion match, and the manual `Serialize` match — inviting drift (a variant added to one list but not another becomes unreachable or misclassified as unknown). The file already demonstrates the macro-table pattern that prevents this (`rich_text_wrapper!`, `rich_message.rs:378-408`). | Generate the four artifacts from one macro table, as done for the wrapper structs. |

Positive findings (no defect): **zero `unsafe`** in the scope; production
`unwrap`/`expect` is limited to the five justified sites listed under
Contracts plus B1-D05; recursive payloads that must be boxed are boxed
(`reply_to_message`, `pinned_message`, `OwnedGift` payloads); `Update`/
`UpdateKind` decoding is protected against stack exhaustion via
`stacker::maybe_grow` (`update.rs:82,714`); debug output of opaque carriers
is redacted except B1-D21.

## Test coverage

### In-module tests (`#[cfg(test)]` inside `types/**` + `types.rs`)

406 test functions by attribute grep (99 of 237 files contain any; **138
files contain no tests**). Verified at HEAD:
`cargo test -p teloxide-core --lib -- types::` →
**405 passed, 1 ignored** (ignored: exhaustive Unicode scan,
`message_entity.rs:912-999`).

Strongest areas:

| Area | Evidence |
|---|---|
| UTF-16 entities | `message_entity.rs` 30 tests incl. proptest oracle comparison (`:843-881`), pinned Unicode-17 corpus + semantic seeds (`:393-394,609-639`), surrogate-split/overflow/empty distinctions (`:1241-1269`), child-process timeout guard for the binary search (`utf16_offset_tests.rs:7-74`), exhaustive-scalar test (`:912-999`, `#[ignore]`d) |
| Message dispatch | `message.rs` 36 tests (~1,400 lines, `:3788-5195`): discriminator conflicts, ownership matrix cross-check (`message_field_ownership_covers_the_complete_rust_schema`), compatibility aliases, unknown-content preservation, wire↔`Value` decoder agreement |
| Update dispatch | `update.rs` 29 tests (`:900-2018`): exactly-one-key rule, `Error` preservation incl. nested malformed payloads, marker-shaped `update_id` rejection, `u32::MAX` offset, `StoredUpdate` quarantine round-trips incl. JSON/string storage |
| Policy matrices | `message_policy.rs:266-449` exhaustive pair/ownership matrices; `update_policy.rs:80-136`; `chat_permissions.rs:419-512` full inheritance truth table + schema assertions |
| Inline results | `inline_query_result.rs` 41 tests round-tripping every cached/non-cached variant and rejecting ambiguous duplicate-tag payloads (`:377-378`) |
| Numeric wrappers | `percentage.rs` (full 0–100 accept, 101–255 + non-`u8` reject), `rgb.rs` (24-bit boundary reject, documented truncation), `until_date.rs` (chrono-range edges, sentinel normalization), `live_period.rs`, `chat_id.rs` (range/classification boundaries, `i64::MIN` case) |
| InputFile | `input_file.rs:313-345` serialization/attach-id laziness; `:738-841` async shared-reader tests (byte preservation, single shared I/O error, cancellation terminal state) |
| Typed IDs / misc | `user_id.rs`, `message_id.rs`, `thread_id.rs`, `story_id.rs`, `business_connection_id.rs`, `request_id.rs`, `seconds.rs`, `unit_true/false.rs`, `chat_action.rs` (incl. compile-fail doctest), `keyboard_button_poll_type.rs` (incl. RON round-trips), `poll_answer.rs`, `checklist.rs`, `callback_query.rs`, `maybe_inaccessible_message.rs`, `unique_json_value.rs` (duplicate keys, private-marker-as-data) |

### External integration tests (`crates/teloxide-core/tests/`)

Types-focused files (attribute-grep counts; files were read, not run):

| File | Tests | Covers |
|---|---|---|
| `bot_api_10_2_integration.rs` | 7 | Rich responses + ephemeral ids, multipart rich-media collection, community service messages |
| `bot_api_10_3_integration.rs` | 6 | Rich blocks/buttons round-trips, disabled/force-reply markup, ephemeral parameters, generation-stop update |
| `bot_api_10_4_integration.rs` | 17 | Widget queries with nested discriminators + wallet number precision, wallet cards, share themes, TON rich quotes/entities |
| `bot_api_10_5_integration.rs` | 10 | `BotFullInfo` settings, expandable quotes, service-sender id disjointness |
| `bot_api_10_5_mock.rs` | 8 | Offline mock-server wire checks: `getChat` permission inheritance, marker-shaped `update_id` rejection in polling |
| `bot_api_10_5_properties.rs` | 3 | proptest round-trips for settings/rich blocks |
| `utf16_lean_differential.rs` | 2 (+1 ignored Lean test `:801`) | 886-line proptest differential vs an independent oracle (and a Lake-built Lean executable in the formal workflow, `#[ignore = "requires Lake-built Lean executable; run from the formal verification workflow"]` `:801`) |
| `rich_input_wire.rs` | 7 | Marker-shaped numbers and duplicate decoded keys in rich blocks, type-late fallback, conflicting shapes rejected before rich decoding |
| `message_links.rs` | 5 | Ephemeral/receiver suppression of ordinary links, id-boundary and format matrices (proptest-backed) |
| `shared_input_file.rs` | 1 | Aborting a shared reader interrupts waiting and late uploads |
| `chat_action_wire.rs` | 1 | Every documented `ChatAction` wire name against a mock server |
| `keyboard_style_validation.rs` | 7 | Button style validation at the request boundary |
| `business_account_gift_filters.rs` | 1 | Gift-type filters for business accounts |

### Gaps (tied to defects)

- **138/237 files have no inline tests.** Many are plain DTOs exercised only
  indirectly when a parent fixture includes them (e.g. the 19
  `inline_query_result_*` files via `inline_query_result.rs` tests; service
  structs via `message.rs` tests). Whole files with *no* test anywhere in
  the scope include `message_origin.rs` (zero tests — B1-D06 has no pinning
  test), `background_type.rs`, `owned_gift.rs`, `paid_media.rs`,
  `ephemeral_address_policy.rs`, `mask_position.rs`, `country_code.rs`,
  `mime.rs` (serde glue only exercised through `Audio`/`Animation` tests).
- **Unknown-discriminator behavior is untested for tagged enums** other than
  `MessageEntityKind` (whose test covers decode only, B1-D11) and
  `BotSubscriptionState`/`KeyboardButtonPollType`/`RichBlock` (which have
  preservation tests). No test asserts what happens for a future
  `ReactionType`/`MessageOrigin`/`ChatMember` status (B1-D01).
- **Duplicate-key tests exist only for the protected paths**
  (`unique_json_value.rs:268-316`, `rich_input_wire.rs:29-33`,
  `update.rs` marker tests). No tests for duplicates in `RichText`/
  `RichBlock`/`InputMessageContent` legacy shapes (B1-D02, B1-D07).
- **Panic paths are untested:** no test constructs `BotFullInfo` with
  `username: None` and calls `username()`/`mention()`/`tme_url()`, and no
  test feeds invalid-charset usernames to `User::tme_url`, `Message::url_of`
  or `Story::url` (B1-D05). Conversely `Percentage::from_u8(101)` panic *is*
  pinned (`#[should_panic]`, `percentage.rs:127-131`).
- **Doc-range fields have no boundary tests** except where tolerance is
  pinned on purpose (`dice.rs`, `background_fill.rs`): `Birthdate`,
  `StarAmount.nanostar_amount`, invite-link limits, etc. (B1-D04).
- **Schema coverage is thin:** schemars derives exist on most types but
  schema assertions were found only in `chat_permissions.rs:508-512` and the
  internal message-schema consistency test (`message.rs:3941-3964`).
- **Not run by this audit:** the external integration files above and the
  two `#[ignore]`d deep checks (exhaustive Unicode scan; Lean differential
  executable). In-module `types::` tests were run (see Scope).

## Open questions

1. **Canonical source of truth for these files.** The scope contains no
   generator output or generated markers, yet in-file comments reference an
   external codegen IR (`dice.rs:34-36`, `background_fill.rs:72-75`). Which
   artifact is authoritative for `types/**` — hand-maintained files synced
   manually to a Bot API version, or IR-generated files with the markers
   stripped? (The generator itself is outside B1's scope.)
2. **Forward-compatibility contract per family.** Should every evolving
   tagged enum gain a payload-preserving `Unknown` variant (B1-D01/B1-D11),
   or is hard-fail-the-update (with `UpdateKind::Error` preservation) the
   intended contract? The two precedents in-tree (`RichBlock`,
   `BotSubscriptionState`) and the strictness elsewhere disagree.
3. **Presence semantics.** Is the absent≡null≡false conflation (except
   `ChatPermissions`'s three fields) an accepted, documented contract for
   persistence users of `StoredUpdate`, or should presence-sensitive fields
   be audited individually?
4. **Non-JSON serde formats.** Are `Message`/`Update`/`Rich*` required to
   work with bincode/RON/`from_value`-less deserializers (the
   `human_readable` machinery in `wire_decode.rs`/`unique_json_value.rs`
   suggests someone cares), or is JSON the only supported format for the
   manual dispatchers (B1-D08)?
5. **Numeric-range policy.** For which incoming fields is out-of-range data
   a decode error vs. tolerated preservation (B1-D04)? `Percentage`
   (reject) vs `Dice` (tolerate) currently encode opposite answers without a
   stated rule (e.g. trusted-server vs untrusted-wire).
6. **`#[non_exhaustive]` roadmap** (B1-D19): accept per-release breaking
   changes (status quo, documented in `chat_action.rs:5-56`), or migrate new
   evolving enums first?
7. **serde_json private protocols.** Is reliance on the
   `$serde_json::private::Number` marker convention (via
   `Number::deserialize(&values)`, `unique_json_value.rs:227-234`) an
   accepted dependency, and is `serde_json/raw_value` an intended required
   feature of the crate (used at `wire_decode.rs:7`, `update.rs:7`)?
8. **InputFile identity.** Are the documented attach-id clone divergence
   (B1-D10) and whole-reader buffering (B1-D09) accepted semantics for
   callers that clone/retry uploads, or should `InputFile` guarantee stable
   identity and bounded memory?
9. **Enum size budget.** Is there an intended maximum size for
   `Message`/`Update`/`InlineQueryResult` values passed by value through
   the dispatcher (B1-D13), and should `size_of` be pinned by tests?
