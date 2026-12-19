This document describes breaking changes of `teloxide` crate, as well as the ways to update code.
Note that the list of required changes is not fully exhaustive and it may lack something in rare cases.

## Unreleased

[Release 0.21 migration tracker](https://github.com/Telorite/telorite/issues/357) records the reason, impact, and status of each incompatibility. The notes below describe changes already integrated into `next`, not pending proposals.

For the approved 0.21 contracts not yet integrated, see the
[API decision record](docs/releases/0.21-api-decisions.md) and its
[machine-readable breaking-change ledger](docs/releases/0.21-breaking-changes.json).
An approval is not evidence that the implementation is merged or verified.

### Message nesting and size

No migration is required: the public `Message` types and fields are unchanged,
and 0.21 introduces no common numeric nesting limit.
[#895](https://github.com/Telorite/telorite/pull/895) landed in `next`.
`Message::clone()` walks typed child messages (such as replies and pinned messages)
iteratively. Serde encoding and decoding, and destruction (`Drop`), still
recurse through nested messages; existing format limits and platform behavior
apply. Workerd is additional coverage, not a different public contract.

For scale, `size_of::<Message>()` was **9,816 bytes** at
[`43a46a06`](https://github.com/Telorite/telorite/commit/43a46a06b20b2b70db1a1d21142fface2b3d0117),
with rustc 1.100.1, target `x86_64-unknown-linux-gnu`, a release build
(`opt-level=3`, no LTO, 16 codegen units), and default features disabled for
`telorite-core`. This is the inline size of one value in that build. It
excludes heap allocations for fields such as strings and boxed child messages,
and is neither the memory cost of an update nor a memory limit.

### Telorite — use the same dptree package as the dispatcher

If you use the facade's re-export, remove any direct dptree dependency and
import `telorite::dptree` (or `teloxide::dptree` if you kept a Cargo alias).
If your application also imports dptree directly, switch it to the same
crates.io package and version as the facade:

```toml
dptree = { package = "telorite-dptree", version = "=0.6.0" }
```

The Rust import stays `dptree`. Remove the old Git pin or upstream
`dptree` dependency: Cargo treats different package names or sources as
different packages even at the same version, and their handler and
dependency-map types cannot be mixed.

Check manually composed handlers for unreachable continuations and for
the fork's construction-time composition limit. Do not rely on the
iteration order of maps keyed by dptree `Type`: it now follows `TypeId`
instead of display labels.

### teloxide-core — administrator direct-message permission

`Administrator.can_manage_direct_messages` is now `Option<bool>`, matching
the channel-only wire field and distinguishing omission from explicit false.
Use `permission.unwrap_or(false)` when testing whether the permission was
granted, or `Some(value)` for a new struct literal. Saved story and welcome
flags that were omitted still decode as false; no historical permissions
are inferred.

### teloxide-core — checked UserId conversion

Replace `let chat: ChatId = user_id.into()` with
`let chat = ChatId::try_from(user_id)?`. Instead of passing a `UserId`
directly to a requester method that expects `Into<Recipient>`, pass
`Recipient::try_from(user_id)?` (or the checked `ChatId`). Handle
`UserIdOutOfChatRange` at the caller; do not cast or saturate the ID.
Actual `ChatId` and channel username arguments are unchanged. A valid
conversion preserves the exact integer, including the documented Bot API
range, without rejecting future IDs that still fit a signed 64-bit integer.
Requests whose payload field already takes `UserId` are unchanged. Their
outbound scheduling retains a distinct identity even beyond `i64::MAX`.
Native drafter backends must also be able to send a final message. Direct
`NativeTextBackend::new` and `NativeRichBackend::new` callers now handle their
`Result`; the already-fallible `TelegramDrafter` constructors report an
unsupported target before any preview is sent.

### telorite-url: handle email findings explicitly

`telorite_url::Kind` now has an `Email` variant. Add an explicit
`Kind::Email` arm to exhaustive matches over extracted findings. An email
finding is not a navigable URL. If your application only publishes or indexes
URLs, skip it before storing or rendering the value.

When migrating a Git consumer, use the same Telorite revision for the facade
and the URL crate; different sources may resolve different Rust types.
`telorite-url` is the leaf crate. For typed `Message` extraction, use
`telorite::types::extract_from_message` or
`telorite::types::extract_text_entities`, not the old URL crate's
`teloxide` feature. If you kept the old Cargo alias, use `teloxide::types`
for these imports.

### teloxide-core — external reply content

`ExternalReplyInfo::kind` is now `Option<ExternalReplyInfoKind>`. Match
`Some(kind)` when the reply contains recognized content, and handle `None`
for metadata-only or otherwise unrecognized replies. Additional top-level
fields, if present, are accessible through `reply.api_kwargs.as_map()` and
survive serialization as JSON values. For new struct literals use
`api_kwargs: Default::default()`. An invalid recognized field returns a
decode error; it is not treated as absent content. Legacy venue/location
and animation/document pairs are accepted only when the companion matches
the specific object, and serialization emits the specific object only.

### teloxide-core — request media dimensions and durations

The affected fields and builder setters now use `u32` rather than `u16`.
For a typed `u16`, replace `video.width(old_width)` with
`video.width(u32::from(old_width))`. For fields, use
`video.width = old_optional_width.map(u32::from)`.

This applies to width, height and duration on `InputMediaVideo` and
`InputMediaAnimation`, duration on `InputMediaAudio` and
`InputMediaVoiceNote`, and width and height on `InputPaidMediaVideo`.
Paid video duration remains `Seconds`. Values in the old range still
serialize as the same integers. Widening the Rust type does not promise
Telegram accepts every dimension or duration.

### teloxide-core — poll response types can be unfamiliar

`Poll.poll_type` is now `ReportedPollType`. Match its `Quiz`, `Regular`,
and `Unknown(tag)` variants, or use `poll.poll_type.known()` to explicitly
convert recognized tags to the closed `PollType` accepted by `SendPoll`.
To construct an incoming fixture with a known type, use `PollType::Quiz.into()`.

JSON and CBOR retain the same string for known tags and preserve unknown
strings verbatim. Saved RON **responses** must migrate bare unit tags
such as `type: quiz` to string tags such as `type: "quiz"`. The RON
representation of the outgoing enum is unchanged. See [#657](https://github.com/Telorite/telorite/pull/657).

### teloxide-core — webhook update tags are response-specific

`WebhookInfo.allowed_updates` now holds `Option<Vec<ReportedUpdate>>`.
A report keeps unfamiliar tags verbatim for storage. `AllowedUpdate` is
still the strict, `Copy` type for outgoing requests. Before reusing a report
as a subscription, explicitly convert every tag, for example with
`tags.iter().map(ReportedUpdate::known).collect::<Option<Vec<_>>>()`.
Handle a failed conversion rather than dropping tags and inadvertently
sending an empty allowlist with a wider meaning.

Known JSON and CBOR tags keep their string representation. In saved RON
webhook **responses**, convert bare unit tags such as `[message]` to
quoted strings such as `["message"]`. When importing the full RON response,
use `ron::extensions::Extensions::IMPLICIT_SOME` for the pre-existing
bare URL representation. RON representations of outgoing
`AllowedUpdate` values are unchanged. See [#666](https://github.com/Telorite/telorite/pull/666).

### teloxide-core — optional file size and path

`FileMeta.size` is now `Option<u64>`. Replace a typed assignment such as
`let size: u32 = file.size;` with `let size: Option<u64> = file.size;`
and distinguish `None` from `Some(0)`. Treat an old explicitly stored
`u32::MAX` as a number; an archive cannot tell whether it was a fallback
or a real size. `PassportFile` also preserves absence because the
[pinned Passport serializer](https://github.com/tdlib/telegram-bot-api/blob/5df614c91dab8662cfbb24a501ec89949fdcfebb/telegram-bot-api/Client.cpp#L450-L457)
delegates to the [shared file serializer](https://github.com/tdlib/telegram-bot-api/blob/5df614c91dab8662cfbb24a501ec89949fdcfebb/telegram-bot-api/Client.cpp#L18746-L18758),
which omits a zero backing size.

`File.path` is now `Option<String>`. Instead of
`bot.download_file(&file.path, &mut dst).await?`, use
`bot.download_file(file.download_path()?, &mut dst).await?`. The path
accessor reports missing or empty data before the transport is called.
The stream interface can use the same accessor and retains its previous
error type. The accessor does not select or enable a local filesystem backend.

JSON and CBOR preserve existing populated values. On JSON input, null
and absent fields both become `None`; output omits `None`. An explicit
empty path remains `Some("")`, not a missing path.
The old flattened `File` RON serializer wrote string map keys that its
derived reader could not read. The new reader accepts that map. For old bare
optional values in saved RON, wrap them with `Some(...)` or use RON's
`Extensions::IMPLICIT_SOME` explicitly when importing that archive.
See [#94](https://github.com/Telorite/telorite/pull/94)
and [#98](https://github.com/Telorite/telorite/pull/98).

### teloxide-core — ratings, administrator rights and sticker variants

- **UserRating (#688):** the three numeric rating fields now use `i64` or
  `Option<i64>`. Replace `rating: old_u32` with `rating: i64::from(old_u32)`,
  and convert an optional threshold with `next.map(i64::from)`. At max level
  the next threshold still stays absent. See the [pinned TDLib schema](https://github.com/tdlib/td/blob/f10611ee1f03f91ddae8185483a1ccfd3d664668/td/generate/scheme/td_api.tl#L3078-L3084)
  and [Bot API serializer](https://github.com/tdlib/telegram-bot-api/blob/5df614c91dab8662cfbb24a501ec89949fdcfebb/telegram-bot-api/Client.cpp#L1473-L1480).
- **ChatAdministratorRights (#655):** the story fields now require `bool`;
  use `can_post_stories: false` instead of `Some(false)`. Use
  `can_manage_direct_messages: Some(value)` for a known right or `None`
  for one not supplied. Migrate missing story rights to false only if a
  restrictive default is appropriate for the old data, not as history
  recovery. The separate `ChatMember` compatibility policy is unchanged.
  See the [pinned Bot API serializer](https://github.com/tdlib/telegram-bot-api/blob/5df614c91dab8662cfbb24a501ec89949fdcfebb/telegram-bot-api/Client.cpp#L18826-L18831).
- **StickerKind (#669):** constructing a Mask or CustomEmoji with data
  now requires wrapping the data in `Some(...)`; a missing field is
  `None` with the original tag. Accessors keep their previous signatures.
  For example, use `StickerKind::CustomEmoji { custom_emoji_id: Some(id) }`
  instead of `StickerKind::CustomEmoji { custom_emoji_id: id }`.

Older RON with explicit `Some(...)` must unwrap the story booleans and
wrap the fields that became optional (channel direct-message right, mask
position and custom emoji ID). JSON and CBOR keep the same scalar/object
shape for populated fields; the presence rules above still apply.

### teloxide-core — suggested-post TON payout validation

Serializing `SuggestedPostPaid { amount: Some(negative), .. }` now returns
an error rather than emitting data that the decoder rejects. There is no
Rust type change and therefore no compiler signal. Validate manually
constructed amounts before storing or emitting them. Do not silently clamp
a negative amount to zero: omitted and zero remain distinct.

Pinned TDLib constructs a payout with
[`allow_negative = false`](https://github.com/tdlib/td/blob/f10611ee1f03f91ddae8185483a1ccfd3d664668/td/telegram/MessageContent.cpp#L11973-L11982);
[`TonAmount`](https://github.com/tdlib/td/blob/f10611ee1f03f91ddae8185483a1ccfd3d664668/td/telegram/TonAmount.cpp#L23-L29)
does not represent a negative payout on that path. This patch does not change
currency rules or introduce a new maximum. See [#648](https://github.com/Telorite/telorite/pull/648).

### teloxide-core — StarAmount collection keys

`StarAmount` equality, ordering and hashing now compare exact nanostars.
An absent fraction and an explicit zero identify the same numeric key in
`HashMap`, `HashSet`, `BTreeMap` and `BTreeSet`. A negative fraction under
zero sorts below zero. This change cannot naturally produce a compiler
diagnostic because the standard trait signatures are unchanged.

If a key needs to distinguish representation, use the stored tuple
`(amount.amount, amount.nanostar_amount)` instead of `amount`. JSON, RON and
CBOR still preserve the fields as stored. The change does not widen or validate
the serialized fields. See [#699](https://github.com/Telorite/telorite/pull/699).

### teloxide-core — signed price components

Before: `LabeledPrice::new("Product", cents)` for `cents: u32`.
After: `LabeledPrice::new("Product", i64::from(cents))`. The amount field
and setter also use `i64`. Negative components represent discounts; the
Bot API still validates invoice totals independently. Existing nonnegative wire
integers remain valid. See the [pinned Bot API converter](https://github.com/tdlib/telegram-bot-api/blob/5df614c91dab8662cfbb24a501ec89949fdcfebb/telegram-bot-api/Client.cpp#L11198-L11212)
and the [pinned TDLib schema](https://github.com/tdlib/td/blob/f10611ee1f03f91ddae8185483a1ccfd3d664668/td/generate/scheme/td_api.tl#L5491-L5494).
The Rust representation does not expand the server's amount limits.
See [#698](https://github.com/Telorite/telorite/pull/698).

### teloxide-core — wider inbound payment totals

`Invoice`, `PreCheckoutQuery`, `SuccessfulPayment` and `RefundedPayment` now
expose `total_amount: u64` instead of `u32`. If you already have
`cents: u32`, change an initializer from `total_amount: cents` to
`total_amount: u64::from(cents)`. Code narrowing a read total to `u32`
should use `u32::try_from(payment.total_amount)` and handle overflow.

JSON and RON still use numbers. The wire range is `0..=9_007_199_254_740_991`
(nonnegative TDLib int53); it is not a per-currency limit. Negative totals and
out-of-range values are rejected, without clamping. Invoice tip fields and
request builders are unchanged. See [BC-021-04](docs/releases/0.21-api-decisions.md#bc-021-04-invoice-and-payment-totals-sendinvoicecreateinvoicelink-tips-input-invoice-requester-adaptors)
and the [pinned TDLib schema](https://github.com/tdlib/td/blob/f10611ee1f03f91ddae8185483a1ccfd3d664668/td/generate/scheme/td_api.tl).

### teloxide-core — private chat content protection

`ChatFullInfo::has_protected_content()` now reports the Bot API value for
private chats as well as public chats. An omitted or false value still means
false. Public chat structures and the accessor signature are unchanged.

Exhaustive `ChatFullInfoPrivate` literals now require one extra field (E0063).
Add `has_protected_content: false` when preserving the behavior of an old
manually constructed fixture, or use the known Bot API value. Destructuring
with `..` remains source compatible.

Before (the previous complete initializer):

```rust,ignore
let private = ChatFullInfoPrivate {
    username: None, active_usernames: None, first_name: Some("Alex".into()),
    last_name: None, bio: None, has_private_forwards: false,
    has_restricted_voice_and_video_messages: false, personal_chat: None,
    rating: None, first_profile_audio: None, birthdate: None,
    business_intro: None, business_location: None, business_opening_hours: None,
};
```

After:

```rust
use teloxide_core::types::ChatFullInfoPrivate;

let private = ChatFullInfoPrivate {
    username: None, active_usernames: None, first_name: Some("Alex".into()),
    last_name: None, bio: None, has_private_forwards: false,
    has_protected_content: false,
    has_restricted_voice_and_video_messages: false, personal_chat: None,
    rating: None, first_profile_audio: None, birthdate: None,
    business_intro: None, business_location: None, business_opening_hours: None,
};
assert!(!private.has_protected_content);
```

### teloxide-core — optional order details

Before: `let info: OrderInfo = payment.order_info;`
After: `let info: Option<OrderInfo> = payment.order_info;` or borrow with
`payment.order_info.as_ref()`. Construct with `Some(info)` when present.
This applies to both `SuccessfulPayment` and `PreCheckoutQuery`.
Omitted and JSON null decode as `None`; an empty object remains present.
JSON and CBOR use the same object when present. New RON writes use explicit
`Some(...)`. For persisted old RON, migrate the bare `order_info: (...)`
to `order_info: Some((...))`; omission still represents lack of details.
A historical empty object written by the old default cannot identify whether
Telegram originally sent it. Preserve it as present rather than guessing.
See [#710](https://github.com/Telorite/telorite/pull/710).

### teloxide-core — inline result setters

Use `result.horizontal_accuracy(10.5)` instead of
`result.horizontal_accuracy::<()>(10.5)`. Remove the explicit type argument
from `thumbnail_url` the same way. The call now infers normally and the wire
format is unchanged. See [#712](https://github.com/Telorite/telorite/pull/712).

### teloxide-core — webhook connections on a local Bot API server

`SetWebhook.max_connections` stays `u8` in 0.21. The
[hosted Bot API](https://core.telegram.org/bots/api#setwebhook) accepts
1–100 connections (default 40); no Rust change is needed for hosted bots.
The [self-hosted Bot API in local mode](https://core.telegram.org/bots/api#using-a-local-bot-api-server)
supports up to 100,000, so values above 255 cannot be set via the typed setter.

For a value above 255, register the webhook directly against **your local Bot
API endpoint** using the documented `setWebhook` HTTP method and an integer
`max_connections`. Include the webhook URL and any other settings the bot needs
(e.g. `secret_token` or `allowed_updates`); use multipart if you upload a
certificate. Do not truncate the number to fit `u8` or replay registration
through the typed setter. Teloxide can still read back the configured value
with `get_webhook_info()`: the response field is `Option<u32>`. Receiving
updates is unchanged. See [BC-021-26](docs/releases/0.21-api-decisions.md#bc-021-26-setwebhookmax_connections-and-webhook-options).

### teloxide — cancelling a Dispatcher task

Dropping an active dispatch future releases already admitted shutdown waiters.
In this case a resolved waiter records the end of the dispatch cycle, not a
graceful drain. Drop the cancelled dispatcher to abort any outstanding workers
and construct a new one; a completed graceful cycle can still be restarted.
See [#781](https://github.com/Telorite/telorite/pull/781).

### teloxide-core — replacing a sticker

`Bot::replace_sticker_in_set` now uses multipart even when the file is remote.
Inferred call sites keep working. If an annotation names `JsonRequest<ReplaceStickerInSet>`,
use `MultipartRequest<ReplaceStickerInSet>` instead, or `B::ReplaceStickerInSet`
for a requester type parameter `B`.

### teloxide — command attributes and unit parsers

`BotCommands` derivation rejects routes with the same effective prefixed name
across variants, unreachable names/aliases, empty `command()` and field-level
`command` attributes. Rename the conflicting route or remove inert attributes.
An alias repeated within a variant is shown only once. An empty argument
`separator` remains a valid choice; an empty `command_separator` is rejected.
An explicitly configured (incl. inherited) parser now runs for unit variants;
use `parse_with = "default"` on an individual unit variant to keep lenient
argument handling there. An already working explicit empty field still parses.

### teloxide-core — direct-message `TopicId` width

The tuple field of `TopicId` is now `i64`, matching the documented 52-bit
Bot API identifier domain. Untyped integer literals and existing valid JSON
keep their meaning. For a variable typed as `i32`, use
`TopicId(i64::from(old_id))` instead of `TopicId(old_id)`; use `i64` when
reading `topic_id.0`. `ThreadId` is unchanged. See
[#691](https://github.com/Telorite/telorite/pull/691).

### teloxide-core — Telegram Passport element dispatch and unspecified-error type

`EncryptedPassportElement` is now dispatched by its wire `type`
discriminator instead of untagged first-match. Serialization emits
`type`; unknown or missing `type` is an error rather than silently
becoming `personal_details`. Consequences for existing code:

- Match `EncryptedPassportElementKind::TemporaryRegistration` (renamed
  from `EncryptedPassportElement`) for `temporary_registration` elements.
- `selfie` on passport, driver-license, identity-card and
  internal-passport elements is now `Option<PassportFile>`: construct
  with `Some(file)` or `None`, and handle `None` when reading it.
- Persisted tag-less payloads from older versions cannot be classified
  unambiguously; they now fail to decode instead of being guessed.
  There is no lossless recovery for them. (RON decode of this type was
  already broken on the previous version for every variant — the
  `flatten` shape does not round-trip through RON — and remains so;
  this is separate from the tag change.)

For `PassportElementErrorUnspecified`, the `type` field now names one
of the 13 passport elements (`PassportElementType`, also reachable as
`PassportElementErrorUnspecifiedType`) instead of an error source such
as `data_field` or `selfie`. Replace source-named variants with the
corresponding element variant; old wire values are rejected, not
aliased. See [#234](https://github.com/Telorite/telorite/issues/234)
and [#241](https://github.com/Telorite/telorite/issues/241)
(BC-021-30, BC-021-31).

### teloxide-core — exhaustive chat actions

`ChatAction::ChooseSticker` represents the Telegram Bot API action
`choose_sticker`. Add an explicit `ChooseSticker` arm wherever you exhaustively
match `ChatAction`, with the same handling you use for other action values if
your application does not distinguish it. Existing variants keep their wire
names. See [#296](https://github.com/Telorite/telorite/pull/296).

### teloxide — addressing ordinary Drafter previews

Status and edit-in-place backends use ordinary edit/delete requests for
temporary messages. Their preview configuration now rejects business and
ephemeral routing, including legacy receiver or callback fields. If only
the final send needs different routing, give the status backend ordinary
`preview_send_options` and specify the remaining fields in
`final_send_options`. Native draft backends keep their separate draft and
final-send options. See [#760](https://github.com/Telorite/telorite/pull/760).

An ordinary preview send that Telegram accepts without a usable message ID
(e.g. a scheduled response with `message_id = 0`) is not a delivered
preview. The drafter stops sending for that segment: it does not edit or
delete ID 0, replace the accepted send, or submit the requested final
payload. `flush` reports `AcceptedWithoutId` for the accepted revision;
`commit_segment` and `finish` report that no terminal request was sent.
For direct backend use, `update_outcome`, `commit_segment_outcome` and
`finish_outcome` expose the same distinction. Existing custom backend
implementations need not change.

### teloxide — command headers and renderer equality

- Send a non-empty command and at most one non-empty `@botname` suffix.
  Both the plain helper and derived `BotCommands` reject empty or repeated
  suffixes: for example, `/start@my_bot@extra` is no longer treated as
  `/start@my_bot`. Code that inspects `WrongBotName` should expect the full
  invalid suffix. Valid bot names remain ASCII-case-insensitive. See
  [#179](https://github.com/Telorite/telorite/pull/179).
- `Renderer` equality is structural. Different link URLs, mention IDs, code
  languages, custom emoji IDs, and date-time payloads can make two renderers
  unequal. This does not change rendering. If your application uses equality
  to decide whether to resend or edit a message, compare the rendered strings
  in the parse mode you actually send instead. See
  [#153](https://github.com/Telorite/telorite/pull/153).

### teloxide — explicit entities and reply keyboard styles

- `DefaultParseMode` no longer adds a default parse mode alongside an
  explicitly supplied entity list, even if the list is empty. Omit the list
  to use the adaptor default; set an explicit parse mode if your request
  needs one. An explicitly set parse mode is unchanged. See
  [#102](https://github.com/Telorite/telorite/pull/102).
- Invalid outgoing styles on ordinary reply keyboards now fail local request
  validation, with the keyboard row and button in the error. Use a documented
  Bot API style or omit the style. This does not narrow incoming style
  deserialization or change Rich buttons. See
  [#97](https://github.com/Telorite/telorite/pull/97).

### teloxide-core — persisted numbers and webhook metadata

- `Percentage` accepts only `0..=100` on decode.
- An unsigned `UntilDate` timestamp above `i64::MAX` is rejected rather than
  wrapped. Timestamp `0` still means `Forever`; this bound does not imply
  that every `i64` is a supported date.
- `Rgb` rejects wire integers above `0xFFFFFF`. The Rust constructor
  `Rgb::from_u32` still keeps the low 24 bits, and `Argb` still accepts the
  full 32-bit range.

Existing valid encodings and Rust signatures are unchanged. If old stored
data contains these invalid numbers, handle the decode error and recover the
values from a trusted source; do not silently clamp or mask them during
migration. See [#293](https://github.com/Telorite/telorite/pull/293) and
[#307](https://github.com/Telorite/telorite/pull/307).

`WebhookInfo` serializes no configured webhook as `"url": ""` rather than
omitting the required field. The Rust field is still optional. If you compare
stored JSON or snapshots, update the expected wire object rather than
requiring field absence. See
[#298](https://github.com/Telorite/telorite/pull/298).

### teloxide-core — TON payment amounts

`SuggestedPostPaid::amount` is now `Option<i64>` so valid nanotoncoin payments
larger than `u32::MAX` can be decoded. Convert an existing `Option<u32>` using
`amount.map(i64::from)`, and keep wider values in downstream storage. Missing
amounts remain distinct from zero, and negative values still fail decoding.
See [#419](https://github.com/Telorite/telorite/pull/419).

### teloxide — webhook acknowledgement

The axum webhook handler returns HTTP 200 only after the in-memory listener
queue accepts the update. A body with valid JSON and one trustworthy
`update_id` that fails typed decoding is queued as `UpdateKind::Malformed`;
a body that cannot be quarantined returns 422. Telegram may retry non-2xx
responses. Do not treat 200 as proof of processing or persistence. See
[#335](https://github.com/Telorite/telorite/pull/335).

### teloxide-core — mentioned users

`mentioned_users()` may yield users it previously skipped, including poll
option authors, business senders, ephemeral recipients, direct-message topic
users, and `ChatFullInfo::guard_bot`. If you count unique users, deduplicate by
`UserId`; the iterator intentionally preserves duplicates. Existing sources
keep their relative order, and nested service payloads are not newly traversed
by these changes. See [#421](https://github.com/Telorite/telorite/pull/421)
and [#422](https://github.com/Telorite/telorite/pull/422).

### teloxide-core (next integration) — checklist task completion

`ChecklistTask` now preserves the optional chat that completed a task.
Add `completed_by_chat: None` to existing struct literals if there is no chat
to record. Existing JSON without that field remains valid. The completion
date still determines `is_completed()`.

### teloxide-core (next integration) — persisted chat permissions

In Telegram objects, omitted `can_manage_topics` and `can_edit_tag` now inherit
`can_pin_messages`, and omitted `can_react_to_messages` inherits
`can_send_messages`. Explicit `false` still denies the permission. The previous
Teloxide serializer always emitted `can_manage_topics`, but omitted
`can_react_to_messages` and `can_edit_tag` for explicit denials. For those two
fields, a missing value in older, unversioned JSON could mean either denial or
Telegram inheritance. The new decoder applies Telegram's defaults; it does not
guess the original intent.
If your application persisted permissions itself, re-encode or migrate them
with explicit booleans only when trusted provenance or the old effective
permissions are available. Do not blanket-convert missing fields to `false`
in data that may have come directly from Telegram.

### teloxide-core (next integration) — forward-compatible message decoding

`MessageKind` now has an `Unknown` variant for unrecognized message content.
Exhaustive matches must handle it. The variant preserves the content object as
JSON values (not original JSON bytes); it does not claim that the payload is
safe or valid to forward. `Message::text()` and `Message::caption()` return
`None` for opaque content, including manually constructed `Unknown` values.
Malformed payloads for a recognized content field remain deserialization
errors rather than falling back to `Unknown`. An empty content object remains
distinct as `MessageKind::Empty`.

Recognized common metadata on an `Unknown` message is still decoded into typed
fields and remains available through the corresponding getters; only the
unrecognized content is opaque. The default `Debug` output redacts both the
opaque payload and its metadata.

Known content-level auxiliary fields that accompany an unknown content
discriminator remain opaque with it; they do not populate text or caption
getters. An auxiliary field without any content discriminator is rejected.

`MessageCommon` now has an `api_kwargs: MessageApiKwargs` field. Struct literals
must initialize it, typically with `MessageApiKwargs::default()`. Use
`get`, `iter`, and `try_insert` to inspect or add extension fields;
`try_insert` rejects keys owned by known Bot API message fields. The map
preserves only unrecognized top-level fields when the message is decoded as
`MessageKind::Common`. It does not capture fields inside nested media,
service-message payloads, or message headers. Unknown content is represented by
`MessageKind::Unknown`, with recognized common metadata stored separately from
the opaque content. The corresponding public types are
`UnknownMessageContent`, `MessageApiKwargs`/`MessageApiKwargsError`, and
`MessageCommonMetadata`.

Message-content and `Update` deserialization now reject duplicate object keys
after JSON escape decoding. `serde_json::Value` cannot retain duplicate keys
or original byte spelling, so roundtrip guarantees are semantic JSON
roundtrips only, not byte-for-byte preservation.

`MediaPaid` now carries `caption`, `caption_entities`, and
`show_caption_above_media`. Struct literals must initialize them; use `None`,
`Vec::new()`, and `false` for paid media without a caption.

### teloxide-core (next integration) — update quarantine, persistence and wire decoding

`UpdateKind` now has a `Malformed` variant for polling updates whose body is
invalid but whose `update_id` is unique and valid. Exhaustive matches must
handle it. The variant carries a `QuarantinedUpdate`; the default dispatcher
logs and drops malformed polling updates without invoking the update handler,
so no custom handler or write-ahead log is required.

`StoredUpdate` is a separate versioned persistence format for updates and
quarantined payloads. It is not accepted by the Telegram `Update` decoder.
Consumers that need retention should persist a `StoredUpdate` before dispatch
and decode it explicitly; the versioned envelope rejects mismatched formats
and identifiers that do not match the stored payload.

`MediaLivePhoto` now preserves the legacy top-level `photo` field. Add
`photo: None` to existing struct literals. `Message::photo()` and
`filter_photo` now also match live-photo messages containing a static photo.

`RequestError` now uses a manual `Display`/`Debug`/`Error` implementation.
`InvalidJson` omits the raw response body from formatting and does not expose
the parser error through the standard source chain, so response contents are
not logged by default. Inspect the `source` and `raw` fields directly when
diagnostics require them.

`Update::id` is decoded through a typed `UpdateId`. Ordinary strings, floats,
negative values, out-of-range integers, and objects matching `serde_json`'s
private `Number` representation are rejected both with and without
`serde_json/arbitrary_precision`. An already-normalized `serde_json::Value`
cannot recover the original marker shape, because `arbitrary_precision`
normalizes such an object to a number; decode from JSON text (or construct a
typed `UpdateId`) when the original representation matters. Polling success
responses again ignore error-only `description` and `parameters` fields, while
error responses still validate them. See
`docs/serde-json-limitations.md` for the complete Serde boundary description.

### teloxide-core 0.17.0-rc.3 — checked UTF-16 entity offsets

Telegram entity offsets and lengths are UTF-16 code units, while Rust string
ranges use UTF-8 byte offsets. `MessageEntityRef::parse_checked(text, entities)`
converts valid ranges and returns the first malformed range as an
`EntityParseError` with the original entity index and reason. It rejects empty,
overflowed, out-of-bounds, and surrogate-splitting ranges.

The existing `MessageEntityRef::parse` remains best-effort: it skips ranges
that cannot be mapped and retains its historical empty-entity behavior. Use
`parse_checked` when malformed input must be reported rather than ignored.

#### Outbound window deadlines

`SchedulerConfigError::UnrepresentableWindowDuration` reports a rolling window
whose deadline cannot be represented from the current clock. An invalid runtime
update leaves the previous limits active. The enum is already non-exhaustive;
keep a wildcard arm if you match individual errors. Very large RetryAfter
values fail closed at the representable horizon. Intermediate timer wake-ups
recheck the deadline; they do not let traffic through early.

#### Drafter timer configuration

A coalescing interval, minimum update interval, request timeout, or terminal
timeout that cannot be represented as an active timer deadline now fails before
worker creation with
`DraftStartError::InvalidConfig(DraftConfigError::UnrepresentableDeadline(field))`.
Add an arm for `UnrepresentableDeadline` when matching `DraftConfigError`
exhaustively. There is no new fixed duration cap. Unused refresh durations
are ignored and preview retry delays are measured by elapsed time.

#### Outbox timing errors

Handle `OutboxWorkerError::InvalidRetryDelay` and
`InMemoryOutboxError::InvalidLeaseDuration` when matching all variants.
A lease must be positive and its expiry must be representable. Positive
sub-millisecond leases are still accepted where representable; timer
scheduling does not guarantee a wake before every such expiry. An overflowing
retry delay is no longer shortened to an immediate retry.

```rust
use teloxide_core::outbound::{InMemoryOutboxError, OutboxWorkerError};

fn invalid_timing(error: &OutboxWorkerError<InMemoryOutboxError>) -> bool {
    match error {
        OutboxWorkerError::InvalidLeaseDuration | OutboxWorkerError::InvalidRetryDelay => true,
        OutboxWorkerError::Store(error) => {
            matches!(error, InMemoryOutboxError::InvalidLeaseDuration)
        }
    }
}
```

## 0.21.0-rc.2 - 2026-11-23

### Bot API 10.5

`get_me()` now returns `BotFullInfo`. Its `user` field still exposes the
bot's common `User` identity, and `Me` remains an alias for source migration.
Bot-only settings such as `can_join_groups`, `supports_inline_queries`,
`has_topics_enabled` and `can_manage_bots` now live on `BotFullInfo`; remove
these fields from `User` struct literals and initialize them on `BotFullInfo`
when constructing one directly.

**Saved `Me` values from 0.20 are not `BotFullInfo` snapshots.** Invalidate
persisted bot-identity caches during the upgrade and refill them with
`get_me()`. The `Me` alias preserves the Rust name, not the serialized
format; current `BotFullInfo` deserialization requires Telegram's current
capability fields.

For historical records, keep a separate reader for the 0.20 format.
A 0.20 `Me` **serialized by the library** omitted false values for
`supports_guest_queries`, `supports_join_request_queries`,
`has_topics_enabled`, `allows_users_to_create_topics`, and `can_manage_bots`.
Those omissions mean false in that versioned format. By contrast,
`needs_inline_query_location` and `has_topic_sidebar` were not recorded at
all: keep them unknown in your historical representation. Do not copy today's
bot settings into old snapshots or fill missing current Bot API fields
with defaults. A raw recorded response is not necessarily a 0.20 library
snapshot; use the format of its original producer.

`set_my_settings()` has no required arguments. Chain only the settings to
change; omitted setters are not sent and Telegram leaves those settings as is.
`callback_query_mode` takes `CallbackQueryMode::{Default, Auto, Inline}`. Code
handling callback queries from bot-authored messages should accept the
`inline_message_id` form selected by this setting.

Expandable rich quotations now use `blocks: Vec<...>` instead of `text`; input
blocks can contain any `InputRichBlock`. `WriteAccessAllowed` has a new optional
`inviter` field for owner-invited users. See the [10.5 official-source audit](docs/bot-api-10.5/README.md).

## 0.21.0-rc.1 - 2026-11-09

### Bot API 10.4

Upgrade from `teloxide 0.20.x` to `0.21.0-rc.1` and from `teloxide-core 0.16.x` to `0.17.0-rc.1`. The `teloxide-macros` beta-compatibility fix is released as `0.11.2-rc.1`.

The chat target is now optional on the 14 methods that support ephemeral replies.
Move the first argument to `.chat_id(...)` for normal or receiver-targeted sends:

```rust,ignore
// Before:
bot.send_message(chat_id, "Hello").await?;
bot.send_photo(chat_id, photo).await?;
// After:
bot.send_message("Hello").chat_id(chat_id).await?;
bot.send_photo(photo).chat_id(chat_id).await?;
// A callback-only reply has no chat target or receiver:
bot.send_message("Only you can see this")
    .ephemeral_message_parameters(EphemeralMessageParameters::reply(callback.id.0))
    .await?;
```

This applies to `send_message`, `send_rich_message`, `send_animation`, `send_audio`,
`send_contact`, `send_document`, `send_live_photo`, `send_location`, `send_photo`,
`send_sticker`, `send_venue`, `send_video`, `send_video_note` and `send_voice`, plus
their payload constructors. Import the relevant setters or `prelude::*`. Code
mutating payload fields directly must set `chat_id` and `receiver_user_id` to
`Some(...)`. `EphemeralMessageParameters::new(user_id)` still constructs a
receiver-targeted message. Bots must still answer the original callback query.
A missing chat target is valid only for a callback-only reply. Empty ephemeral
parameters and receiver-targeted sends without a chat fail locally with
`RequestError::Validation`, including through `send_ref()`.

New enum variants require updating exhaustive matches on `UpdateKind`,
`AllowedUpdate`, `MediaKind`, `MessageKind`, `ExternalReplyInfoKind`,
`InputMessageContent`, `MessageEntityKind` and `RichTextObject`. Struct literals
for `ChatFullInfo`, `TextQuote` and `ReplyParameters` need their new optional
fields. `AreaPosition` is the canonical name; `StoryAreaPosition` remains an
alias. Rich-text types now implement truthful `Eq` and `Hash`, preserving those
traits on `ReplyParameters` and existing payloads.

Use `Update::filter_widget_query()` and `Update::filter_shared_widget_query()`
for subscription-aware dispatch. `edit_message_widget_data` and its `_inline`
sibling return `True`, as does `edit_shared_widget_data`. Empty data removes it;
omitted data leaves it unchanged. See the [10.4 audit](docs/bot-api-10.4/README.md)
for production restrictions, query deadlines and shared-widget pacing.

`Outbound` now isolates widget edit penalties using `OutboundScope::Resource`.
For message-addressed shared public-data edits, call `.shared_widget(widget_id)`
to coordinate with `edit_shared_widget_data` on the same queue. Without that
annotation only the message address is known. The annotation must match the
final payload target; it never changes Telegram parameters. Pace successful
shared public-data updates in application code.

### Bot API 10.3

This fork now exposes Telegram Bot API 10.3. The generated send methods use
`EphemeralMessageParameters` for ephemeral delivery, and message draft methods
accept `can_stop` and `keep_on_stop` for the native Stop button flow.

New public models cover rich-message buttons and document/expandable-quote/table
blocks, disabled inline buttons, force-reply markup flags, stopped-generation
updates, and community-joined service messages. Code that constructs affected
structs with literals should initialize the new fields; constructors remain the
preferred option where available.

### Drafter Stop lifecycle

Native text and rich-message drafters can opt into Telegram's Stop button and
correlate `stopped_message_generation` updates without taking ownership of the
worker away from the update handler:

```rust
let (drafter, sink) = TelegramDrafter::native_text_with_options(
    bot,
    UserId(7),
    DraftConfig::default(),
    InProcessRateLimiter::default(),
    TelegramSendOptions::default(),
    TelegramDraftOptions::default()
        .stop_button()
        .preserve_on_stop(),
)?;
let handle = drafter.handle();

// In the stopped-generation update handler:
if handle.matches_generation_stopped(&stopped) {
    handle.stop().await?;
}
```

`handle.stop()` performs the same backend cleanup as `Drafter::abort`. After
the handle stops a worker, do not call `finish` on the owning `Drafter`.
`native_rich_with_options` provides the equivalent API for rich-message drafts.

### Rich button builders

The new fields remain available for struct-literal users, while the common
button flow can use backward-compatible constructors and builders:

```rust
let rich = InputRichMessage::blocks([
    InputRichBlock::Buttons(
        InputRichBlockButtons::new([
            RichMessageButton::callback("Continue", "continue").style("primary"),
            RichMessageButton::disabled("Unavailable"),
        ])
        .align("center"),
    ),
]);
```

`InlineKeyboardButton::style` and
`InlineKeyboardButton::icon_custom_emoji_id` expose the corresponding native
button fields on the existing inline-button primitive.

Rich-message button blocks are validated before dispatch. Applications that
construct buttons with struct literals must provide exactly one action, use a
supported style/alignment, keep callback data within 1-64 UTF-8 bytes, and
send between one and eight buttons per row.

`edit_ephemeral_message_text` now mirrors the Bot API's two optional content
fields. Pass text through `.text(...)` or rich content through
`.rich_message(...)`; at least one must be present, and both may be supplied:

```rust
let request = bot
    .edit_ephemeral_message_text(chat_id, receiver_user_id, ephemeral_message_id)
    .rich_message(InputRichMessage::html("<b>updated</b>"));
```

`ChatAdministratorRights::can_send_welcome_messages` is now a defaulted
`bool`, matching `ChatMemberAdministrator`. Struct literals should use
`false`/`true` instead of `None`/`Some(...)`.

### Ephemeral messages and status previews

`TelegramSendOptions::ephemeral_message_parameters` is intended for an
ephemeral send. `StatusThenText` and `StatusThenRich` deliberately remove that
option from their temporary status request because the status lifecycle edits
ordinary messages. Update a true ephemeral message with the dedicated
`edit_ephemeral_message_text`, `edit_ephemeral_message_media`,
`edit_ephemeral_message_caption` or `edit_ephemeral_message_reply_markup`
methods instead.

Direct uploads nested in rich draft documents are rejected before transport;
the validation error path identifies `rich_message.blocks[N].document.media`
or `.document.thumbnail` precisely.

### Checked drafter targets and error diagnostics

Native Telegram draft backends accept `UserId` rather than a general
`ChatId`, which keeps group and channel identifiers out of their constructors.
If an application selects a policy after inspecting a Telegram chat, call
`TelegramDrafterPolicy::try_mode_for(is_private_chat)`. It returns
`DraftStartError::UnsupportedTarget` for `NativeOnly` on non-private chats;
`NativeInPrivateStatusInChats` continues to select the status-preview fallback.

Custom drafter observers can override `DrafterObserver::record_error` to
consume `DrafterErrorEvent` with its `DrafterErrorClass` and
`DeliveryCertainty`. Existing observers remain source-compatible because the
hook defaults to the ordinary lifecycle `record` callback. Raw Telegram
errors and preview payloads are not exposed by this diagnostic event.

## 0.19 -> 0.20

This release promotes the Bot API 10.3 and Drafter work from the development
line:

- `teloxide`: `0.19.x` -> `0.20.0`
- `teloxide-core`: `0.15.x` -> `0.16.0`
- `teloxide-macros`: remains `0.11.1` (no macro API changed)

Update direct dependencies together:

```toml
teloxide = { version = "0.20.0", features = ["macros", "drafter", "rich-text"] }
# Only if used directly:
teloxide-core = "0.16.0"
teloxide-macros = "0.11.1"
```

The release now validates rich-message buttons recursively, including inline
`RichTextButton` objects. Rich button labels may contain only plain text,
custom emoji and date-time objects; `LoginUrl.bot_username` is not accepted
in rich buttons, and `login_url` is rejected for ephemeral rich edits.

Rich drafts accept reusable Telegram `file_id` values only. Local uploads and
URL-backed files are rejected before transport. Regular inline keyboard styles
are also checked before dispatch and must be one of `danger`, `success` or
`primary`.

Rich media identifiers used by `tg://` links must be 1-64 ASCII characters from
`[A-Za-z0-9_-]`.

## 0.18 -> 0.19

This fork updates the workspace crates together:

- `teloxide`: `0.18.x` -> `0.19.x`
- `teloxide-core`: `0.14.x` -> `0.15.x`
- `teloxide-macros`: `0.11.x` -> `0.11.1`

Update direct dependencies together rather than mixing crate generations:

```toml
teloxide = { version = "0.19.0", features = ["macros"] }
# Only if used directly:
teloxide-core = "0.15.0"
teloxide-macros = "0.11.1"
```

### Outbound scheduler

The new scheduler is opt-in. Existing `Bot` request behavior is unchanged; wrap a bot with `Bot::outbound(queue)` only when the application wants bounded admission, rate windows or ordering lanes. The scheduler does not retry ordinary requests automatically. A completed request reports `Success`, `Failed` or an explicit `RetryAfter` penalty; retry policy remains with the caller.

`OrderedStart` releases an ordering lane after `OutboundPermit::start()`, while `Serial` keeps it until completion. The durable outbox is at-least-once: applications must use idempotency keys when a remote operation can be replayed after an ambiguous transport result.

For FIFO admission with bounded concurrency, use
`OutboundQueueHandle::bounded_ordered_start_lane(max_in_flight)` and attach
the returned lane with `ScheduledRequest::on_ordered_start_lane`. Grants are
FIFO, completions may arrive in any order, and each completion frees one
bounded slot; this mode does not require an explicit `start()` call.

### teloxide-core

Bot API 10.0 support adds new public fields to several structs, including
`User`, `Message`, `MessageCommon`, `KeyboardButton`, `InlineKeyboardButton`,
`ChatPermissions`, chat member variants, gift types, poll types and media types.
If you construct these structs manually, add the new fields explicitly:

```diff
 User {
     id,
     is_bot,
     first_name,
     last_name,
     username,
     language_code,
     is_premium,
     added_to_attachment_menu,
+    supports_guest_queries: false,
+    has_topics_enabled: false,
+    allows_users_to_create_topics: false,
+    can_manage_bots: false,
 }
```

For optional fields, use `None`; for new boolean flags, use `false` unless you
need a different value.

`EditMessageTextInline::disable_web_page_preview` was replaced by
`EditMessageTextInline::link_preview_options`. To disable previews, pass
`LinkPreviewOptions` with `is_disabled: true`; the new setter also supports the
full link-preview configuration.

## 0.17 -> 0.18

This fork updates the workspace crates together:

- `teloxide`: `0.17.x` -> `0.18.x`
- `teloxide-core`: `0.13.x` -> `0.14.x`
- `teloxide-macros`: `0.10.x` -> `0.11.x`

Update direct dependencies together rather than mixing crate generations:

```toml
teloxide = { version = "0.18.0", features = ["macros"] }
# Only if used directly:
teloxide-core = "0.14.0"
teloxide-macros = "0.11.0"
```

### Bot API 10.2 model additions

Bot API 10.2 adds rich-message models and new update/model fields. Code that constructs public structs with struct literals may need to initialize newly added fields, including `BotCommand::is_ephemeral`. Prefer constructors where available.

Subscription updates are represented by `BotSubscriptionUpdated`; `BotSubscriptionState` retains unknown future wire values as `Unknown(String)` instead of treating them as a known state. Match the new update kind and keep a fallback branch for unknown subscription states.

### Rich messages

Rich messages now have typed outgoing models. Use `InputRichMessage` with `send_rich_message` and `send_rich_message_draft`, and use the rich setters for the rich variants of `edit_message_text` and `edit_message_text_inline`:

```rust
let rich = InputRichMessage::blocks([
    InputRichBlock::Paragraph(InputRichBlockParagraph {
        text: RichText::from("Hello"),
    }),
]);

bot.send_rich_message(chat_id, rich).await?;
```

`InputMessageContent::Rich(InputRichMessageContent::new(rich))` can be used in supported inline, guest, Web App, and prepared-message results. Rich input content is outgoing-only; it is not a replacement for deserializing legacy `InlineQueryResult` payloads.

`Thinking` blocks are valid only for `send_rich_message_draft`. New direct file uploads are not supported by drafts: use a Telegram `file_id` or URL instead of `InputFile::memory`, `InputFile::file`, or `InputFile::read`. Inline-message edits have the same no-new-upload restriction.

### Request validation

Requests are validated automatically before serialization and transport. No explicit `validate()` call is needed. Validation checks only static constraints that are fully determined by the payload; Telegram remains responsible for permissions, capabilities, resource existence, and other server-side state.

Local validation failures are returned as a distinct `RequestError::Validation(RequestValidationError)` and no HTTP request is sent. If code matches `RequestError` exhaustively, add this arm:

```rust
match error {
    RequestError::Validation(validation) => {
        log::warn!("invalid request: {validation}");
    }
    _ => {
        // Keep the existing Telegram/API and transport error handling.
    }
}
```

The validation error contains a structured `RequestFieldPath`, so callers should not parse its display text. The first non-rich rule is that `send_message_draft` rejects `draft_id == 0`; non-zero negative values remain valid because the Bot API requires only a non-zero identifier.

Existing non-rich requests keep their wire format and do not require code changes unless they use the new rich methods or exhaustive matches over newly extended public enums.

## 0.16 -> 0.17

### teloxide

TBA removed `hide_url` field from `InlineQueryResultArticle`. Just don't pass the url instead:

```diff
InlineQueryResultArticle::new(
    "01".to_string(),
    "DuckDuckGo Search".to_string(),
    InputMessageContent::Text(InputMessageContentText::new(format!(
        "https://duckduckgo.com/?q={}",
        q.query
    ))),
)
-.url("https://duckduckgo.com/about".parse().unwrap())
-.hide_url(true)
```

`create_forum_topic` was fixed to only require `chat_id` and `name`, making `icon_color` and `icon_custom_emoji_id` optional

```diff
-bot.create_forum_topic(chat_id, name, icon_color, icon_custom_emoji_id).await
+bot.create_forum_topic(chat_id, name)
+.icon_color(icon_color)
+.icon_custom_emoji_id(icon_custom_emoji_id)
+.await
```

`TransactionPartnerUser` was reworked to have a `kind` field. To access the fields you had you need to call an appropriate getter

```diff
-let invoice_payload = transaction_partner_user.invoice_payload;
+let invoice_payload = transaction_partner_user.invoice_payment().unwrap().invoice_payload;

-let gift = transaction_partner_user.gift;
+let gift = transaction_partner_user.gift_purchase().unwrap().gift;
```

## 0.15 -> 0.16

### teloxide

A lot of previously `String` type ids got their own types. To easily convert into them you can just add `.into()`

```diff
-InputFile::file_id("123456")
+InputFile::file_id("123456".into())
```

Or you could also:

```diff
-InputFile::file_id("123456")
+InputFile::file_id(FileId("123456".to_string()))
```

And borrowed id types will have to be cloned now:

```diff
-bot.answer_callback_query(&q.id).await?;
+bot.answer_callback_query(q.id.clone()).await?;
```

Also `refund_star_payment`, `SuccessfulPayment` and `StarTransaction` switched from `String` to `TelegramTransactionId` in `telegram_payment_charge_id`/`id`:

```diff
-bot.refund_star_payment(user_id, "txn").await?;
+bot.refund_star_payment(user_id, "txn".into()).await?;
```

dptree's handler signature has changed:

```diff
type UpdHandler = Handler<
    'static,
-    DependencyMap,
    core::result::Result<(), Box<dyn std::error::Error + Send + Sync + 'static>>,
    teloxide::dispatching::DpHandlerDescription,
>;
```

## 0.14.1 -> 0.15.0

### teloxide

The `DispatcherBuilder::stack_size` method is now a no-op; you can remove it from your code if you use it:

```diff
Dispatcher::builder(bot, handler)
    .dependencies(dptree::deps![/* ... */])
    .default_handler(|upd| async move {
        log::warn!("Unhandled update: {:?}", upd);
    })
    .error_handler(LoggingErrorHandler::with_custom_text(
        "An error has occurred in the dispatcher",
    ))
-    .stack_size(8 * 1024 * 1024)
+
    .enable_ctrlc_handler()
    .build()
    .dispatch()
    .await;
```

Some underlying errors in `RequestError` and `DownloadError` are now wrapped in an `Arc` (e.g., `reqwest::Error`, `serde_json::Error` and others). If you happen to construct those variants, you must now wrap them via `Arc::new`:

```diff
- RequestError::Network(my_error)
+ RequestError::Network(Arc::new(my_error))
```

(This is done in order to implement `Clone` for `RequestError` and `DownloadError`.)

Also, note that our examples now contain code with "middlewares" that show how to execute functions _before_ and _after_ some endpoint:
  - [`examples/middlewares.rs`]
  - [`examples/middlewares_fallible.rs`]

[`examples/middlewares.rs`]: crates/teloxide/examples/middlewares.rs
[`examples/middlewares_fallible.rs`]: crates/teloxide/examples/middlewares_fallible.rs

## 0.13 -> 0.14

### teloxide

We have finally introduced three different categories for syntactic sugar:

1. A new trait `RequestReplyExt` that adds `.reply_to(msg)`, equivalent to `.reply_parameters(ReplyParameters::new(msg.id))`

```diff
- bot.send_dice(msg.chat.id).reply_parameters(ReplyParameters::new(msg.id)).await?;
+ bot.send_dice(msg.chat.id).reply_to(msg).await?;
// or
+ bot.send_dice(msg.chat.id).reply_to(msg.id).await?;
```

2. A new trait `RequestLinkPreviewExt` that adds `.disable_link_preview(true)`, equivalent to `.link_preview_options(options)`

```diff
- let options = LinkPreviewOptions {
-     is_disabled: true,
-     url: None,
-     prefer_small_media: false,
-     prefer_large_media: false,
-     show_above_text: false,
- };
- bot.send_message(msg.chat.id, "https://github.com/teloxide/teloxide").link_preview_options(options).await?;
+ bot.send_message(msg.chat.id, "https://github.com/teloxide/teloxide").disable_link_preview(true).await?;
```

3. A new trait `BotMessagesExt` that adds a shorter method for anything that requires both `msg.id` and `msg.chat.id`:

```diff
- bot.edit_message_text(msg.chat.id, msg.id, text).await?;
+ bot.edit_text(msg, text).await?;
```

```diff
- bot.forward_message(to_chat_id, msg.chat.id, msg.id).await?;
+ bot.forward(to_chat_id, msg).await?;
```

```diff
- bot.delete_message(msg.chat.id, msg.id).await?;
+ bot.delete(msg).await?;
```

And others like `bot.edit_live_location`, `bot.stop_live_location`, `bot.set_reaction`, `bot.pin`, `bot.unpin`, `bot.edit_caption`, `bot.edit_media`, `bot.edit_reply_markup`, `bot.stop_poll_message` and `bot.copy` methods

#### Breaking changes introduced by newer TBA versions support

Type of argument `options` in `send_poll` method was changed from `Vec<String>` to `Vec<InputPollOption>`. But `InputPollOption` can be constructed from `String/&str`:

```diff
-let options: Vec<String> = vec!["First".to_owned(), "Second".to_owned(), "Third".to_owned()];
-bot.send_poll(msg.chat.id, "Question", options).await?;
+let options: Vec<InputPollOption> = vec!["First".into(), "Second".into(), "Third".into()];
+bot.send_poll(msg.chat.id, "Question", options).await?;
```

`getChat` method now returns `ChatFullInfo` struct instead of `Chat` and most of the fields and methods was moved from `Chat` to `ChatFullInfo`.
Also `available_reactions` was moved from `Chat` to `ChatPublicFullInfo`. `ChatFullInfo` got `available_reactions` method for convenience:

```diff
-let chat: Chat = bot.get_chat(msg.chat.id).await?;
-let availible_reactions = chat.available_reactions;
+let chat: ChatFullInfo = bot.get_chat(msg.chat.id).await?;
+let availible_reactions = chat.available_reactions();
```

`live_period` field type became `LivePeriod` everywhere instead of `u32` and it implements `Into<LivePeriod> for u32`:

```diff
-live_period: Some(1),
+live_period: Some(1.into()),
```

`mentioned_users()` method in the `ChatMemberUpdated` and `Message` structs no longer able to track mentioned users in the chat e.g. from pinned messages in it. `mentioned_users()` method in the `ChatJoinRequest` struct was removed completely as it become useless. The only way to track mentioned users again is to call `get_chat()` method and call `mentioned_users()` on the returned `ChatFullInfo` struct.

`provider_token` field in `InputMessageContentInvoice` struct and `sendInvoice` and `createInvoiceLink` methods is now optional:

```diff
bot.create_invoice_link(
    "Name",
    "Description",
    "payload",
-    "",
    "XTR",
    [LabeledPrice {
        label: "Subscription",
        amount: 100,
    }],
)
+.provider_token("provider_token")
.await?;
```

## 0.11 -> 0.12

### teloxide

The `rocksdb-storage` feature and associated items were removed. If you need to use RocksDB, you can use the [`teloxide-rocksdb`] crate.

[`teloxide-rocksdb`]: https://github.com/teloxide/teloxide-rocksdb

## 0.11 -> 0.11.3

### teloxide

We have introduced the new trait `CommandRepl` that replaces the old `commands_repl_(with_listener)` functions:

```diff
- teloxide::commands_repl(bot, answer, Command::ty())
+ Command::repl(bot, answer)
```

```diff
- teloxide::commands_repl_with_listener(bot, answer, listener, Command::ty())
+ Command::repl_with_listener(bot, answer, listener)
```

## 0.10 -> 0.11

### core

Requests can now be `.await`ed directly, without need of `.send()` or `AutoSend`.
If you previously used `AutoSend` adaptor, you can safely remove it:

```diff
-let bot = Bot::from_env().auto_send();
+let bot = Bot::from_env();
```

```diff
-async fn start(bot: AutoSend<Bot>, dialogue: MyDialogue, msg: Message) -> HandlerResult {
+async fn start(bot: Bot, dialogue: MyDialogue, msg: Message) -> HandlerResult {
```

`File`'s and `FileMeta`'s fields now don't have `file_` prefix.
If you previously accessed the fields, you'll need to change remove the prefix:

```diff
-_ = file.file_size;
+_ = file.size;
```

`Animation`, `Audio`, `Document`, `PassportFile`, `PhotoSize`, `Video`, `VideoNote` and `Voice` now contain `FileMeta` instead of its fields.
Together with rename of `FileMeta`'s fields, you'll need to change `_` to `.`:

```diff
-_ = animation.file_size;
+_ = animation.file.size;
```

Message id fields and parameters now use `MessageId` type, instead of `i32`.
You may need to change code accordingly:

```diff
-let id: i32 = message.id;
+let id: MessageId = message.id;
```
```diff
let (cid, mid): (ChatId, i32) = get_message_to_delete_from_db();
-bot.delete_message(cid, mid).await?;
+bot.delete_message(cid, MessageId(mid)).await?;
```

Note that at the same time `MessageId` is now a tuple struct.
If you've accessed its only field you'll need to change it too:

```diff
-let MessageId { message_id } = bot.copy_message(dst_chat, src_chat, mid).await?;
+let MessageId(message_id) = bot.copy_message(dst_chat, src_chat, mid).await?;
save_to_db(message_id);
```

Because of API updates `Sticker` type was refactored again.
You may need to change code accordingly.
See `Sticker` documentation for more information about the new structure.

### teloxide

You can now write `Ok(())` instead of `respond(())` at the end of closures provided to RELPs:

```diff
teloxide::repl(bot, |bot: Bot, msg: Message| async move {
    bot.send_dice(msg.chat.id).await?;
-    respond(())
+    Ok(())
})
.await;
```

This is because REPLs now require the closure to return `RequestError` instead of a generic error type, so type inference works perfectly for a return value. If you use something other than `RequestError`, you can transfer your code to `teloxide::dispatching`, which still permits a generic error type.

"Stop tokens" were refactored, the trait is now removed and the types were renamed:

```diff
-use teloxide::dispatching::stop_token::{AsyncStopToken, AsyncStopFlag};
+use teloxide::stop::{StopToken, StopFlag, mk_stop_token};

-let (token, flag): (AsyncStopToken, AsyncStopFlag) = AsyncStopToken::new_pair();
+let (token, flag): (StopToken, StopFlag) = mk_stop_token();
```

### macros

`parse_with` now accepts a Rust _path_ to a custom parser function instead of a string:

```diff
fn custom_parser(input: String) -> Result<(u8,), ParseError> {
    todo!()
}

#[derive(BotCommands)]
enum Command {
-    #[command(parse_with = "custom_parser")]
+    #[command(parse_with = custom_parser)]
    Num(u8),
}
```

`rename` now only renames a command literally; use `rename_rule` to change the case of a command:

```diff
#[derive(BotCommands)]
- #[command(rename = "lowercase", description = "These commands are supported:")]
+ #[command(rename_rule = "lowercase", description = "These commands are supported:")]
enum Command {
    // ...
}
```

## 0.9 -> 0.10

### core

We've added some convenience functions to `InlineKeyboardButton` so it's easier to construct it. Consider using them instead of variants:
```diff
-InlineKeyboardButton::new("text", InlineKeyboardButtonKind::Url(url))
+InlineKeyboardButton::url("text", url)
```

`file_size` fields are now `u32`, you may need to update your code accordingly:

```diff
-let file_size: u64 = audio.file_size?;
+let file_size: u32 = audio.file_size;
```

Some places now use `FileMeta` instead of `File`, you may need to change types.

`Sticker` and `StickerSet` now has a `kind` field instead of `is_animated` and `is_video`:

```diff
+use teloxide::types::StickerKind::*;
-match () {
+match sticker.kind {
-    _ if sticker.is_animated => /* handle animated */,
+    Animated => /* handle animated */,
-    _ if sticker.is_video => /* handle video */,
+    Video => /* handle video */,
-    _ => /* handle normal */,
+    Webp => /* handle normal */,
}
```

### teloxide

Teloxide itself doesn't have any major API changes.
Note however that some function were deprecated:
- Instead of `dispatching::update_listeners::polling` use `polling_builder`
- Instead of `Dispatcher::setup_ctrlc_handler` use `DispatcherBuilder::enable_ctrlc_handler`

## 0.7 -> 0.8

### core

`user.id` now uses `UserId` type, `ChatId` now represents only _chat id_, not channel username, all `chat_id` function parameters now accept `Recipient` (if they allow for channel usernames).

If you used to work with chat/user ids (for example saving them to a database), you may need to change your code to account for new types. Some examples how that may look like:
```diff
-let user_id: i64 = user.id;
+let UserId(user_id) = user.id;
db.save(user_id, ...);

-let chat_id: i64 = db.get();
+let chat_id = ChatId(db.get());
bot.send_message(chat_id, "Hi!").await?;
```

`RequestError::RetryAfter` now has a field of type `Duration`, instead of `i32`.

### teloxide

The old dispatching system was removed. If you still hasn't moved to the new one, read the [0.5 -> 0.6 migration guide] for more information on this topic. Note that since the old dispatching was removed, the new dispatching system now lives in the `dispatching` module, **not** `dispatching2` module.

If you implement `UpdateListener` yourself, note that `StopToken` is now required to be `Send`.

`BotCommand` trait was renamed to `BotCommands`. `BotCommands::descriptions` not returns `CommandDescriptions` instead of `String`. To get string, you can call `.to_string()`.

`#[derive(DialogueState)]` is deprecated in favour of `teloxide::handler!`, a more flexible API for dealing with dialogues. [`examples/dialogue.rs`](https://github.com/teloxide/teloxide/blob/03521bfd3d68f6f576dcc44b5473aaa5ce9b553f/examples/dialogue.rs) shows how to use it.

[0.5 -> 0.6 migration guide]: #05---06

## 0.6 -> 0.7

### teloxide

In order to make `Dispatcher` implement `Send`, `DispatcherBuilder::{default_handler, error_handler}` now accept handlers that implements `Send + Sync`. If you used `!Send` or `!Sync` handlers here, you may need to change that.

## 0.5 -> 0.6

### core

 - `InputFile` now can't be created like `InputFile::Url(url)` or matched on, use constructors like `InputFile::url`, `InputFile::file`, etc.
 - `RequestError` and `DownloadError` error variants were slightly renamed
- `ChatPermissions` is now bitflags.

### teloxide

v0.6 of teloxide introduces a new dispatching model based on the [chain of responsibility pattern]. To use it, you need to replace `prelude` with `prelude2` and `dispatching` with `dispatching2`. Instead of using old REPLs, you should now use `teloxide::repls2`.

The whole design is different from the previous one based on Tokio streams. In this section, we are only to address the most common usage scenarios.

First of all, now there are no streams. Instead of using streams, you use [`dptree`], which is a more suitable alternative for our purposes. Thus, if you previously used `Dispatcher::messages_handler`, now you should use `Update::filter_message()`, and so on.

Secondly, `Dispatcher` has been split into two separate abstractions: `DispatcherBuilder` and `Dispatcher`. The calling sequence is simple: you call `Dispatcher::builder(bot, handler)`, set up your stuff, and then call `.build()` to obtain `Dispatcher`. Later, you can `.setup_ctrlc_handler()` on it and finally `.dispatch()` (or `.dispatch_with_listener()`).

Lastly, the dialogue management system has been greatly simplified. Just compare the [new `examples/dialogue.rs`](https://github.com/teloxide/teloxide/blob/25f863402d4f377f573ce2ba394f5b768ee8052e/examples/dialogue.rs) with the [old one](https://github.com/teloxide/teloxide/tree/2a6067fe94773a0015627a6aaa1930b8f88b6da0/examples/dialogue_bot/src) to see the difference. Now you don't need `TransitionIn`, `TransitionOut`, `#[teloxide(subtransition)]`, etc. All you need is to derive `DialogueState` for your FSM enumeration, call `.enter_dialogue()` and write handlers for each of a dialogue's states. Instead of supplying dependencies in the `aux` parameter of `Transition::react`, you can just call `.dependencies()` while setting up the dispatcher and all the dependencies will be passed to your handler functions as parameters.

For more information, please look at the appropriate documentation pages and the [updated examples](https://github.com/teloxide/teloxide/tree/master/examples). Note that, in one of the upcoming releases, the old dispatching model will be removed, so we highly encourage you to migrate your bots to the new one.

Thanks for using teloxide!

[chain of responsibility pattern]: https://en.wikipedia.org/wiki/Chain-of-responsibility_pattern
[`dptree`]: https://github.com/p0lunin/dptree

## 0.4 -> 0.5

### core

#### Field type changes

Types of some fields were changed to be more accurate. 
If you used them, you may need to change types in your code too.

Example:
```diff
let ps: PhotoSize = /* ... */;
-let w: i32 = ps.width;
+let w: u32 = ps.width;
```

List of changed types:
- `PhotoSoze::width`: `i32` -> `u32`
- `PhotoSoze::height`: `i32` -> `u32`
- `Restricted::until_date`: `i32` -> `DateTime<Utc>`
- `Kicked::until_date` (`Banned::until_date`): `i32` -> `DateTime<Utc>`
- `PublicChatSupergroup::slow_mode_delay`: `Option<i32>` -> `Option<u32>`
- `User::id`: `i32` -> `i64` (note: all methods which are accepting `user_id` were changed too)


#### Method output types

In teloxide `v0.4` (core `v0.2`) some API methods had wrong return types.
This made them practically unusable as they've always returned parsing error.
On the off-chance you were using the methods, you may need to adjust types in your code.

List of changed return types:
- `get_chat_administrators`: `ChatMember` -> `Vec<ChatMember>`
- `send_chat_action`: `Message` -> `True`
- `leave_chat`: `String` -> `True`
- `pin_chat_message`: `String` -> `True`
- `set_chat_description`: `String` -> `True`
- `set_chat_photo`: `String` -> `True`
- `set_chat_title`: `String` -> `True`
- `unpin_all_chat_messages`: `String` -> `True`
- `unpin_chat_message`: `String` -> `True`


#### Method parameter types

Some API methods accept different types now. 
If you've used changed parameters, you need to adjust code for new types.

Examples:
```diff
let bot = Bot::new("TOKEN").auto_send();

-bot.set_webhook("url").await?;
+bot.set_webhook(Url::parse("url").unwrap()).await?;

let link = bot
    .create_chat_invite_link(chat_id)
-    .expire_date(timestamp)
# Note: this is not the only way to create `DateTime`. Refer to `chrono` docs for more.
+    .expire_date(DateTime::<Utc>::from_utc(
+        NaiveDateTime::from_timestamp(timestamp, 0), Utc)
+    )
    .await?;
```

See also: [teloxide examples fixes](https://github.com/teloxide/teloxide/pull/408/files/369e43aa7ed1b192d326e6bdfe76f3560001353f..18f88cc034e97fd437c48930728c1d5d2da7a14d).

List of changed required params:
- `SetWebhook::url`: `String` -> `Url`

List of changed optional params:
- `AnswerCallbackQuery::url`: `String` -> `Url`
- `SendInvoice::photo_url`: `String` -> `Url`
- `CreateChatInviteLink::expire_date`: `i64` -> `DateTime<Utc>` 
- `EditChatInviteLink::expire_date`: `i64` -> `DateTime<Utc>` 
- `KickChatMember::until_date`: `u64` -> `DateTime<Utc>` 
- `RestrictChatMember::until_date`: `u64` -> `DateTime<Utc>` 
- `SendPoll::close_date`: `u64` -> `DateTime<Utc>` 


#### Renamed items

Some items (fields, variants, types, methods) were renamed.
If you used them, you should start using new names.

Example:
```diff
-bot.send_chat_action(chat, ChatAction::RecordAudio).await?;
+bot.send_chat_action(chat, ChatAction::RecordVoice).await?;

-if chat_member.is_kicked() {
+if chat_member.is_banned() {
    /* ... */
}
```

List of renamed items:
- `ChatAction::RecordAudio` -> `RecordVoice`
- `ChatAction::UploadAudio` -> `UploadVoice`
- `ChatMemberKind::Creator` -> `Owner`
- `ChatMemberKind::Kicked` -> `Banned`
- `Creator` -> `Owner`
- `Kicked` -> `Banned`
- `ChatMemberKind::is_Creator` -> `is_owner` *
- `ChatMemberKind::is_kicked` -> `is_banned` *
- `ChatMemberStatus::Creator` -> `Owner`
- `ChatMemberStatus::Kicked` -> `Banned`
- `kick_chat_member` -> `ban_chat_member` *
- `get_chat_members_count` -> `get_chat_member_count` *

\* Old methods are still accessible, but deprecated


#### Added `impl Clone` for {`CacheMe`, `DefaultParseMode`, `Throttle`}

Previously said bot adaptors were lacking `Clone` implementation. 
To work around this issue it was proposed to wrap bot in `Arc`.
Now it's not required, so you can remove the `Arc`:

```diff
let bot = Bot::new(token).parse_mode(ParseMode::MarkdownV2);
-let bot = Arc::new(bot);
```


### teloxide

#### Mutable reference for dispatching

`Dispatcher::dispatch` and `Dispatcher::dispatch_with_listener` now require mutable (unique) reference to self.
If you've used variable to store `Dispatcher`, you need to make it mutable:

```diff
-let dp = Dispatcher::new();
+let mut dp = Dispatcher::new();
/* ... */
dp.dispatch();
```


#### Listener refactor

`UpdateListener` trait was refactored.
If you've used `polling`/`polling_default` provided by teloxide, no changes are required.
If, however, you've used or implemented `UpdateListener` directly or used a `Stream` as a listener, 
then you need to refactor your code too.

See also: [teloxide examples fixes](https://github.com/teloxide/teloxide/pull/385/files/8785b8263cb4caebf212e2a66a19f73e653eb060..c378d6ef4e524da96718beec6f989e8ac51d1531).


#### `polling_default`

`polling_default` is now async, but removes webhook.

Example fix:
```diff
-let listener = polling_default(bot);
+let listener = polling_default(bot).await;
```


### BC-021-32: media groups use a restricted item type

Use `InputMediaGroupItem` for photo, live photo, video, audio and document.
Animations remain supported in `send_animation`, but Telegram does not accept
them in `sendMediaGroup`.

```rust,ignore
// Before: a dynamic collection accepted all InputMedia variants.
bot.send_media_group(chat, media).await?;

// After: explicitly handle any unsupported album item before sending.
let album = media.into_iter()
    .map(InputMediaGroupItem::try_from)
    .collect::<Result<Vec<_>, InputMedia>>()?;
bot.send_media_group(chat, album).await?;
```

For a homogeneous collection, pass the concrete allowed type directly.
Conversions preserve existing JSON and RON representation. The restriction
is on item variants, not album size or audio/document mixing.

### BC-021-33: ephemeral media edits upload files

`Bot::edit_ephemeral_message_media` now returns
`MultipartRequest<EditEphemeralMessageMedia>`, so a new media file is sent
with its `attach://` reference. Calls with inferred types do not change.

```rust,ignore
// Before: explicit annotations used JsonRequest (no file part).
let request: JsonRequest<EditEphemeralMessageMedia> =
    bot.edit_ephemeral_message_media(chat, receiver, ephemeral_id, media);
// After: use MultipartRequest or let Rust infer the type.
let request: MultipartRequest<EditEphemeralMessageMedia> =
    bot.edit_ephemeral_message_media(chat, receiver, ephemeral_id, media);
```

### Inline-only reply markup (BC-021-34)

The `reply_markup` setters of `send_checklist`, `edit_message_checklist`,
`send_game`, `edit_message_live_location`, `stop_message_live_location`, and the
two inline live-location variants accept `InlineKeyboardMarkup`, matching
the [Bot API](https://core.telegram.org/bots/api#editmessagelivelocation).
Pass the keyboard directly rather than wrapping it in
`ReplyMarkup::InlineKeyboard`. Match explicitly if you previously held an
arbitrary `ReplyMarkup`; do not reinterpret a reply keyboard or keyboard
removal as an inline keyboard. The JSON for an inline keyboard is unchanged.
Methods such as `send_message` still accept the full `ReplyMarkup` union.

### Unknown message entities (BC-021-27)

`MessageEntityKind::Unknown` now carries metadata. Ordinary Serde archiving
keeps the original Bot API tag and its extension fields alongside the existing
UTF-16 range; typed `Bot` requests reject unknown entities during serialization
instead of replaying them. Keep the text, and omit or explicitly translate the
entity before sending.

Before (0.20-era match syntax):

```rust,ignore
match &entity.kind {
    MessageEntityKind::Unknown => archive_unrecognized_entity(),
    _ => {}
}
```

After:

```rust,ignore
match &entity.kind {
    MessageEntityKind::Unknown(kind) => archive_kind(kind.tag(), kind.extra()),
    _ => {}
}
```


### Game score: pass a non-negative `i32` (#361)

`SetGameScore` and `SetGameScoreInline` (including Requester and adaptor
methods) now take `i32`, matching the pinned server conversion. An old
`score: u64` argument no longer compiles; use
`let score = i32::try_from(old_score)?;` rather than an `as` cast.
`ChatId`, normal `Message` and inline `True` results are unchanged.
Negative values are rejected by typed request validation before network
I/O. The JSON for scores in `0..=i32::MAX` is unchanged; this does not
guarantee Telegram accepts a particular game, update, or score change.
