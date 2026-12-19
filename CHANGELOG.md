# Changelog
All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

- Reject duplicate Bot API error codes without treating retry or migration
  parameters as authorization to replay a request (#273).
- Native HTTP file streams now stop after yielding a response body error,
  instead of repeating the same timeout indefinitely.
- Rebind repeated Rich and Inline multipart attachments with unique names in
  each request while preserving file names and bytes (#397).

- **Package names:** this fork uses `telorite` and `telorite-*` for the
  planned crates.io distribution. The facade's canonical Rust import is
  `telorite`; Cargo aliases can retain existing `teloxide::` imports.
  See the [package transition](docs/releases/telorite-packaging.md).

### Added

- Add opt-in Axum webhook registration helpers with explicit `allowed_updates`.
  Existing registration helpers still preserve Telegram's prior subscription.

- [**BC**] Preserve the tag and extension fields when archiving unknown
  message entities; typed Bot requests reject them before transport (#662).
  See the migration guide for the new unknown-entity match arm.

- [**BC**] Preserve unfamiliar poll response tags in `ReportedPollType`.
  `SendPoll` still takes the closed `PollType`; see the migration guide
  for Rust and saved RON response changes (#657).
- Expose active usernames in private and channel `ChatFullInfo`, alongside supergroups.

- Add `Renderer::try_new` and `InvalidEntityRange` for checked UTF-16
  entity endpoints and zero text-mention IDs; existing valid rendering is unchanged.

- `DispatcherBuilder::try_worker_queue_size` and `PollingBuilder::validate` /
  `try_build` reject invalid configuration with typed errors instead of a panic.
  The existing setters and `build` retain their signatures and panic APIs.
- `OnError::on_error_dyn` accepts a shared erased error handler without changing
  the existing `OnError::on_error` signature.
- `Update::chat_id_with_business` exposes business user-chat IDs without changing
  default dispatcher distribution or dialogue keys.

- Re-export the new `teloxide-url` leaf crate as `teloxide::teloxide_url`
  (#215), the single authority for Telegram URL parsing, deep-link
  classification/builders and plain-text extraction. Facade time rendering
  (`tg://time`/`tg://emoji` destinations) delegates to it; rendered output
  is unchanged.


- The opt-in `command-cleanup` feature adds `cleanup_command_on_success`
  for terminal command handlers. It attempts to delete the original message
  only when the handler reports `CommandCompletion::Applied`, leaving
  command parsing, routing, and the handler's result unchanged.

- `AffiliateInfo` fields are public, so affiliate commissions and signed
  refund amounts are readable without reserializing the object.
- Decode the existing `InputMessageContent::Rich` variant without changing
  the decoding of the other content forms or adding public nested deserializers.

- `ChatAction::ChooseSticker` (teloxide-core) completes the documented
  `sendChatAction` action set.

- `BotMessagesExt::try_iter_star_transactions` reports pagination errors instead of treating them as the end of the stream (opt in with `star-transaction-stream`).

- Opt-in `atomic-dialogue-storage`: conditional insert without overwriting an
  existing dialogue, and explicit atomic initialization via
  `Dialogue::get_or_default_atomic`. Existing `Storage` implementations and
  dialogue handlers retain their existing behavior.

- Dialogue storage backends moved to the new `teloxide-storage` crate (0.1.0);
  `teloxide::dispatching::dialogue::*` paths and persisted formats are
  unchanged. The crate also adds Storage V2 contracts
  (`teloxide_storage::v2`: scoped keys, versioned CAS, leases/fencing) with
  InMem, SQLite and PostgreSQL implementations.

- The opt-in `typed-reply-filter` feature adds `Message::filter_reply_to_message_typed`.
  It keeps the update's own `Message` and injects the replied-to message as
  `ReplyToMessage`. The legacy `filter_reply_to_message` still injects the
  replied-to message as `Message`.

### Changed

- [**BC**] Normal and inline game scores use non-negative `i32`;
  migrate old `u64` scores with `i32::try_from` (#361).

- The opt-in Turso Storage V2 backend uses upstream `0.9.0-pre.10` from
  crates.io instead of the older SDK, without enabling FTS by default (#636).

- [**BC**] Preserve `has_protected_content` in private `ChatFullInfo` responses.
  Exhaustive `ChatFullInfoPrivate` literals now need this field; see the migration guide.

- [**BC**] `Bot::edit_ephemeral_message_media` returns a `MultipartRequest` so new files are uploaded with their media reference. Explicit request type annotations must be updated (BC-021-33).

- [**BC**] Checklist, game and live-location edits accept only `InlineKeyboardMarkup` where the Bot API requires it. Ordinary messages retain `ReplyMarkup` (BC-021-34).

- [**BC**] `SetGameScore.chat_id` now uses signed `ChatId` instead of `u32`, preserving negative and wide chat identifiers. Score and inline behavior are unchanged (BC-021-09, #690).

- [**BC**] `send_media_group` now takes `InputMediaGroupItem` rather than
  `InputMedia`, so animations cannot enter an album. Permitted media retain
  their wire representation. See BC-021-32 in `MIGRATION_GUIDE.md`.


- [**BC**] `EncryptedPassportElement` now dispatches on the wire `type`
  discriminator (13 element types) instead of untagged structural
  matching, and serialization emits `type`. The temporary-registration
  variant is renamed to `TemporaryRegistration`, `selfie` is now
  `Option<PassportFile>` on the four document elements, and unknown or
  missing tags are errors instead of becoming `personal_details`.
  `PassportElementErrorUnspecified`'s `type` now names a passport
  element via the new `PassportElementType` (aliased as
  `PassportElementErrorUnspecifiedType`) instead of an error source.
  See `MIGRATION_GUIDE.md` (BC-021-30, BC-021-31).

- [**BC**] Selected request dimensions and durations on `InputMediaVideo`,
  `InputMediaAnimation`, `InputMediaAudio`, `InputPaidMediaVideo` and
  `InputMediaVoiceNote` now use `u32` instead of `u16`. Convert typed
  `u16` values with `u32::from`. Existing absent fields stay absent;
  `InputPaidMediaVideo::duration` remains `Seconds`.

- [**BC**] Drafter rejects active timer settings whose deadlines cannot be
  represented, with `DraftConfigError::UnrepresentableDeadline`. Valid
  durations have no fixed 24-hour limit. Very large preview retry delays no
  longer cause overflow or an early retry, and refresh settings unused by
  non-expiring backends are not evaluated. Standalone scheduled requests
  with an unrepresentable timeout now return the existing timeout error
  without sending the request or consuming outbound quota.

- Drafter terminal retries that cannot happen before the operation deadline
  now report the existing deadline error and finish cleanup, even when the
  server delay cannot be represented.

- In-memory Outbox indexes ready requests and lease expiry, so claims no
  longer scan retained terminal records. Claim ordering remains unchanged.

- Outbound rejects unrepresentable rate-window durations without replacing
  the active limits. Huge RetryAfter deadlines no longer panic or release the
  penalty early; the timer rechecks without shortening the penalty.

- [**BC**] Outbox rejects unrepresentable lease and retry deadlines with
  typed errors instead of substituting an immediate deadline. Exhaustive
  matches must handle the new error variants; no 1 ms lease minimum is added.
- Guest query results receive the default parse mode at request construction
  without requiring the inner request to implement `Clone`; a subsequently
  replaced result is sent as configured by the caller.

- [**BC**] WebhookInfo retains future update tags as ReportedUpdate.
  Outgoing AllowedUpdate remains strict and Copy.

- [**BC**] `FileMeta.size` is now `Option<u64>`, not `u32`. Handle a missing
  size as `None` and wrap a supplied size in `Some`. Telegram's documented
  52-bit file sizes fit exactly; an explicit old `u32::MAX` stays a number.
- [**BC**] File paths preserve absence. Resolve a usable download path with
  File::download_path before invoking the transport.

- [**BC**] Widen all three UserRating values to signed 64-bit integers.
- [**BC**] ChatAdministratorRights requires story booleans and makes the
  channel direct-message right optional.
- [**BC**] StickerKind preserves Mask and CustomEmoji tags even when
  their variant-specific fields are absent.

- [**BC**] Serializing a negative suggested-post TON payout now fails, as
  decoding one already did. The amount field stays `Option<i64>`.

- [**BC**] StarAmount now compares and hashes by exact nanostars. An omitted
  fraction equals explicit zero as a collection key; wire fields are unchanged.

- [**BC**] Labeled price components now use signed 64-bit amounts. Discount
  components can be negative; invoice totals and tip rules are unchanged.
- [**BC**] Order details in pre-checkout and successful-payment objects now
  use an option; absent details are no longer serialized as an empty object.
- [**BC**] Remove unused generic parameters from the inline photo thumbnail
  and location accuracy setters; drop any explicit type argument.
- Outbound enqueue and settings updates share the same window applicability and weight checks.
- Text and rich Drafter backends share status-preview cleanup without changing their API or behavior.
- Outbound candidate-heap compaction ignores cancelled jobs without a candidate entry and resets its trigger on rebuild.
- Drafter terminal outcomes carry their failure disposition in the outcome type; behavior is unchanged.
- Outbound aging preserves the complete quantum and checks promotion wake-up arithmetic instead of truncating large durations.

- Redis dialogue deletion uses one typed `DEL` instead of wrapping it in
  a transaction; deleting a missing dialogue still returns `DialogueNotFound`.
- `TraceStorage` logs read and removal attempts when their futures are
  polled, not when created; unpolled futures emit no trace.

- Traverse multipart media files without allocating a temporary collection;
  the order and identity of attachment fields are unchanged.

- Bound the renderer's shared blockquote newline index to the last quote.
- Format DateTime tags without temporary timestamp strings.
- `PostgresStorage` dialogue lookup now borrows the pool instead of
  cloning its `Arc` per read (internal only, no behavior change).
- Refresh storage dependencies: `sqlx` 0.8 → 0.9 and `deadpool-redis` 0.22 → 0.23.
  Upstream removed the combined `runtime-tokio-native-tls` / `runtime-tokio-rustls`
  sqlx features; the `sqlite-storage-*` / `postgres-storage-*` teloxide features
  now forward `runtime-tokio` plus `tls-native-tls` / `tls-rustls`. Public
  teloxide feature names are unchanged.
- Raise MSRV from Rust 1.88 to 1.94, as required by sqlx 0.9.
- `DefaultParseMode` now visits each `InputChecklist` task independently.
  An explicit mode wins, and explicit entities (including an empty list)
  suppress the default. Poll question/description and guest-query results
  are unchanged in this slice (#390).

- `teloxide-core` no longer depends on `vecrem`. The legacy `vecrem` feature
  remains available as a no-op for downstream manifests, and `throttle` still
  enables the throttle adaptor without pulling in that dependency (#560).

- Documented timeout precedence: the HTTP client timeout governs the
  bundled transports; `Payload::timeout_hint` is advisory and currently
  not acted on (no behavior change) — see #404 inventory.

- Clarified Bot API 10.5 callback modes and added fixtures for callback
  field presence and documented Dice/BackgroundFill constraints.

- Added bounded dialogue-storage contract tests for InMem, SQLite, PostgreSQL and Redis (#378).

- `TELOXIDE_DIALOGUE_BEHAVIOUR=default` no longer blindly overwrites dialogue
  state after an error. SQLite attempts to recover unreadable state only while
  the observed row is unchanged. A generation table and triggers keep SQLite
  row versions current, including writes from older Teloxide processes (#188, #357).

- Added requester and adaptor wire contract tests for JSON and multipart (#381).

- Added schema-gate fixtures for legacy false negatives to guide the replacement checker (#250).

- The axum webhook handler no longer acknowledges updates it cannot decode:
  a malformed update with exactly one trustworthy `update_id` is delivered
  as `UpdateKind::Malformed` (mirroring polling quarantine), and bodies
  without one are answered `422` instead of `200`. Telegram may retry non-2xx
  responses. Acknowledgement means enqueueing in memory, not durable delivery.

- [**BC**] `teloxide-core` `SuggestedPostPaid::amount` is now `Option<i64>`
  instead of `Option<u32>` so nanotoncoin payments above `u32::MAX` decode;
  adjust struct literals and `u32` consumers.

- `BotCommands` macro expansion resolves the `teloxide` runtime crate at
  expansion time (via `proc-macro-crate`), so the derive works under a
  Cargo-renamed dependency and cannot be shadowed by a caller-local
  `teloxide` module.

- `DispatcherBuilder::worker_queue_size` now panics on 0 or a size above
  `tokio::sync::Semaphore::MAX_PERMITS` at configuration time, instead of
  inside `mpsc::channel` when the first worker spawns.

- `PollingBuilder::build` checks directly assigned `limit` values against
  the same 1–100 range as the setter, before starting the polling stream.

- [**BC**] `ChatAction` gains the `ChooseSticker` variant; exhaustive matches
  over it must handle the new case.
- [**BC**] `MediaLivePhoto` now preserves the legacy top-level `photo` field.
  Add `photo: None` to existing struct literals that do not provide it.
  `Message::photo()` and `filter_photo` now also match live-photo messages
  containing a static photo.
- [**BC**] `UpdateKind::Malformed` represents polling updates whose body is
  invalid but whose `update_id` is unique and valid; exhaustive matches on
  `UpdateKind` must handle this new quarantine variant.
- `StoredUpdate` provides a separate versioned persistence format for updates
  and quarantined payloads. The Telegram `Update` decoder does not accept that
  storage format; the default dispatcher logs and drops malformed polling
  updates without invoking the update handler, and requires no custom handler
  or WAL. Consumers needing retention should persist them before dispatch.
- [**BC**] `RequestError` now redacts `InvalidJson` response bodies from
  `Display`/`Debug` and omits the parser error from the standard source chain.
  Inspect the `source` and `raw` fields directly when diagnostics require them.
- [**BC**] Add opaque preservation for unknown message content and
  common-message extension fields in `teloxide-core`; see the core changelog
  and `MIGRATION_GUIDE.md`.

### Fixed

- SQLite Storage V2 checks lease expiry after acquiring SQLite's writer lock,
  preventing a queued renewal from reviving an expired lease.

- URL normalization rejects canonical spellings over its 4096-byte input
  budget. Telegram emoji links apply the same trimmed input limit before
  ignoring fragments.

- Storage V2 rejects provisional compare-and-swap versions outside the
  originating transaction until commit is confirmed. Read-only observations
  keep their existing behavior; re-observe after an uncertain commit.

- Multipart uploads report local file-open failures as `RequestError::Io` before
  dispatch. I/O failures after streaming starts keep their transport behavior (#778).

- SQLite, PostgreSQL and Turso Storage V2 no longer reuse lease fencing tokens
  after transaction rollback. Turso retains concurrent MVCC transactions. Stop old lease writers before upgrading; see the
  storage README for crash and restore caveats (#778).

- Apply the default parse mode to poll descriptions independently of
  explanations, without injecting a default into poll questions.
- In MarkdownV2 code spans and fenced blocks, escape only backticks and
  backslashes.

- Multipart attachment traversal skips server-stored file IDs and URLs before
  cloning or moving them. Public full file traversal still visits all files.
- [**BC**] A chat administrator's channel-only direct-message right now
  distinguishes omission from an explicit false.
- Add an explicit opt-in dispatcher key for sharing queue order across
  business-connection and ordinary chat updates; defaults are unchanged.

- MarkdownV2 entity rendering no longer inserts visible carriage returns
  for italics or underlines. Ambiguous adjacent delimiters use a separator
  that preserves visible text and the original entity ranges.
- Add an experimental, opt-in `rich-text-projection` feature for plain-text
  views of rich messages and quotes with UTF-8/UTF-16 spans and loss diagnostics.

- [**BC**] Convert `UserId` to `ChatId` and `Recipient` with `TryFrom`;
  out-of-range values no longer wrap onto unrelated chats or scheduler scopes.

- [**BC**] External replies without a recognized content field now decode.
  `ExternalReplyInfo::kind` is optional, and unrecognized top-level reply
  fields are preserved separately.

- Release admitted shutdown waiters if the dispatch future is cancelled,
  without reporting that the workers drained (#208).
- Outbound preserves same-priority FIFO when a promoted reservation head is parked again in the same pass.
- Outbound reservation rearming preserves the actual chat and class windows; parked candidates join the window that blocked them.
- A newly created Outbound lane does not inherit a retired lane's reservation owner exemption when its key is reused.
- Reject malformed, duplicated or conflicting reply-keyboard action fields instead of silently turning the button into plain text.
- Coalesce concurrent cold `getMe` calls per cache generation; an error or cancellation releases the slot without populating the cache.
- The in-process Drafter limiter rejects unrepresentable reservation intervals before reserving either budget and retains the full server retry delay instead of admitting work after a one-day fallback.
- Avoid the global in-memory dialogue lock while cloning snapshots; remove keys without leaving empty slots.
- Preserve nested relative Bot API file paths component by component.
- Keep absent private chat and optional regular sticker fields absent on re-serialization.
- Drain idle Dispatcher workers concurrently and cancel owned joins when cleanup is abandoned.
- Upload replacement stickers as multipart, including local files.
- Diagnose ambiguous or unreachable command names and ignored attributes at derive time. Configured parsers also run for unit variants.
- Preserve valid empty split fields while reporting zero arguments for failed whitespace-only input.
- Reject incomplete multipart map entries with typed errors and preserve completed parts on recoverable serializer errors.
- Match ordinary inline keyboard styles to the Bot API server, including ASCII case and the default style; leave Rich styles unchanged.
- Validate reply-keyboard `request_users.max_quantity` (1–10) before sending.
- Require the Bot API `date` field on every `MessageOrigin` variant; the explicit Unix epoch remains valid.
- Canonicalize absent optional fields in `ChatPrivate`, `ChatShared` and `SharedUser` by omitting them on output.
- Drop replaced or cleared Drafter previews outside the source mutex, preserving the rule that a closed source cannot reopen.
- Keep dispatcher workers registered across a cancelled queue send.
- Stop the optional Ctrl+C listener when its dispatcher is dropped.
- Wake every independently polled `StopFlag` clone when its token stops, without retaining dropped waiters.
- `TopicId` uses `i64` to cover the Bot API’s documented 52-bit direct-message topic IDs. Explicitly widen typed `i32` values at the constructor; see `MIGRATION_GUIDE.md`.
- [**BC**] Drafter backends that edit ordinary previews now reject business
  edit options and business or ephemeral preview send options at configuration
  time, including legacy ephemeral fields. To apply those send options only
  to a final message, set `final_send_options` on a status backend. Native
  draft options and final-send payloads are unchanged.
- Fix Outbound sequence rebasing when the candidate heap still contains stale entries.
- Reclaim idle per-chat per-class Outbound rate windows.
- Preserve bounded Outbound lane state until the last active permit completes.

- Keep Telegram API errors with unknown response parameters on both response paths.
- Release the throttle queue-full timestamp lock before invoking the callback factory.

- Do not panic on an overflowing renderer entity range or a zero mention ID.
- LLM time-marker recovery preserves UTF-8 boundaries and makes progress.

- The `chat_member_updates` and `middlewares_fallible` examples declare the
  `ctrlc_handler` feature they use, allowing minimal builds to skip them.
- Drafter segment rotation no longer reopens a stopped preview source.
  Stop wins over an in-flight segment rotation in both preview modes (#352).
- Redis dialogue reads release the pool connection before deserializing
  the fetched bytes, so a slow decoder no longer occupies a pool slot (#186).

- The Axum webhook listener buffers at most 256 accepted updates by default.
  A full queue returns HTTP 503 rather than acknowledging the update, so
  Telegram can retry. The new `*_with_queue_capacity` entry points override
  that limit without changing existing webhook options or signatures (#538).

- For `BotCommands` with `parse_with = "split"`, an empty argument input
  that fails to parse now reports `TooFewArguments { expected, found: 0, .. }`
  instead of a field-format error or counting an implicit empty token.
  Successful parses, literal whitespace, and explicit empty fields delimited
  by a separator are unchanged (#537).

- Rich-text frontend lexing uses bounded prefix checks for automatic URI
  detection and HTML extensions, without changing explicit link destinations.

- `Update::mentioned_users` for chat join requests now also includes the
  invite-link creator after the requesting user.

- `BotCommands` derives parse generic command enums without colliding with
  caller-selected generic parameter names.

- Local Bot API file downloads recognize IPv6 loopback (`[::1]`) as well as
  IPv4 loopback and `localhost`. Relative paths still use HTTP; streaming
  downloads are unchanged.
- `Message::mentioned_users` now includes `sender_business_bot`,
  `receiver_user` and `direct_messages_topic.user`, and
  `ChatFullInfo::mentioned_users` includes `guard_bot`.
- `Poll::mentioned_users` now includes poll option authors
  (`added_by_user`) and users from question, option-text and description
  entities, in field order; previously only explanation entities were
  traversed.
- Multipart serialization of unsupported custom payload shapes (tuple/map/unit
  field values, `None` values, non-string flattened map keys) now returns a
  typed serialization error instead of panicking.
- Multipart JSON parts now append each field/element directly into the
  single output buffer (no per-field intermediate JSON string) and JSON
  escape field keys instead of interpolating them raw.
- `teloxide-core` `KeyboardButtonPollType` now decodes an omitted `type`
  discriminator and unrecognized type strings as `Any`, matching the Bot API
  server; existing variants and wire output are unchanged.
- `teloxide-core` now serializes the required `date: 0` discriminator for
  inaccessible messages, so `MaybeInaccessibleMessage` round-trips.
- `teloxide-core` `UntilDate` rejects unsigned timestamps above `i64::MAX`
  instead of wrapping them into a negative date.
- `teloxide-core` `Rgb` rejects wire values above `0xFFFFFF` instead of
  silently discarding the high byte; `Rgb::from_u32` keeps its truncating
  contract and `Argb` is unchanged.
- `teloxide-core` special-account predicates (`User::is_anonymous`,
  `User::is_channel`, `User::is_telegram`) no longer panic in debug builds when
  the account profile differs from the historical values.
- `teloxide-core` `WebhookInfo` now keeps the required `url` field when
  serializing a bot without a webhook, emitting the documented empty string.
- `ChatMemberUpdated::mentioned_users` (and `Update::mentioned_users` for
  both member-update variants) now includes the invite-link creator.
- `teloxide-core` `Percentage` deserialization now rejects values outside the
  documented `0..=100` range.
- Escape literal text in HTML and MarkdownV2 even when `Renderer` has no
  renderable entities. Do not pre-escape text passed to `Renderer`.
- Command help no longer panics when the `get_me` response omits the bot username.
- `Renderer` equality now compares formatting kinds and payloads, including link URLs,
  mention IDs, code languages, custom emoji IDs, and date-time values and formats.
  HTML and Markdown rendering are unchanged.
- Star transaction streams advance by the actual page length and finish at the first empty page.


- `dialogue::enter` now uses one default value for both storage and the handler
  when initializing a missing dialogue or applying the configured default
  recovery. Direct `Dialogue::get_or_default` calls keep the released
  `D: Default` bound and legacy behavior; with a nondeterministic `Default`,
  the value returned by that method can differ from the value stored.
- Render nested message entities in containment order when they share a boundary.
- Command parsing no longer panics when a literal custom prefix contains
  whitespace. The plain helper rejects empty command names; both it and
  derived `BotCommands` reject empty or repeated `@` bot suffixes instead of
  accepting a truncated address. `WrongBotName` includes the full invalid
  suffix. The derive still splits arguments using its configured
  `command_separator`; prefixes that overlap that separator are unchanged.

- Decode `Update::id` through a typed `UpdateId` instead of a JSON value, so
  marker-shaped objects such as
  `{"$serde_json::private::Number":"42"}` are rejected with and without
  `serde_json/arbitrary_precision`. An already-normalized
  `serde_json::Value` still cannot recover the original marker shape; see
  `docs/serde-json-limitations.md`.
- Use the documented empty bold delimiter when composing MarkdownV2 italic and
  underline helpers instead of adding an escaped visible `r`.
- Restore polling HTTP response compatibility: success responses ignore
  error-only `description` and `parameters` fields, while error responses
  still validate them.
- Render custom emoji in MarkdownV2 with image syntax, not ordinary links.

## 0.21.0-rc.2 - 2026-11-23

### Added

- Native applications can explicitly stream an already opened local file using
  `teloxide::net::stream_local_file`. The existing Bot download stream keeps HTTP
  streaming and its `reqwest::Error` contract. The helper doesn't resolve or open
  paths from Bot API responses.

- Support Telegram Bot API 10.5: `set_my_settings`, `BotFullInfo`, owner-invited `WriteAccessAllowed` events and expandable rich quotes containing blocks. See `docs/bot-api-10.5/README.md` for the official-source audit.
- Forward `set_my_settings` through all request adaptors and classify it in the outbound scheduler.

### Changed

- [**BC**] `get_me` now returns `BotFullInfo`; bot configuration flags move from `User` to `BotFullInfo`. `Me` remains a compatibility alias.
- [**BC**] Expandable rich-quote input and output models replace `text` with `blocks`.

## 0.21.0-rc.1 - 2026-11-09

### Added

- Isolate widget edit retry-after penalties using resource identities; bind message-addressed shared edits with `.shared_widget(id)` and demonstrate queued answer cancellation by deadline.
- Support the Telegram Bot API 10.4 delta: HTML widgets, widget queries and edits, TON wallets, rich quotes, share themes, gift methods, verification formatting and service/entity types. See `docs/bot-api-10.4/README.md` for the official-source audit and sandbox check.
- Route widget updates through dispatcher filters and update subscription hints; forward new methods through all request adaptors.

### Changed

- [**BC**] The 14 ephemeral-capable send methods/payload constructors now take the chat target through an optional `.chat_id(...)` setter; callback-only replies can omit it. See `MIGRATION_GUIDE.md`.
- [**BC**] Add public fields/enum variants for Bot API 10.4. Preserve `StoryAreaPosition` as an alias for `AreaPosition` and preserve `ReplyParameters` equality/hash traits.

## 0.20.0 - 2026-08-24

### Added

- Support for Telegram Bot API 10.3: rich-message buttons, documents, expandable quote blocks and compact tables; ephemeral message parameters and rich ephemeral editing; native Stop-button draft parameters; disabled inline buttons; force-reply markup flags; stopped-generation updates; and community-joined service messages.
- Add integration coverage for 10.3 serialization, update routing and nested rich-document multipart uploads.
- Enrich `Drafter` with a cloneable `DrafterHandle` for correlating and stopping native draft generations, configurable Telegram native-text/rich backends, and ergonomic Stop-button options.
- Add backward-compatible builders for native button styles, custom button emojis, disabled rich buttons, rich-button alignment and legacy ephemeral send options.
- Add `TelegramDrafterPolicy::try_mode_for` for checked native-draft target selection and reject `NativeOnly` for non-private chats.
- Add structured `DrafterObserver::record_error` diagnostics with retry/delivery classification while keeping raw request errors and preview payloads out of observers.
- Add the bounded `OutboundOrderedStartLane` scheduler mode and document its FIFO admission/completion contract.

### Changed

- Ordinary status-preview backends now strip ephemeral send parameters before using regular message edits; ephemeral messages must be updated through the dedicated `edit_ephemeral_message_*` methods.

### Fixed

- Rich-document draft validation now reports exact nested paths for direct document and thumbnail uploads.
- Validate rich-message button actions, styles, callback-data byte limits, button counts and alignment before dispatch.
- Keep rich document media multipart-aware, allow rich-only ephemeral text edits, and accept numeric or string draft IDs in stopped-generation updates.
- Clear native drafter generations on every terminal worker path so stopped handles cannot match stale updates.
- Validate rich-text button objects recursively, restrict button labels to the Bot API's supported forms, reject URL-backed rich draft media, and enforce inline-button styles and rich-media link identifiers before dispatch.

## 0.19.0 - 2026-08-14

### Added

- Deterministic outbound scheduling through `OutboundQueue` and the `Outbound` requester adaptor, with global, per-chat and class-aware rolling windows, priority aging, bounded admission and explicit completion-aware permits.
- Explicit `Serial` and `OrderedStart` ordering lanes, latest-wins replacement, correlation-aware lifecycle observers and scheduler snapshots.
- Application-defined durable outbox runtime with bounded batches, fenced leases, heartbeat renewal, delivery-attempt accounting, bounded retries and graceful shutdown.

### Changed

- The public `Throttle` adaptor is backed by the outbound scheduler while preserving the historical throttled-method compatibility contract.
- The fork release line advances to `teloxide` 0.19 and `teloxide-core` 0.15; the minimum supported Rust version is 1.85.

### Fixed

- Completion, lease-fencing and observer lifecycle races found during the scheduler review, including slow in-flight store mutations and panic-isolated observer callbacks.

## 0.18.0 - 2026-08-05

### Added

- Optional `drafter` feature for asynchronous latest-wins preview/final delivery, shared rate limiting, segment lifecycle, cleanup policies and delivery certainty
- Optional `rich-text` feature with one semantic Rich Text pipeline and explicit HTML, Developer Markdown, LLM Markdown and Standard Markdown frontends
- Shared Rich Text bindings and render context for localized time, trusted link aliases and bound custom emoji, with common Telegram/fallback rendering
- Parsed Rich Text APIs expose aliases, literal destinations and bare URL spans so applications can enforce URL provenance before delivery
- `DispatcherBuilder::worker_error_handler` to handle abnormal worker infrastructure events observed during dispatch: contained handler panics, worker task deaths and undeliverable updates
- Completion-aware Drafter request scheduling, including per-request permits for Telegram cleanup and the explicit `NoRequest` completion for proven local no-op paths
- `ParticipantIdInvalid` and `ChatAdminRequired` variants to `ApiError` ([#1349](https://github.com/teloxide/teloxide/issues/1349))
- Support for TBA 10.0
  - Add request methods introduced in TBA 9.3 through 10.0, including live photos, message drafts, guest queries, managed bots, prepared keyboard buttons, chat gifts, profile photos, story reposting and reaction deletion
  - Add `filter_guest_message` and `filter_managed_bot` update filters to the `UpdateFilterExt` trait
  - Add live photo, managed bot, gift background, poll media, poll option change, profile audio and video quality types
  - Add TBA 9.3 through 10.0 fields to public API types [**BC**]
- Support for TBA 9.2 ([#1403](https://github.com/teloxide/teloxide/pull/1403))
  - Add `filter_suggested_post_approved`, `filter_suggested_post_approval_failed`, `filter_suggested_post_declined`, `filter_suggested_post_paid`, `filter_suggested_post_refunded` filters to the `MessageFilterExt` trait
  - `ChatFullInfoPublicKind::Supergroup` is now of type `Box<ChatFullInfoPublicSupergroup>` instead of `ChatFullInfoPublicSupergroup` [**BC**]

### Fixed

- Bound LLM time-marker scanning to local syntax and skip URI/code/link destinations without treating ordinary ISO dates as malformed markers
- Keep raw-text URL scanning limited to explicit URI schemes, leaving ordinary dotted text such as versions and filenames unchanged
- Reject semantic time, custom-emoji and nested-link nodes inside link labels that Telegram cannot represent safely
- Preserve absolute source spans for nested frontend errors and escape readable fallback text for the selected frontend
- Keep final delivery classification conservative for segment commits and clean temporary previews after confirmed final rejection
- Make sure `postgres-storage-rustls` feature actually enables rustls-based postgres storage ([#1400](https://github.com/teloxide/teloxide/pull/1400))
- Escape `@` mentions in `markdown::user_mention_or_link` ([#1411](https://github.com/teloxide/teloxide/pull/1411))
- Add local TBA file downloading support in `crate::net::download` ([#1173](https://github.com/teloxide/teloxide/pull/1173))
- Contain panics inside dispatcher workers and user-supplied dispatcher callbacks (handlers, the worker error policy, the update listener error handler and the distribution function) so that queued updates are not lost, respawn dead workers and retry the dispatch once, and report abnormal worker events through `DispatcherBuilder::worker_error_handler` instead of panicking
- Keep a confirmed Drafter final/segment delivery successful when best-effort cleanup admission reaches its separate deadline; expose cleanup failures through observability instead of converting them into delivery retries

- Added schema and rust types checking ([#1396](https://github.com/teloxide/teloxide/pull/1396)) [**BC**]
  - `delete_chat_photo` method now returns `True`, not `String`
  - `upload_sticker_file` method now returns `File` instead of `FileMeta`
  - `photo_size`, `photo_width` and `photo_height` parameters of `create_invoice_link` method now are of type `u32`, not `String`
  - `get_game_high_scores` method now returns `Vec<GameHighScore>`, not `True`
  - `BusinessMessagesDeleted` struct now has correct deserialization of `message_ids` field
  - `accent_color_id` field of `ChatFullInfo` struct now is of type `u8`, not `Option<u8>`
  - `EncryptedPassportElement` and `EncryptedPassportElementKind` structs now deserialize correctly
  - `photo` field of `PaidMediaPhoto` struct now is of type `Vec<PhotoSize>`, not `PhotoSize`
  - `premium_animation` field of `StickerKind::Regular` enum variant is now of type `Option<File>`, not `Option<FileMeta>`
  - `users` field of `VideoChatParticipantsInvited` struct now is of type `Vec<User>`, not `Option<Vec<User>>`

- Don't ignore argument separator in CommandEnum and both separators in Command ([#1462](https://github.com/teloxide/teloxide/pull/1462))
  - Now it's possible to specify `separator` in each command variant
  - Usage of `command_separator` in a command variant now leads to a compile time error instead of silent ignoring
  - Now usage of `separator` without `parse_with = "split"` both in the command enum and in the command variant gives a compile time error

### Changed

- `time-rendering` remains a feature-level compatibility alias for `rich-text`; the former time-only formatter constructors and methods were replaced by the shared semantic API
- Applications using the fork-specific layers should pin the full teloxide commit and refresh `Cargo.lock` before publishing
- Some dependencies were bumped: `derive_more` to `2.0.1`, `deadpool-redis` to `0.22.0` ([#1408](https://github.com/teloxide/teloxide/pull/1408))

## 0.17.0 - 2025-07-11

### Added

- Support for TBA 8.1 ([#1377](https://github.com/teloxide/teloxide/pull/1377))

- Support for TBA 8.3 ([#1383](https://github.com/teloxide/teloxide/pull/1383))

- Support for TBA 9.0 ([#1385](pr1385) + [#1387](pr1387))
  - Add `filter_paid_message_price_changed`, `filter_gift_info` and `filter_unique_gift_info` filters

- Support for TBA 9.1 ([#1388](https://github.com/teloxide/teloxide/pull/1388))
  - Add `filter_checklist`, `checklist_tasks_done`, `checklist_tasks_added`, and `direct_message_price_changed` filters to the `MessageFilterExt` trait

### Changed

- Support for TBA 8.2 ([#1381](https://github.com/teloxide/teloxide/pull/1381))
  - Removed `hide_url` field from `InlineQueryResultArticle` struct [**BC**]

- Support for TBA 8.3 ([#1383](https://github.com/teloxide/teloxide/pull/1383))
  - `PaidMedia::Video` is now wrapped in a `Box` [**BC**]
  - `InputPaidMedia::Video` is now wrapped in a `Box` [**BC**]

- Support for TBA 9.0 ([#1385](pr1385) + [#1387](pr1387))
  - `TransactionPartnerUser` was reworked to have a `kind` field with `gift_purchase`, `invoice_payment`, `paid_media_payment`, `premium_purchase` getters [**BC**]
  - `can_send_gift` field in `ChatFullInfo` struct was replaced by `accepted_gift_types` [**BC**]
  - `can_reply` field in `BusinessConnection` struct was replaced by `rights` [**BC**]

### Fixed

- Fixed `create_forum_topic` to not require `icon_color` and `icon_custom_emoji_id` ([#1382](https://github.com/teloxide/teloxide/pull/1382)) [**BC**]
- Fixed `send_gift` and `send_gift_chat` with `ParseMode` adaptor ([#1385](pr1385))

[pr1385]: https://github.com/teloxide/teloxide/pull/1385
[pr1387]: https://github.com/teloxide/teloxide/pull/1387

## 0.16.0 - 2025-06-19

### Added

- `dptree` type checking and dead code checking [**BC**].

- New id types ([#1153](https://github.com/teloxide/teloxide/pull/1153)) [**BC**]
  - Add `PollId` struct
  - Add `CallbackQueryId` struct
  - Add `FileId` and `FileUniqueId` structs
  - Add `PreCheckoutQueryId` struct
  - Add `ShippingQueryId` struct
  - Add `InlineQueryId` struct
  - Add `BoostId` struct
  - Add `CustomEmojiId` struct
  - Add `MediaGroupId` struct
  - Add `EffectId` struct

- Support for TBA 7.6 ([#1356](https://github.com/teloxide/teloxide/pull/1356))
  - Add `filter_paid_media` to `MessageFilterExt` trait

- Support for TBA 7.7 ([#1357](https://github.com/teloxide/teloxide/pull/1357)) [**BC**]

- Support for TBA 7.10 ([#1366](https://github.com/teloxide/teloxide/pull/1366))
  - Add `filter_purchased_paid_media` filter

- Support for TBA 7.11 ([#1367](https://github.com/teloxide/teloxide/pull/1367))

- Support for TBA 8.0 ([#1369](pr1369))

[pr1369]: https://github.com/teloxide/teloxide/pull/1369

### Changed

- New id types ([#1153](https://github.com/teloxide/teloxide/pull/1153)) [**BC**]
  - Changed `id` field to `PollId` in `PollAnswer` and in `Poll`
  - Changed `id` field to `CallbackQueryId` in `CallbackQuery` and in `answer_callback_query` method
  - Changed `id` field to `FileId` in `File`, `InputFile::file_id` method and in `get_file` method
  - Changed `unique_id` field to `FileUniqueId` in `File`
  - Changed `small_file_id` and `big_file_id` to `FileId` in `ChatPhoto`
  - Changed `small_file_unique_id` and `big_file_unique_id` to `FileUniqueId` in `ChatPhoto`
  - Changed `inline_query_result_cached_...` structs to use `FileId`
  - Changed `id` field to `PreCheckoutQueryId` in `PreCheckoutQuery` and in `answer_pre_checkout_query` method
  - Changed `id` field to `ShippingQueryId` in `ShippingQuery` and in `answer_shipping_query` method
  - Changed `id` field to `InlineQueryId` in `InlineQuery` and in `answer_inline_query` method
  - Changed `boost_id` field to `BoostId` in `ChatBoost` and in `ChatBoostRemoved`
  - Changed `background_custom_emoji_id`, `profile_background_custom_emoji_id`, `emoji_status_custom_emoji_id` fields to `Option<CustomEmojiId>` in `ChatFullInfo`
  - Changed `icon_custom_emoji_id` field to `Option<CustomEmojiId>` in `ForumTopic`, `ForumTopicEdited` and in `ForumTopicCreated`
  - Changed `icon_custom_emoji_id` field to `CustomEmojiId` in `create_forum_topic` and `edit_forum_topic` methods
  - Changed `custom_emoji_ids` field to `Vec<CustomEmojiId>` in `get_custom_emoji_stickers` method
  - Changed `custom_emoji_id` field to `CustomEmojiId` in `set_custom_emoji_sticker_set_thumbnail` method
  - Changed `custom_emoji_id` field and/or return type to `CustomEmojiId` in `MessageEntityKind::CustomEmoji` and `MessageEntity::custom_emoji` method, `ReactionType::CustomEmoji` and `ReactionType::custom_emoji_id` method, `StickerKind::CustomEmojiId` and `StickerKind::custom_emoji_id` method
  - Changed `media_group_id` field to `MediaGroupId` in `MediaAudio`, `MediaVideo`, `MediaPhoto` and `MediaDocument`
  - Changed return type of `Message::media_group_id` to `Option<&MediaGroupId>`
  - Changed `message_effect_id` field to `EffectId` in `send_animation`, `send_audio`, `send_contact`, `send_dice`, `send_document`, `send_game`, `send_invoice`, `send_location`, `send_media_group`, `send_message`, `send_photo`, `send_sticker`, `send_venue`, `send_video`, `send_video_note` and `send_voice` methods
  - Changed `message_effect_id` field to `EffectId` in `MessageCommon`
  - Changed return type of `MessageCommon::effect_id` method to `Option<&EffectId>`

- MSRV (Minimal Supported Rust Version) was bumped from `1.80` to `1.82` ([#1358](https://github.com/teloxide/teloxide/pull/1358))

- Support for TBA 7.9 ([#1361](https://github.com/teloxide/teloxide/pull/1361))
    - Fixed return type of `revoke_chat_invite_link` and `editChatInviteLink` from `String` to `ChatInviteLink` [**BC**]

## 0.15.0 - 2025-04-04

### Added

- Add two examples to demonstrate how to execute functions _before_ and _after_ some endpoint:
  - [`examples/middlewares.rs`]
  - [`examples/middlewares_fallible.rs`]

[`examples/middlewares.rs`]: crates/teloxide/examples/middlewares.rs
[`examples/middlewares_fallible.rs`]: crates/teloxide/examples/middlewares_fallible.rs

### Changed

- Implement `Clone` for `teloxide::RequestError`
  - `RequestError::Network` now accepts `Arc<reqwest::Error>` [**BC**]
  - `RequestError::InvalidJson` now accepts `source: Arc<serde_json::Error>` [**BC**]
  - `RequestError::Io` now accepts `Arc<io::Error>` [**BC**]
- Implement `Clone` for `teloxide::DownloadError`
  - `DownloadError::Network` now accepts `Arc<reqwest::Error>` [**BC**]
  - `DownloadError::Io` now accepts `Arc<std::io::Error>` [**BC**]
- If `TELOXIDE_DIALOGUE_BEHAVIOUR` environment variable is set to `default`, `.enter_dialogue` will never error, instead setting the dialogue to default ([PR 1187](https://github.com/teloxide/teloxide/pull/1187))
- `D` (state) now has to implement `Clone` for `HandlerExt::enter_dialogue` and `dialogue::enter` [**BC**]

### Deprecated

- `DispatcherBuilder::stack_size` because it is now a no-op (see [PR 1320](https://github.com/teloxide/teloxide/pull/1320) for more details).

### Fixed

- Thread being locked because of thread spawining in dispatcher ([issue 1236](https://github.com/teloxide/teloxide/issues/1236))

## 0.14.1 - 2025-03-30

### Fixed

- Fixed docs build ([PR 1311](https://github.com/teloxide/teloxide/pull/1311))

## 0.14.0 - 2025-03-29

### Added

- `filter_boost_added` and `filter_reply_to_story` filters to the `MessageFilterExt` trait ([PR 1131](https://github.com/teloxide/teloxide/pull/1131))
- `filter_mention_command` filter to the `HandlerExt` trait ([issue 494](https://github.com/teloxide/teloxide/issues/494))
- `filter_business_connection`, `filter_business_message`, `filter_edited_business_message`, and `filter_deleted_business_messages` filters to the `UpdateFilterExt` trait ([PR 1146](https://github.com/teloxide/teloxide/pull/1146))
- Syntax sugar for making requests ([issue 1143](https://github.com/teloxide/teloxide/issues/1143)):
  - `bot.forward`, `bot.edit_live_location`, `bot.stop_live_location`, `bot.set_reaction`, `bot.pin`, `bot.unpin`, `bot.edit_text`, `bot.edit_caption`, `bot.edit_media`, `bot.edit_reply_markup`, `bot.stop_poll_message`, `bot.delete` and `bot.copy` methods to the new `crate::sugar::bot::BotMessagesExt` trait
  - `req.reply_to` method to the new `crate::sugar::request::RequestReplyExt` trait
  - `req.disable_link_preview` method to the new `crate::sugar::request::RequestLinkPreviewExt` trait
- `stack_size` setter to `DispatcherBuilder` ([PR 1185](https://github.com/teloxide/teloxide/pull/1185))
- `utils::render` module to render HTML/Markdown-formatted output ([PR 1152](https://github.com/teloxide/teloxide/pull/1152))
- `Bot::from_env` now can read and use `TELOXIDE_API_URL` environmental variable ([PR 1197](https://github.com/teloxide/teloxide/pull/1197))
- Improved developer experience: ([PR 1255](https://github.com/teloxide/teloxide/pull/1255))
  - Added devcontainer support. It was tested with VS Codium on Fedora/Podman and Ubuntu/Docker, but should work for any platform that supports devcontainers
  - Added Justfile for common tasks. E.g. run `just ci` for a full check, similar to what we do in CI (do it before sending PR!)
- `tracing` feature, that enables trait `UpdateHandlerExt` that instruments `UpdateHandler` with a custom `tracing::Span` ([PR 877](https://github.com/teloxide/teloxide/pull/877))
- Support for TBA 7.3 ([PR 1159](https://github.com/teloxide/teloxide/pull/1159))
  - Add `filter_chat_background_set` to `MessageFilterExt` trait
- Support for TBA 7.4 ([PR 1280](https://github.com/teloxide/teloxide/pull/1280))
- Support for TBA 7.5 ([PR 1281](https://github.com/teloxide/teloxide/pull/1281))

### Changed

- Environment bumps: ([PR 1147](https://github.com/teloxide/teloxide/pull/1147), [PR 1225](https://github.com/teloxide/teloxide/pull/1225))
  - MSRV (Minimal Supported Rust Version) was bumped from `1.70.0` to `1.80.0`
  - Some dependencies was bumped: `axum` to `0.8.0`, `sqlx` to `0.8.1`, `tower` to `0.5.0`, `reqwest` to `0.12.7`, `tower-http` to `0.6.2`, `derive_more` to `1.0.0`, `serde_with` to `3.12.0`, `aquamarine` to `0.6.0`, `deadpool-redis` to `0.20.0`, `thiserror` to `2.0.11`, `syn` to `2.0.96`, `bitflags` to `2`
  - `tokio` version was explicitly specified as `1.39`
- Added new `Send` and `Sync` trait bounds to the `UListener` and `Eh` generic parameters of `try_dispatch_with_listener` and `dispatch_with_listener` ([PR 1185](https://github.com/teloxide/teloxide/pull/1185)) [**BC**]
- Renamed `Limits::messages_per_min_channel` to `messages_per_min_channel_or_supergroup` to reflect its actual behavior ([PR 1214](https://github.com/teloxide/teloxide/pull/1214))
- Added derive `Clone`, `Debug`, `PartialEq`, `Eq`, `Hash` to `ChatPermissions` ([PR 1242](https://github.com/teloxide/teloxide/pull/1242))
- Added derive `Clone`, `Debug` to `Settings` ([PR 1242](https://github.com/teloxide/teloxide/pull/1242))
- The `Throttle` adaptor now also throttles `forward_messages` and `copy_messages` like their non-batch counterparts, as well as `send_game` ([PR 1229](https://github.com/teloxide/teloxide/pull/1229))
- Also parse commands from text captions ([PR 1285](https://github.com/teloxide/teloxide/pull/1285))

### Fixed

- Now Vec<MessageId> in requests serializes into [number] instead of [ {message_id: number} ], `forward_messages`, `copy_messages` and `delete_messages` now work properly
- Now `InlineQueryResultsButton` serializes properly ([issue 1181](https://github.com/teloxide/teloxide/issues/1181))
- Now `ThreadId` is able to serialize in multipart requests ([PR 1179](https://github.com/teloxide/teloxide/pull/1179))
- Now stack does not overflow on dispatch ([issue 1154](https://github.com/teloxide/teloxide/issues/1154))
- Implement `RequestReplyExt` and `RequestLinkPreviewExt` on setters from `teloxide_core::payloads` so syntax sugar can work on bot adaptors too ([PR 1270](https://github.com/teloxide/teloxide/pull/1270))
- Now blockquote handling in the render module works correctly ([PR 1267](https://github.com/teloxide/teloxide/pull/1267))
- Now blockquote generation in the `utils::markdown` module works correctly ([PR 1273](https://github.com/teloxide/teloxide/pull/1273))
- Fixed calculation of per-second limits in the `Throttle` adaptor ([PR 1212](https://github.com/teloxide/teloxide/pull/1212))
- Parsing of `get_chat` responses for channels with paid reactions ([PR 1284](https://github.com/teloxide/teloxide/pull/1284))
- Fix the issue where requests will not consider API URL subpath ([PR 1295](https://github.com/teloxide/teloxide/pull/1295))

## 0.13.0 - 2024-08-16

### Added

- Documentation regarding the way captions work for the official clients on `SendMediaGroup` ([PR 992](https://github.com/teloxide/teloxide/pull/992))
- Add `MessageToCopyNotFound` error to `teloxide::errors::ApiError` ([PR 917](https://github.com/teloxide/teloxide/pull/917))
- `Dispatcher::try_dispatch_with_listener` ([PR 913](https://github.com/teloxide/teloxide/pull/913))
- Missing Message::filter_* functions ([PR 982](https://github.com/teloxide/teloxide/pull/982)):
  - `filter_game`
  - `filter_venue`
  - `filter_video`
  - `filter_video_note`
  - `filter_voice`
  - `filter_migration`
  - `filter_migration_from`
  - `filter_migration_to`
  - `filter_new_chat_title`
  - `filter_new_chat_photo`
  - `filter_delete_chat_photo`
  - `filter_group_chat_created`
  - `filter_supergroup_chat_created`
  - `filter_channel_chat_created`
  - `filter_message_auto_delete_timer_changed`
  - `filter_invoice`
  - `filter_successful_payment`
  - `filter_connected_website`
  - `filter_write_access_allowed`
  - `filter_passport_data`
  - `filter_proximity_alert_triggered`
  - `filter_forum_topic_created`
  - `filter_forum_topic_edited`
  - `filter_forum_topic_closed`
  - `filter_forum_topic_reopened`
  - `filter_general_forum_topic_hidden`
  - `filter_general_forum_topic_unhidden`
  - `filter_video_chat_scheduled`
  - `filter_video_chat_started`
  - `filter_video_chat_ended`
  - `filter_video_chat_participants_invited`
  - `filter_web_app_data`
- Implement `PostgresStorage`, a persistent dialogue storage based on [PostgreSQL](https://www.postgresql.org/)([PR 996](https://github.com/teloxide/teloxide/pull/996))
- Implement `GetChatId` for `teloxide_core::types::{Chat, ChatJoinRequest, ChatMemberUpdated}`
- Use [deadpool-redis](https://crates.io/crates/deadpool-redis) for Redis connection pooling ([PR 1081](https://github.com/teloxide/teloxide/pull/1081))
- Add `MessageExt::filter_story` method for the corresponding `MediaKind::Story` variant ([PR 1087](https://github.com/teloxide/teloxide/pull/1087))
- Add `update_listeners::webhooks::Options::path`, an option to make the webhook server listen on a different path, which can be useful behind a reverse proxy
- Add `filter_giveaway`, `filter_giveaway_completed`, `filter_giveaway_created` and `filter_giveaway_winners` filters to `MessageFilterExt` trait ([PR 1101](https://github.com/teloxide/teloxide/pull/1101))

### Fixed

- Use `UserId` instead of `i64` for `user_id` in `html::user_mention` and `markdown::user_mention` ([PR 896](https://github.com/teloxide/teloxide/pull/896))
- Greatly improved the speed of graceful shutdown (`^C`) ([PR 938](https://github.com/teloxide/teloxide/pull/938))
- Fix typos in documentation ([PR 953](https://github.com/teloxide/teloxide/pull/953))
- Use `Seconds` instead of `String` in `InlineQueryResultAudio` for `audio_duration` ([PR 994](https://github.com/teloxide/teloxide/pull/994))
- High CPU usage on network errors ([PR 1002](https://github.com/teloxide/teloxide/pull/1002), [Issue 780](https://github.com/teloxide/teloxide/issues/780))
- Fix app build errors when using items gated behind sqlite-storage with the feature sqlite-storage-rustls ([PR 1018](https://github.com/teloxide/teloxide/pull/1018))
- Fix typo in `ApiError::ToMuchMessages` variant (rename it to `TooMuchMessages`) ([PR 1046](https://github.com/teloxide/teloxide/pull/1046))
- Fix `ChatPermission` behavior to accurately reflect Telegram's functionality ([PR 1068](https://github.com/teloxide/teloxide/pull/1068))

### Changed

- MSRV (Minimal Supported Rust Version) was bumped from `1.64.0` to `1.68.0` ([PR 950][https://github.com/teloxide/teloxide/pull/950])
- Sqlx version was bumped from `0.6` to `0.7.3`([PR 995](https://github.com/teloxide/teloxide/pull/995))
- Feature `sqlite-storage` was renamed to `sqlite-storage-nativetls`([PR 995](https://github.com/teloxide/teloxide/pull/995))
- MSRV (Minimal Supported Rust Version) was bumped from `1.68.0` to `1.70.0` ([PR 996][https://github.com/teloxide/teloxide/pull/996])
- `axum` was bumped to `0.7`, along with related libraries used for webhooks ([PR 1093][https://github.com/teloxide/teloxide/pull/1093])
- `Polling`'s exponential backoff now results in 64 seconds maximum delay instead of 17 minutes ([PR 1113][https://github.com/teloxide/teloxide/pull/1113])
- `filter_forward_from` was renamed to `filter_forward_origin` and now returns `MessageOrigin` instead of `ForwardFrom` ([PR 1101](https://github.com/teloxide/teloxide/pull/1101))

### Removed

- `UpdateListener::timeout_hint` and related APIs ([PR 938](https://github.com/teloxide/teloxide/pull/938))

## 0.12.2 - 2023-02-15

### Fixed

- `docs.rs` documentation build

## 0.12.1 - 2023-02-15

### Fixed

- Allow `ChatJoinRequest` updates
- Some example links in documentation

### Added

- `Update::filter_chat_join_request`
- `sqlite-storage-rustls` feature, that allows using sqlite storage without `native-tls`

### Changed

- Updated `teloxide-core` to v0.9.1; see its [changelog](https://github.com/teloxide/teloxide/blob/master/crates/teloxide-core/CHANGELOG.md#091---2023-02-15) for more

## 0.12.0 - 2023-01-17

### Changed

- Updated `teloxide-macros` to v0.7.1; see its [changelog](crates/teloxide-macros/CHANGELOG.md#071---2023-01-17) for more
- Updated `teloxide-core` to v0.9.0; see its [changelog](crates/teloxide-core/CHANGELOG.md#090---2023-01-17) for more
- Updated `axum` to v0.6.0
- The module structure
  - `teloxide::dispatching::update_listeners` => `teloxide::update_listeners`
  - `teloxide::dispatching::repls` => `teloxide::repls`
- `CommandDescriptions::new` was made `const`
- The following functions were made `#[must_use]`:
  - `DispatcherBuilder::{enable_ctrlc_handler, distribution_function}`

### Removed

- `rocksdb-storage` feature and associated items (See [PR #761](https://github.com/teloxide/teloxide/pull/761) for reasoning) [**BC**]

### Deprecated

- `teloxide::dispatching::{update_listeners, repls}` (see in the "Changed" section)

## 0.11.3 - 2022-11-28

### Fixed

- Add another missing feature gate for `dispatching::repls` import ([issue #770](https://github.com/teloxide/teloxide/issues/770))

## 0.11.2 - 2022-11-18

### Fixed

- Add missing feature gate for `dispatching::repls` import ([issue #770](https://github.com/teloxide/teloxide/issues/770))

## 0.11.1 - 2022-10-31 [yanked]

This release was yanked because it accidentally [breaks backwards compatibility](https://github.com/teloxide/teloxide/issues/770)

### Added

- The `rocksdb-storage` feature -- enables the RocksDB support ([PR #753](https://github.com/teloxide/teloxide/pull/753))
- `teloxide::dispatching::repls::CommandReplExt`, `teloxide::prelude::CommandReplExt` ([issue #740](https://github.com/teloxide/teloxide/issues/740))

### Deprecated

- `teloxide::dispatching::repls::{commands_repl, commands_repl_with_listener}`, `teloxide::utils::command::BotCommands::ty` (use `CommandReplExt` instead)

## 0.11.0 - 2022-10-07

### Changed

- Updated `teloxide-macros` to v0.7.0; see its [changelog](https://github.com/teloxide/teloxide-macros/blob/master/CHANGELOG.md#070---2022-10-06) for more
- Updated `teloxide-core` to v0.8.0; see its [changelog](https://github.com/teloxide/teloxide-core/blob/master/CHANGELOG.md#080---2022-10-03) for more
- `UpdateListener` now has an associated type `Err` instead of a generic
- `AsUpdateStream` now has an associated type `StreamErr` instead of a generic
- Rename `dispatching::stop_token::{AsyncStopToken, AsyncStopFlag}` => `stop::{StopToken, StopFlag}`
- Replace the generic error type `E` with `RequestError` for REPLs (`repl(_with_listener)`, `commands_repl(_with_listener)`)
- The following functions are now `#[must_use]`:
  - `BotCommands::ty`
  - `CommandDescriptions::{new, global_description, username, username_from_me}`
  - `teloxide::filter_command`
  - `teloxide::dispatching::dialogue::enter`
- `BotCommands::parse` now accept `bot_username` as `&str`

### Added

- `requests::ResponseResult` to `prelude`

### Removed

- `dispatching::stop_token::StopToken` trait (all uses are replaced with `stop::StopToken` structure)
- Some previously deprecated items
  - `enable_logging!`, `enable_logging_with_filter!`
  - `HandlerFactory`, `HandlerExt::dispatch_by`

## 0.10.1 - 2022-07-22

### Fixed

- Mark the following functions with `#[must_use]` ([PR 457](https://github.com/teloxide/teloxide/pull/457)):
  - `TraceStorage::into_inner`
  - `AsyncStopToken::new_pair`
  - `AsyncStopFlag::is_stopped`
  - All from `crate::utils::{html, markdown}`
- Rendering of GIFs in lib.rs and crates.io ([PR 681](https://github.com/teloxide/teloxide/pull/681))

## 0.10.0 - 2022-07-21

### Added

- Security checks based on `secret_token` param of `set_webhook` to built-in webhooks
- `dispatching::update_listeners::{PollingBuilder, Polling, PollingStream}`
- `DispatcherBuilder::enable_ctrlc_handler` method

### Fixed

- `Dispatcher` no longer "leaks" memory for every inactive user ([PR 657](https://github.com/teloxide/teloxide/pull/657))
- Allow specifying a path to a custom command parser in `parse_with` ([issue 668](https://github.com/teloxide/teloxide/issues/668))

### Changed

- Add the `Key: Clone` requirement for `impl Dispatcher` [**BC**]
- `dispatching::update_listeners::{polling_default, polling}` now return a named, `Polling<_>` type
- Update `teloxide-core` to v0.7.0 with Bot API 6.1 support, see [its changelog][core07c] for more information [**BC**]

[core07c]: https://github.com/teloxide/teloxide-core/blob/master/CHANGELOG.md#070---2022-07-19

### Deprecated

- The `dispatching::update_listeners::polling` function
- `Dispatcher::setup_ctrlc_handler` method

## 0.9.2 - 2022-06-07

### Fixed

- Fix Api Unknown error (Can't parse entities) on message created with `utils::markdown::user_mention_or_link` if user full name contains some escapable symbols eg '.'

## 0.9.1 - 2022-05-27

### Fixed

- Fix `#[command(rename = "...")]` for custom command names ([issue 633](https://github.com/teloxide/teloxide/issues/633))

## 0.9.0 - 2022-04-27

### Added

- The `dispatching::filter_command` function (also accessible as `teloxide::filter_command`) as a shortcut for `dptree::entry().filter_command()`
- Re-export `dptree::case!` as `teloxide::handler!` (the former is preferred for new code)

### Changed

- Update `teloxide-core` to v0.6.0 with [Bot API 6.0] support [**BC**]

[Bot API 6.0]: https://core.telegram.org/bots/api#april-16-2022

## 0.8.2 - 2022-04-26

### Fixed

- Fix the broken `#[derive(DialogueState)]` (function return type `dptree::Handler`)

## 0.8.1 - 2022-04-24

### Added

- Implement `GetChatId` for `Update`
- The `dialogue::enter()` function as a shortcut for `dptree::entry().enter_dialogue()`

## 0.8.0 - 2022-04-18

### Removed

- The old dispatching system and related stuff: `dispatching`, `utils::UpState`, `prelude`, `repls2`, `crate::{dialogues_repl, dialogues_repl_with_listener}`, and `#[teloxide(subtransition)]` [**BC**]

### Added

- The new API for dialogue handlers: `teloxide::handler!` ([issue 567](https://github.com/teloxide/teloxide/issues/567))
- Built-in webhooks support via `teloxide::dispatching::update_listeners::webhooks` module
- `Dialogue::chat_id` for retrieving a chat ID from a dialogue

### Changed

- Updated `teloxide-core` from version `0.4.5` to version [`0.5.0`](https://github.com/teloxide/teloxide-core/releases/tag/v0.5.0) [**BC**]
- Rename `dispatching2` => `dispatching` [**BC**]
- Rename `prelude2` => `prelude` [**BC**]
- Move `update_listeners`, `stop_token`, `IdleShutdownError`, and `ShutdownToken` from the old `dispatching` to the new `dispatching` (previously `dispatching2`)
- Replace `crate::{commands_repl, commands_repl_with_listener, repl, repl_with_listener}` with those of the new `dispatching` [**BC**]
- `UpdateListener::StopToken` is now always `Send` [**BC**]
- Rename `BotCommand` trait to `BotCommands` [**BC**]
- `BotCommands::descriptions` now returns `CommandDescriptions` instead of `String` [**BC**]
- Mark `Dialogue::new` as `#[must_use]`

### Fixed

- Concurrent update handling in the new dispatcher ([issue 536](https://github.com/teloxide/teloxide/issues/536))

### Deprecated

- `HandlerFactory` and `HandlerExt::dispatch_by` in favour of `teloxide::handler!`

## 0.7.3 - 2022-04-03

### Fixed

- Update `teloxide-core` to version `0.4.5` to fix a security vulnerability. See more in `teloxide-core` [release notes](https://github.com/teloxide/teloxide-core/releases/tag/v0.4.5)

## 0.7.2 - 2022-03-23

### Added

- The `Storage::erase` default function that returns `Arc<ErasedStorage>`
- `ErasedStorage`, a storage with an erased error type
- Allow the storage generic `S` be `?Sized` in `Dialogue` and `HandlerExt::enter_dialogue`

### Deprecated

- `enable_logging!` and `enable_logging_with_filter!` macros

### Fixed

- Log `UpdateKind::Error` in `teloxide::dispatching2::Dispatcher`
- Don't warn about unhandled updates in `repls2` ([issue 557](https://github.com/teloxide/teloxide/issues/557))
- `parse_command` and `parse_command_with_prefix` now ignores case of the bot username

## 0.7.1 - 2022-03-09

### Fixed

- Compilation with non-default features

## 0.7.0 - 2022-02-09

### Fixed

- `Dispatcher` wasn't `Send`. Make `DispatcherBuilder::{default_handler, error_handler}` accept a handler that implements `Send + Sync` ([PR 517](https://github.com/teloxide/teloxide/pull/517))

## 0.6.1 - 2022-02-06

### Fixed

- docs.rs documentation build

## 0.6.0 - 2022-02-06

### Added

- `BotCommand::bot_commands` to obtain Telegram API commands ([issue 262](https://github.com/teloxide/teloxide/issues/262))
- The `dispatching2` and `prelude2` modules. They present a new dispatching model based on `dptree`

### Changed

- Require that `AsUpdateStream::Stream` is `Send`
- Restrict a user crate by `CARGO_CRATE_NAME` instead of `CARGO_PKG_NAME` in `enable_logging!` and `enable_logging_with_filter!`
- Updated `teloxide-core` to v0.4.0, see [its changelog](https://github.com/teloxide/teloxide-core/blob/master/CHANGELOG.md#040---2022-02-03)

### Deprecated

 - The `dispatching` and `prelude` modules

### Fixed

- Infinite retries while stopping polling listener ([issue 496](https://github.com/teloxide/teloxide/issues/496))
- `polling{,_default}` and it's `Stream` and `StopToken` not being `Send` (and by extension fix the same problem with `repl`s)

## 0.5.3 - 2021-10-25

### Fixed

- Compilation when the `ctrlc_handler` feature is disabled ([issue 462](https://github.com/teloxide/teloxide/issues/462))

## 0.5.2 - 2021-08-25

### Fixed

- Depend on a correct `futures` version (v0.3.15)

## 0.5.1 - 2021-08-05

### Changed

- Improved log messages when `^C` is received with `^C` handler set up

## 0.5.0 - 2021-07-08

### Added

- `Storage::get_dialogue` to obtain a dialogue indexed by a chat ID
- `InMemStorageError` with a single variant `DialogueNotFound` to be returned from `InMemStorage::remove_dialogue`
- `RedisStorageError::DialogueNotFound` and `SqliteStorageError::DialogueNotFound` to be returned from `Storage::remove_dialogue`
- A way to `shutdown` dispatcher
  - `Dispatcher::shutdown_token` function
  - `ShutdownToken` with a `shutdown` function
- `Dispatcher::setup_ctrlc_handler` function ([issue 153](https://github.com/teloxide/teloxide/issues/153))
- `IdleShutdownError`
- Automatic update filtering ([issue 389](https://github.com/teloxide/teloxide/issues/389))
- Added reply shortcut to every kind of messages ([PR 404](https://github.com/teloxide/teloxide/pull/404))

### Changed

- Do not return a dialogue from `Storage::{remove_dialogue, update_dialogue}`
- Return an error from `Storage::remove_dialogue` if a dialogue does not exist
- Require `D: Clone` in `dialogues_repl(_with_listener)` and `InMemStorage`
- Automatically delete a webhook if it was set up in `update_listeners::polling_default` (thereby making it `async`, [issue 319](https://github.com/teloxide/teloxide/issues/319))
- `polling` and `polling_default` now require `R: 'static`
- Refactor `UpdateListener` trait:
  - Add a `StopToken` associated type
    - It must implement a new `StopToken` trait which has the only function `fn stop(self);`
  - Add a `stop_token` function that returns `Self::StopToken` and allows stopping the listener later ([issue 166](https://github.com/teloxide/teloxide/issues/166))
  - Remove blanked implementation
  - Remove `Stream` from super traits
  - Add `AsUpdateStream` to super traits
    - Add an `AsUpdateStream` trait that allows turning implementors into streams of updates (GAT workaround)
  - Add a `timeout_hint` function (with a default implementation)
- `Dispatcher::dispatch` and `Dispatcher::dispatch_with_listener` now require mutable reference to self
- Repls can now be stopped by `^C` signal
- `Noop` and `AsyncStopToken`stop tokens
- `StatefulListener`
- Emit not only errors but also warnings and general information from teloxide, when set up by `enable_logging!`
- Use `i64` instead of `i32` for `user_id` in `html::user_mention` and `markdown::user_mention`
- Updated to `teloxide-core` `v0.3.0` (see it's [changelog](https://github.com/teloxide/teloxide-core/blob/master/CHANGELOG.md#030---2021-07-05) for more)

### Fixed

- Remove the `reqwest` dependency. It's not needed after the [teloxide-core] integration
- A storage persistence bug ([issue 304](https://github.com/teloxide/teloxide/issues/304))
- Log errors from `Storage::{remove_dialogue, update_dialogue}` in `DialogueDispatcher` ([issue 302](https://github.com/teloxide/teloxide/issues/302))
- Mark all the functions of `Storage` as `#[must_use]`

## 0.4.0 - 2021-03-22

### Added

- Integrate [teloxide-core]
- Allow arbitrary error types to be returned from (sub)transitions ([issue 242](https://github.com/teloxide/teloxide/issues/242))
- The `respond` function, a shortcut for `ResponseResult::Ok(())`
- The `sqlite-storage` feature -- enables SQLite support
- `Dispatcher::{my_chat_members_handler, chat_members_handler}`

[teloxide-core]: https://github.com/teloxide/teloxide-core

### Deprecated

- `UpdateWithCx::answer_str`

### Fixed

- Hide `SubtransitionOutputType` from the docs

### Changed

- Export `teloxide_macros::teloxide` in `prelude`
- `dispatching::dialogue::serializer::{JSON -> Json, CBOR -> Cbor}`
- Allow `bot_name` be `N`, where `N: Into<String> + ...` in `commands_repl` & `commands_repl_with_listener`
- 'Edit methods' (namely `edit_message_live_location`, `stop_message_live_location`, `edit_message_text`,
   `edit_message_caption`, `edit_message_media` and `edit_message_reply_markup`) are split into common and inline
   versions (e.g.: `edit_message_text` and `edit_inline_message_text`). Instead of `ChatOrInlineMessage` common versions
   accept `chat_id: impl Into<ChatId>` and `message_id: i32` whereas inline versions accept
   `inline_message_id: impl Into<String>`. Also note that return type of inline versions is `True` ([issue 253], [pr 257])
- `ChatOrInlineMessage` is renamed to `TargetMessage`, it's `::Chat`  variant is renamed to `::Common`,
   `#[non_exhaustive]` annotation is removed from the enum, type of `TargetMessage::Inline::inline_message_id` changed
   `i32` => `String`. `TargetMessage` now implements `From<String>`, `get_game_high_scores` and `set_game_score` use
   `Into<TargetMessage>` to accept `String`s. ([issue 253], [pr 257])
- Remove `ResponseResult` from `prelude`

[issue 253]: https://github.com/teloxide/teloxide/issues/253
[pr 257]: https://github.com/teloxide/teloxide/pull/257

## 0.3.4 - 2020-01-13

### Fixed

- Failing compilation with `serde::export` ([issue 328](https://github.com/teloxide/teloxide/issues/328))

## 0.3.3 - 2020-10-30

### Fixed

- The `dice` field from `MessageDice` is public now ([issue 306](https://github.com/teloxide/teloxide/issues/306))

## 0.3.2 - 2020-10-23

### Added

- `LoginUrl::new` ([issue 298](https://github.com/teloxide/teloxide/issues/298))

## 0.3.1 - 2020-08-25

### Added

- `Bot::builder` method ([PR 269](https://github.com/teloxide/teloxide/pull/269))

## 0.3.0 - 2020-07-31

### Added

- Support for typed bot commands ([issue 152](https://github.com/teloxide/teloxide/issues/152))
- `BotBuilder`, which allows setting a default `ParseMode`
- The `Transition`, `Subtransition`, `SubtransitionOutputType` traits
- A nicer approach to manage dialogues via `#[derive(Transition)]` + `#[teloxide(subtransition)]` (see [`examples/dialogue_bot`](https://github.com/teloxide/teloxide/tree/af2aa218e7bfc442ab4475023a1c661834f576fc/examples/dialogue_bot))
- The `redis-storage` feature -- enables the Redis support
- The `cbor-serializer` feature -- enables the `CBOR` serializer for dialogues
- The `bincode-serializer` feature -- enables the `Bincode` serializer for dialogues
- The `frunk` feature -- enables `teloxide::utils::UpState`, which allows mapping from a structure of `field1, ..., fieldN` to a structure of `field1, ..., fieldN, fieldN+1`
- Upgrade to v4.9 Telegram bots API
- `teloxide::utils::client_from_env` -- constructs a client from the `TELOXIDE_TOKEN` environmental variable
- Import `Transition`, `TransitionIn`, `TransitionOut`, `UpState` to `teloxide::prelude`
- Import `repl`, `commands_repl` to `teloxide`
- Let users inspect an unknown API error using `ApiErrorKind::Unknown(String)`. All the known API errors are placed into `KnownApiErrorKind`
- Setters to all the API types
- `teloxide::dispatching::dialogue::serializer` -- various serializers for memory storages. The `Serializer` trait, `Bincode`, `CBOR`, `JSON`
- `teloxide::{repl, repl_with_listener, commands_repl, commands_repl_with_listener, dialogues_repl, dialogues_repl_with_listener}`
- `InputFile::Memory`
- Option to hide a command from description ([issue 217](https://github.com/teloxide/teloxide/issues/217))
- Respect the `TELOXIDE_PROXY` environment variable in `Bot::from_env`

### Deprecated

- `Bot::{from_env_with_client, new, with_client}`

### Changed

- `DialogueDispatcherHandlerCx` -> `DialogueWithCx`
- `DispatcherHandlerCx` -> `UpdateWithCx`
- Now provided description of unknown telegram error, by splitting ApiErrorKind at `ApiErrorKind` and `ApiErrorKindKnown` enums ([issue 199](https://github.com/teloxide/teloxide/issues/199))
- Extract `Bot` from `Arc` ([issue 216](https://github.com/teloxide/teloxide/issues/230))
- Mark all the API types as `#[non_exhaustive]`
- Replace all `mime_type: String` with `MimeWrapper`

### Fixed

- Now methods which can send file to Telegram return `tokio::io::Result<T>`. Before that it could panic ([issue 216](https://github.com/teloxide/teloxide/issues/216))
- If a bot wasn't triggered for several days, it stops responding ([issue 223](https://github.com/teloxide/teloxide/issues/223))

## 0.2.0 - 2020-02-25

### Added

- The functionality to parse commands only with a correct bot's name (breaks backwards compatibility) ([Issue 168](https://github.com/teloxide/teloxide/issues/168))
- This `CHANGELOG.md`

### Fixed

- Fix parsing a pinned message ([Issue 167](https://github.com/teloxide/teloxide/issues/167))
- Replace `LanguageCode` with `String`, because [the official Telegram documentation](https://core.telegram.org/bots/api#getchat) doesn't specify a concrete version of IETF language tag
- Problems with the `poll_type` field ([Issue 178](https://github.com/teloxide/teloxide/issues/178))
- Make `polling_default` actually a long polling update listener ([PR 182](https://github.com/teloxide/teloxide/pull/182))

### Removed

- [either](https://crates.io/crates/either) from the dependencies in `Cargo.toml`
- `teloxide-macros` migrated into [the separate repository](https://github.com/teloxide/teloxide-macros) to easier releases and testing

## 0.1.0 - 2020-02-19

### Added

- This project
