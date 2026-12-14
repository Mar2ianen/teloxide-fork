# B2 — Core payloads, requests and adaptors (`teloxide-core/src/payloads*`, `requests*`, `adaptors*`)

Audit batch B2, Teloxide Fork. HEAD audited: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`.
This is a static code audit of the payload/request/adaptor subsystem. No source files
outside this report were modified.

## Scope

- In scope (read in full or in structured sections, plus grep-wide statistics):
  - `crates/teloxide-core/src/payloads.rs` (550 lines) and
    `crates/teloxide-core/src/payloads/**` — 207 `.rs` files, 20,280 lines:
    205 generated payload modules (one payload type per Bot API method),
    `payloads/setters.rs` (90 lines, generated re-exports) and
    `payloads/codegen.rs` (1,727 lines, test-only generator).
  - `crates/teloxide-core/src/requests.rs` (34 lines) and
    `crates/teloxide-core/src/requests/**` — 8 `.rs` files, 5,002 lines:
    `requester.rs` (2,355), `validation.rs` (1,800), `multipart_payload.rs` (345),
    `request.rs` (131), `multipart.rs` (128), `json.rs` (117), `has_payload.rs` (72),
    `payload.rs` (54).
  - `crates/teloxide-core/src/adaptors.rs` (56 lines) and
    `crates/teloxide-core/src/adaptors/**` — 13 `.rs` files, 13,918 lines:
    `erased.rs` (2,995), `throttle_compat/tests.rs` (2,753), `parse_mode.rs` (627),
    `cache_me.rs` (575), `throttle_compat.rs` (520), `trace.rs` (450),
    `throttle_compat/requester_impl.rs` (340), `throttle_compat/request.rs` (307),
    `throttle/settings.rs` (113), `requester_ext.rs` (103), `cache_me/policy.rs` (77),
    `throttle.rs` (38), `parse_mode_policy.rs` (6).
  - Total audited surface: 231 `.rs` files, ~24,700 lines of Rust.
- Key files read entirely: `requests.rs`, `requests/request.rs`, `requests/payload.rs`,
  `requests/has_payload.rs`, `requests/json.rs`, `requests/multipart.rs`,
  `requests/multipart_payload.rs`, `adaptors.rs`, `adaptors/parse_mode.rs`,
  `adaptors/parse_mode_policy.rs`, `adaptors/requester_ext.rs`, `adaptors/cache_me.rs`
  (+ `cache_me/policy.rs`), `adaptors/trace.rs`, `adaptors/throttle.rs`
  (+ `throttle/settings.rs`), `adaptors/throttle_compat.rs`,
  `adaptors/throttle_compat/request.rs`, `adaptors/throttle_compat/requester_impl.rs`,
  `requests/validation.rs` (implementation and tests), `payloads.rs`.
- Large files read by major sections: `requests/requester.rs` (trait definition
  block lines 143–~1,800 generated, `forward_all!` macro and codegen test at
  2179–2355 read in full), `adaptors/erased.rs` (type-erasure core 1–450, trait at
  401–1458 and blanket impl at 1459–2995 sampled by section), `payloads/codegen.rs`
  (generator 1–166, outbound policy table 154–1397 sampled, remainder read).
- Payloads (205 files): representative reads (`send_message.rs`, `send_photo.rs`,
  `get_me.rs`, `get_updates.rs`, `send_poll.rs`, `send_media_group.rs`,
  `edit_message_media.rs`, `edit_ephemeral_message_media.rs`,
  `replace_sticker_in_set.rs`, `answer_guest_query.rs`, `send_message_draft.rs`,
  `set_webhook.rs`, `get_chat_member_count.rs`, `get_chat_members_count.rs`,
  `kick_chat_member.rs`) plus grep-wide statistics over all 205 files (derives,
  `@[multipart]`, `@[validate]`, `@[timeout_secs]`, fields, `unwrap` sites).
  Adjacent files outside the scope were consulted only to trace the request
  lifecycle end to end (`bot.rs` execute paths, `bot/api.rs` Requester mapping,
  `local_macros.rs` `impl_payload!`/`req_future!`, `serde_multipart/mod.rs`,
  `types/input_file.rs`); findings that depend on them are marked as cross-boundary.
- Tests studied: all in-scope `#[cfg(test)]` modules (see Test coverage) and the
  external integration tests under `crates/teloxide-core/tests/` that exercise this
  area (`adaptor_forwarding_equivalence.rs`, `cache_me_invalidation.rs`,
  `cache_me_concurrent.rs`, `cache_me_downstream_compat.rs`,
  `keyboard_style_validation.rs`, `timeout_hint_contract.rs`,
  `requester_extension_paths.rs`, `shared_input_file.rs`, and the parse-mode /
  adaptor-stack cases in `bot_api_10_4_integration.rs`).
- Executed verification (this audit only; `TMPDIR=<wt>/target/tmp` throughout):
  - `cargo test -p teloxide-core --features full --lib -- validation multipart_payload cache_me policy`
    → **PASS: 49 passed, 0 failed** (filtered set includes validation,
    multipart_payload, cache_me unit tests).
  - `cargo test -p teloxide-core --features full --lib -- codegen_payloads codegen_setters_reexports codegen_requester_methods codegen_payload_mods`
    → **PASS: 4 passed, 0 failed** (payload/requester generation drift checks).
  - `cargo test -p teloxide-core --features full --test adaptor_forwarding_equivalence --test cache_me_invalidation --test cache_me_concurrent --test keyboard_style_validation --test timeout_hint_contract`
    → **PASS: 9 + 2 + 8 + 7 + 8 passed, 0 failed**.

Generation statistics (grep over the scope, HEAD above):

| Metric | Count |
|---|---|
| Payload types (`pub <Name> (<Name>Setters) => <Output>`) | 205 |
| `Requester` associated method types in `requests/requester.rs` | 205 (every payload has exactly one method) |
| Payload files with a generated `OutboundPayload` impl | 205 |
| Payload derive shapes | 140× `Debug, PartialEq, Eq, Hash, Clone, Serialize`; 35× `Debug, Clone, Serialize`; 25× `…, Default, Clone, Serialize`; 5× `Debug, PartialEq, Clone, Serialize` |
| `@[multipart = …]` annotations (generated `MultipartPayload` impls) | 24 payloads |
| Hand-written `MultipartPayload` impls (`requests/multipart_payload.rs`) | 8 payloads |
| Total `MultipartPayload` payload types | 32 |
| `@[validate = …]` hooks | 24 payloads (13× `validate_ephemeral_send_target`, 11 others) |
| `@[timeout_secs = timeout]` | 1 payload (`GetUpdates`, `payloads/get_updates.rs:8`) |
| `unsafe` blocks in scope | 0 |
| `NonZeroU32::new(1).unwrap()` in generated payload `outbound_hint` impls | 203 |
| `TODO`/`FIXME` in scope (excluding payload doc text) | `request.rs:9,105`, `json.rs:29`, `multipart.rs:30`, `erased.rs:108`, `parse_mode.rs:453` |
| In-scope unit tests (`#[test]` + `#[tokio::test]`) | 79 in 9 files (see Test coverage) |
| Public fields across payload definitions (grep) | ~1,041 |

## Architecture

### Purpose and responsibility

This batch owns everything between a typed Telegram method call and the wire
encoding decision: the argument structs (`Payload`s), the lazy request objects
that wrap them (`Request`), the per-method factory trait (`Requester`, implemented
by `Bot` and by every adaptor), the `Payload::validate` pre-dispatch check, and
the adaptors that wrap a `Requester` to alter behaviour (`DefaultParseMode`,
`CacheMe`, `Trace`, `Throttle`/`ThrottleCompat`, `ErasedRequester`). Actual HTTP
transport, JSON/multipart serialization of payloads, and the outbound scheduler
live outside this batch (`bot.rs`, `net/`, `serde_multipart/`, `outbound/`) and are
referenced here only at the call boundary.

### How a payload becomes a request

1. **Payload construction.** Each of the 205 payload types is generated by the
   `impl_payload!` macro from a one-file-per-method declaration, e.g.
   `SendMessage` (`payloads/send_message.rs:11-62`): required fields are
   constructor parameters, optional fields are `Option<T>` initialized to `None`
   and set through generated setter traits (`<Method>Setters`, blanket-implemented
   for every `T: HasPayload<Payload = Method>`). All fields are `pub`.
   `#[serde_with::skip_serializing_none]` (macro, `local_macros.rs:131`) omits
   unset optional fields on the wire. Every payload derives `Clone` and
   `Serialize`; `Eq`/`Hash`/`Default` are added by the generator only when all
   field types support them (`payloads/codegen.rs:65-69,1571-1623`) — payloads
   containing files (`InputFile` and composites) are `PartialEq`-less.
2. **Request construction.** `Requester` (`requests/requester.rs:143-145`) has one
   associated type and one factory method per payload, each bounded
   `Request<Payload = P, Err = Self::Err>` (e.g. `SendMessage` at
   `requester.rs:185-190`). The canonical `Bot` impl maps each method to either
   `JsonRequest<P>` or `MultipartRequest<P>` (adjacent file `bot/api.rs`; 30
   payloads map to `MultipartRequest`, the rest to `JsonRequest`). The two request
   types are thin wrappers `{ bot, payload }` (`requests/json.rs:15-19`,
   `requests/multipart.rs:16-20`) with `HasPayload` and `Deref`/`DerefMut` to the
   payload, so setters and direct field mutation work uniformly.
3. **Sending.** `Request::send(self)` / `send_ref(&self)` (`requests/request.rs:64-94`)
   return associated future types; the trait also requires `IntoFuture`, so
   `.await` on the request is equivalent to `send().await`. `JsonRequest::send`
   calls `bot.execute_json(&payload)`, `MultipartRequest::send` calls
   `bot.execute_multipart(&mut payload)`, `send_ref` calls
   `execute_multipart_ref(&payload)` (`requests/multipart.rs:108-128`). Each
   execute path (adjacent `bot.rs:247-351`) runs `payload.validate()` first and
   converts `Err` into `RequestError::Validation` **without any HTTP request**,
   then serializes (JSON via `serde_json::to_vec` under `stacker::maybe_grow`, or
   multipart via `serde_multipart::to_form`/`to_form_ref`), then performs the HTTP
   call with `P::NAME` as the method path. `timeout_hint()` is passed along but
   advisory (see Contracts).
4. **Adaptors.** An adaptor is a `Requester` wrapping another `Requester`; every
   method is forwarded through the `requester_forward!` macro, either untouched
   (identity) or wrapped in an adaptor-specific request type that intercepts
   `send`/`send_ref`. Because `Requester` has 205 required associated types,
   completeness of each adaptor's forward list is compiler-enforced. Adaptors
   compose by stacking, and stacking order is observable: e.g. the integration
   test `widget_and_verification_formatting_survives_the_adaptor_stack`
   (`tests/bot_api_10_4_integration.rs:303-354`) uses
   `.cache_me().trace(...).parse_mode(...).erase()`.

```mermaid
flowchart TD
    A["Bot::send_message(text)"] --> B["SendMessage payload<br/>required fields set,<br/>optional = None"]
    B --> C{"Bot Requester assoc. type"}
    C -->|"JSON payloads (175)"| D["JsonRequest&lt;P&gt;"]
    C -->|"multipart payloads (30 in Bot)"| E["MultipartRequest&lt;P&gt;"]
    D --> F["JsonRequest::send / send_ref"]
    E --> G["MultipartRequest::send / send_ref"]
    F --> H["Bot::execute_json"]
    G -->|"send: &mut payload"| I["Bot::execute_multipart<br/>move_files"]
    G -->|"send_ref: &amp; payload"| J["Bot::execute_multipart_ref<br/>copy_files"]
    H --> K["Payload::validate()"]
    I --> K
    J --> K
    K -->|"Err"| L["RequestError::Validation<br/>no HTTP sent"]
    K -->|"Ok"| M["Serialize to JSON bytes<br/>or multipart Form"]
    M --> N["HTTP POST /botTOKEN/&lt;P::NAME&gt;"]
    N --> O["Deserialize P::Output"]
```

### Multipart ownership

`MultipartPayload` (`requests/multipart_payload.rs:9-13`) is the ownership
contract: `copy_files(&self, into)` for the borrowed path and
`move_files(&mut self, into)` for the owned path. Two families implement it:

- **Generated** impls from the `@[multipart = field, …]` annotation (24 payloads,
  e.g. `SendPhoto` at `payloads/send_photo.rs:11`): the macro forwards each named
  field to `InputFileLike::copy_into`/`move_into` (adjacent `local_macros.rs:393-407`).
  Leaf `InputFile`/`InputSticker`/`InputProfilePhoto` fields are auto-detected by
  the generator (`payloads/codegen.rs:1668-1696`); composite file-bearing types
  must be listed explicitly.
- **Hand-written** impls (8 payloads, `requests/multipart_payload.rs:15-117`):
  `SendPaidMedia`, `SendMediaGroup`, `EditMessageMedia`,
  `EditMessageMediaInline`, `CreateNewStickerSet`, `SendPoll`, `PostStory`,
  `EditStory` — these walk nested structures (`InputMedia::files_mut`,
  `InputPollOptionMedia`, `InputStoryContent`, …). The generator deliberately
  does not auto-detect composites because it would generate conflicting impls
  (`payloads/codegen.rs:1686-1693`).

At send time (adjacent `serde_multipart/mod.rs:29-50`, `bot.rs:287-351`):
`execute_multipart` serializes the payload while `move_files` **takes** each
`InputFile` out of the payload (reader-backed files are taken from a shared
`TakeCell`; the slot is replaced by a dummy `file_id("")`), and
`execute_multipart_ref` uses `copy_files`, which clones each `InputFile`
(ref-counted `Bytes`/paths are cheap; a reader clone shares the same `TakeCell`,
so repeated sends of a reader-backed file share reader state — see
`tests/shared_input_file.rs`). Attachment ids (`attach://…`) are allocated lazily
by serialization; validation only inspects `source_kind()` and must not allocate
ids (pinned by `validation.rs:1718-1728`).

### Adaptor request lifecycles

- **`DefaultParseMode<B>`** (`adaptors/parse_mode.rs`): wraps 36 methods in
  `DefaultParseModeRequest` (lines 181–219). Nothing is mutated at construction;
  `send()` mutates the payload in place at send-configuration time
  (`payload_mut().visit_parse_modes(...)`, lines 74–77) — only sites where the
  mode is unset **and** no explicit entities are present (policy:
  `adaptors/parse_mode_policy.rs:1-6`). `send_ref()` cannot mutate `&self`, so it
  clones the whole inner request and sends the clone (lines 79–82, `SendRef = Send`).
- **`CacheMe<B>`** (`adaptors/cache_me.rs`): `get_me` is served from a shared
  `Arc<RwLock<Arc<OnceCell<Me>>>>` generation (lines 39–42, 96–100). Cache
  resolution happens at `send()` time, not construction (lines 338–356), so a
  request built before `clear()` observes the new generation; an in-flight
  response populates the cell it captured, never a newer generation
  (lines 562–575). Only `set_my_name` and `set_my_settings` are wired through
  `InvalidateMeRequest` (lines 102–112); its future (`InvalidateOnSuccess`,
  lines 447–508) invalidates on success, on any error, and on in-flight drop, but
  not when dropped before first poll (pure policy in `cache_me/policy.rs:40-57`).
- **`Trace<B>`** (`adaptors/trace.rs`): pass-through forwarding; `TraceRequest`
  logs at `send`/`send_ref` configuration time and wraps the inner future to log
  the outcome on completion (lines 386–450). Settings are cloned per request
  (line 107; bitflags, cheap).
- **`Throttle<B>` = `ThrottleCompat<B>`** (`adaptors/throttle.rs:38`,
  `adaptors/throttle_compat.rs`): 27 message-send methods (listed at
  `throttle_compat/requester_impl.rs:121-150`) are wrapped in `CompatRequest`,
  which holds the inner request in an `Arc` (line 28 of `throttle_compat/request.rs`).
  `send()` tries `Arc::try_unwrap`; if a clone exists it degrades to shared
  `send_ref()` semantics even for owned sends (lines 90–98, documented at
  `throttle_compat.rs:20-30`). Execution goes through the outbound scheduler:
  FIFO semaphore slot → enqueue → grant → inner send → completion classified once
  (`finish_attempt`, `throttle_compat/request.rs:284-307`); a `RetryAfter` outcome
  records a global freeze anchored at one observation timestamp and, when
  `retry` is enabled, sleeps outside the queue and re-enqueues
  (lines 259–279). All other methods forward untouched.
- **`ErasedRequester<'a, E>`** (`adaptors/erased.rs`): type-erases the requester
  behind `Arc<dyn ErasableRequester<'a, Err = E>>` (lines 14–16) and each request
  behind `Box<dyn ErasableRequest<'a, Payload = T, Err = E>>`
  (`ErasedRequest`, lines 47–55). Futures are boxed (`BoxFuture`, lines 80–90).
  `Request::erase()` is available under `feature = "erased"` (`request.rs:96-102`).

```mermaid
sequenceDiagram
    participant U as User code
    participant R as Requester (Bot / adaptor stack)
    participant Q as Request<P>
    participant T as Transport (Bot::execute_*)
    U->>R: bot.send_photo(file).chat_id(id)
    R-->>U: MultipartRequest<SendPhoto>
    U->>Q: .await  (IntoFuture -> send())
    Q->>T: execute_multipart(&mut payload)
    T->>T: payload.validate()
    alt validation fails
        T-->>U: Err(RequestError::Validation) — no HTTP
    else valid
        T->>T: serialize + move_files (takes InputFiles)
        T->>T: HTTP POST multipart/form-data
        T-->>U: Ok(P::Output)
    end
    Note over U,T: send_ref() instead uses copy_files on &payload;<br/>adaptor wrappers may intercept send/send_ref<br/>before reaching Q (parse-mode mutation,<br/>cache generation, throttle queue, tracing)
```

## Contracts & invariants

- **Payload identity.** `Payload::NAME` is the `stringify!` of the type name
  (CamelCase, no underscores), `Output` is the bare return type, and both are
  generated (`requests/payload.rs:13-27`; macro at adjacent `local_macros.rs:180-184`).
  Telegram accepts the CamelCase method spelling in the URL path.
- **Laziness.** `Request::send`/`send_ref` must not perform work; all effects must
  happen in the returned future, because wrappers may cancel or never send
  (`requests/request.rs:11-19`). Request types are `#[must_use]` with lazy doc
  messages (`requests/json.rs:14`, `requests/multipart.rs:15`).
- **`send_ref` contract.** Sending by reference must not consume the request and
  is *expected to be cheaper than cloning* — "it should just serialize the data"
  (`requests/request.rs:67-76`). `Trace`, `CacheMe`, `ErasedRequest` and
  `ThrottleCompat` honour this (the latter clones only an `Arc`); `DefaultParseMode`
  does not (B2-D02).
- **`HasPayload` single-owner.** Exactly one payload type per request; setters are
  blanket-implemented over `HasPayload<Payload = P>` and mutate via `payload_mut()`
  (`requests/has_payload.rs:22-41`). Payload fields are `pub`, so direct mutation
  bypassing setters is part of the contract and is only caught where `validate`
  checks it.
- **Error type.** `Requester::Err: Error + Send + AsResponseParameters`
  (`requests/requester.rs:145`); every associated request type must use the same
  `Err`. Adaptors preserve the inner error type unchanged — notably `CacheMe`
  works for arbitrary user error types precisely because it never classifies them
  (`adaptors/cache_me.rs:31-37`, `cache_me/policy.rs:4-11`).
- **Validation-before-dispatch.** `Payload::validate()` (default `Ok(())`,
  `requests/payload.rs:51-53`) runs before serialization in all three execute
  paths; a validation error means no HTTP request was sent
  (`requests/validation.rs:201-206`). Generated payloads override the default to
  run a schema hook (if any) plus per-field keyboard-style checks
  (`validate_payload_field`, `requests/validation.rs:935-953`) — note the doc at
  `requests/payload.rs:47-50` ("generated payloads use this default unless…") is
  imprecise: the macro always installs the keyboard-checking override.
  `Validate` is blanket-implemented for all `Payload` types
  (`requests/validation.rs:213-220`), so a custom `Validate` impl for a payload
  type cannot coexist with it. `ValidateWith<RichMessageContext>` carries the
  context-sensitive rich-message rules (8 contexts, `validation.rs:139-156`).
- **Validation purity.** Validation must be determinable from the value itself and
  must not initialize multipart attachment ids (`validation.rs:1718-1728`, via
  `source_kind()` at `validation.rs:782-801`). Successful validation does **not**
  guarantee Telegram acceptance (permissions remain server-side).
- **Timeout hint.** `Payload::timeout_hint()` (only `GetUpdates` overrides it, via
  `@[timeout_secs]`) is advisory: the configured HTTP client timeout is
  authoritative for the bundled transports and the hint must not override it
  (`requests/payload.rs:29-45`; pinned by `tests/timeout_hint_contract.rs`, 7 tests).
- **Parse-mode precedence.** An adaptor default applies only when both the mode
  is unset and no explicit entities (not even an empty list) are present
  (`adaptors/parse_mode_policy.rs:1-6`); an explicit `Some(mode)` always wins.
  Application happens at `send()` configuration time, so setters called after
  construction are observed (`adaptors/parse_mode.rs:74-77,535-543`).
- **CacheMe generation semantics.** `clear()` and invalidation replace the shared
  `Arc<OnceCell>` generation for all clones; in-flight responses resolve for their
  original caller but cannot populate a newer generation
  (`adaptors/cache_me.rs:64-75,338-356,562-575`). Post-cancel freshness is
  best-effort only (documented at `cache_me.rs:392-397`).
- **ThrottleCompat compatibility contract.** The 27-method allowlist, weight-1
  accounting regardless of batch size, per-chat FIFO, global `RetryAfter` freeze
  anchored at a single observation timestamp, and backlog bound
  `max(messages_per_sec_overall, 1)` are pinned legacy semantics
  (`adaptors/throttle_compat.rs:7-100`, `throttle_compat/request.rs:135-150,284-307`).
  The doc's method count is stale (B2-D11). `Settings::check_slow_mode` is accepted
  but ignored (`throttle_compat.rs:91-100,311-314`; `throttle/settings.rs:30-33`).
- **Trace settings.** `TRACE_REQUESTS_VERBOSE` implies `TRACE_REQUESTS`, and
  `TRACE_RESPONSES_VERBOSE` implies `TRACE_RESPONSES` (bitflags composition,
  `adaptors/trace.rs:68-94`).
- **Cancellation.** Dropping a lazy request future before polling sends nothing.
  `CacheMe`'s `InvalidateOnSuccess` distinguishes never-polled (keep cache),
  resolved (policy applied at Ready), and in-flight drop (invalidate) without
  losing `Sync` — plain `bool`s behind pin projection, not `Cell`
  (`adaptors/cache_me.rs:447-458,500-508`, unit test at 517–521). `ThrottleCompat`
  releases its backlog slot on grant, cancellation, or actor death
  (`throttle_compat/request.rs:176-257`); dropping during the retry sleep holds
  no slot (lines 274–276). `ErasedRequest` futures are boxed `Send` futures
  (`adaptors/erased.rs:80-90`).

## Defects

| ID | Severity | Defect | Evidence (file:line) | Recommendation |
|---|---|---|---|---|
| B2-D01 | High | **Multipart/JSON wiring mismatch.** `ReplaceStickerInSet` and `EditEphemeralMessageMedia` declare generated `MultipartPayload` impls (`@[multipart = sticker]` / `@[multipart = media]`), but the canonical `Bot` Requester maps both to `JsonRequest`. A new-file upload then serializes as a dangling `attach://` reference with no multipart part supplying the bytes, so Telegram cannot receive the file. No in-scope test asserts that every `MultipartPayload` payload is reachable as a `MultipartRequest` through `Bot` (cross-boundary root cause in `bot/api.rs`; the payload-side declarations are in scope). | `payloads/replace_sticker_in_set.rs:9`, `payloads/edit_ephemeral_message_media.rs:8`, `bot/api.rs:1357,2209` (adjacent); multipart tests cover other payloads only: `requests/multipart_payload.rs:162-345` | Decide per method whether uploads are API-legal (if ephemeral-media uploads are forbidden, instead add a validation hook rejecting direct uploads like the inline-edit context). Fix the `Bot` assoc. types to `MultipartRequest` where uploads are legal, and add a compile/test assertion enumerating all 32 `MultipartPayload` payloads against the `Bot` mapping so the two lists cannot drift. |
| B2-D02 | Medium | **`DefaultParseMode` violates the `send_ref` contract by cloning.** `send_ref()` clones the entire inner request (`self.clone().send()`, with `SendRef = Send`), contrary to the documented expectation that `send_ref` avoids copying (`requests/request.rs:73-75`). This forces `Clone` bounds on 36 associated request types, deep-copies payloads (including multipart payloads whose reader-backed files share reader state), and makes `.erase().parse_mode()` fail to compile because `ErasedRequest` is not `Clone` — stacking order silently matters. | `adaptors/parse_mode.rs:64-82,139-177`; `adaptors/erased.rs:47-55`; contract at `requests/request.rs:67-76` | Apply the default at request-construction time in the `f` macro forwarding (later explicit setters still override; entities-set-after-construction semantics need a deliberate decision), or restructure `send_ref` around shared interior state. At minimum document the clone cost and required stacking order on `DefaultParseMode`. |
| B2-D03 | Medium | **`CacheMe` invalidation is wired for only two methods.** The struct doc states self-mutating methods invalidate the cache, but only `set_my_name` and `set_my_settings` go through `InvalidateMeRequest`; `log_out` and `close` forward plainly. After `log_out`, `get_me()` keeps returning the cached `Me` locally with no network call, masking the revoked credential until manual `clear()`. | `adaptors/cache_me.rs:31-37` (claim), `102-112` (only two wired), `114-116` (`log_out`, `close` forwarded) | Wire `InvalidateMeRequest` for `log_out`/`close`, and audit the remaining self-mutating methods against the actual `BotFullInfo`/`User` fields each one can change; document the resulting invalidation list. Add tests mirroring `tests/cache_me_invalidation.rs` (which today drives only `set_my_name`). |
| B2-D04 | Medium | **Local validation covers only 24 of 205 payloads.** Schema hooks exist for the 14 ephemeral-capable sends, rich-message variants, drafts, inline/guest/web-app/prepared results and `set_my_settings`; the other 181 payloads receive only the keyboard-style check via `validate_payload_field`. Numerically/length determinable constraints documented on the payloads themselves (e.g. `SendMessage.text` 1–4096 chars, caption lengths, poll option counts) are not checked locally and surface only as server errors. Notably `validate_edit_message_text` returns `Ok` for an empty `text` with no `rich_message`. | `payloads/send_message.rs:19`; hooks counted in Scope; `requests/validation.rs:849-855,935-953`; hook plumbing at `payloads/codegen.rs:59-63` | Extend the schema `validation` hooks (or a declarative constraint table in the IR) for length/range/count constraints that are locally determinable, starting with text/caption lengths and the empty-edit case; keep server-only facts (permissions, capability) out of scope as the trait doc requires. |
| B2-D05 | Medium | **Unbounded recursion in rich validation.** `validate_blocks`/`validate_rich_text_at`/`validate_buttons` recurse per nesting level with no depth parameter or limit anywhere in `validation.rs`. A deeply nested `InputRichMessage` built iteratively (e.g. wrapping `RichText::List` in a loop) can overflow the stack during `Payload::validate` at dispatch time — validation runs before the `stacker::maybe_grow` used for JSON serialization, and the multipart path has no stack growth at all. A stack overflow is an abort, not a recoverable error. | `requests/validation.rs:360-530,573-681,1090-1118` (no depth/limit in file); adjacent call order `bot.rs:260-262,300-301` | Thread a depth budget through the recursive validators and return a structured `RequestValidationError` past it (or run validation under `stacker::maybe_grow` as serialization does). Add a deep-nesting regression test. |
| B2-D06 | Medium | **`ErasedRequester` triple-enumerates all 205 methods and is never `Send`/`Sync`.** Every method is listed three times: the `requester_forward!` list, the `ErasableRequester` trait declaration (~1,057 lines), and its blanket impl (~1,536 lines) — 2,995 lines total, with a name-based conversion macro (`fwd_erased!(@convert …)`) that dispatches on parameter *names*. Additionally `Arc<dyn ErasableRequester>` / `Box<dyn ErasableRequest>` carry no `Send`/`Sync` supertrait bounds, so `ErasedRequester`/`ErasedRequest` are `!Send + !Sync` even when the inner bot is — an erased bot cannot be moved across tasks. The file has no unit tests. | `adaptors/erased.rs:14-16,47-49,110-133,141-182,190-397,401-1458,1459-2995`; no `#[cfg(test)]` in file | Generate the trait + blanket impl from the same schema/codegen source as `Requester` (single enumeration), replace name-based conversion with explicit per-method conversion kinds, and either add `Send + Sync` bounds to the erased traits (with `B: Send + Sync` on `ErasedRequester::new`, a documented breaking change) or document the restriction. Add auto-trait assertion tests. |
| B2-D07 | Low | **`AnswerGuestQuery` is excluded from `DefaultParseMode` without a stated reason.** It forwards by identity while `AnswerInlineQuery`, `AnswerWebAppQuery` and `SavePreparedInlineMessage` — carrying the same `InlineQueryResult` type — are wrapped and visited. No test pinning the exclusion was found in the searched tests. | `adaptors/parse_mode.rs:349` (identity list), `461-479` (visited siblings); `payloads/answer_guest_query.rs:17` | Either wrap `answer_guest_query` with a `VisitParseModes` impl delegating to `visit_parse_modes_in_inline_query_result`, or document/test the intentional exclusion. (`SendPoll`'s explanation-only coverage, by contrast, is intentional and pinned by `tests/bot_api_10_4_integration.rs:633`.) |
| B2-D08 | Low | **`CachedMeRequest`'s payload is disconnected from the sent request.** `HasPayload` returns a dummy `GetMe::new()` stored in the wrapper, while `send()` executes the inner request's own payload. Mutations via `payload_mut()` therefore never reach the wire. Currently unreachable because `GetMe` has no fields/setters, but it violates the `HasPayload` contract ("gain access to the underlying payload") and becomes a live bug if `GetMe` gains a field. | `adaptors/cache_me.rs:99,328,359-368`; `payloads/get_me.rs:12-14`; contract at `requests/has_payload.rs:26-30` | Delegate `payload_mut`/`payload_ref` to the inner request (as `InvalidateMeRequest` does at `cache_me.rs:423-433`), dropping the stored dummy. |
| B2-D09 | Low | **Throttle retry is unbounded and actor-death fallback silently bypasses throttling.** With `retry = true` (the default), a persistent `RetryAfter` loops forever — sleep, re-enqueue, resend — with no attempt cap or backoff growth. If the scheduler actor dies, pending requests are sent directly, unthrottled, with only a log line. Both behaviours are documented legacy-compat choices, but a permanently-429 endpoint hangs the request indefinitely. | `adaptors/throttle_compat/request.rs:259-279,284-307,210-220,246-255`; default at `adaptors/throttle/settings.rs:94`; contract doc at `adaptors/throttle_compat.rs:31-44` | Document the unbounded loop at the `Settings::retry` API surface (and consider an opt-in max-attempts/backoff cap); surface the direct-send fallback as a metric/log at error level naming the affected method (partially present — keep). |
| B2-D10 | Low | **Panic paths in adaptor bookkeeping, including user callback under locks.** `CacheMe` unwraps its `RwLock` in four places (poisoning panics). `ThrottleCompat::notify_queue_full` holds the `last_queue_full` mutex while locking and *invoking the user-supplied `on_queue_full` closure* — a panicking callback poisons both mutexes and cascades into every later `lock().unwrap()`. `limits()` panics if the actor died (documented legacy behaviour), `with_settings` panics on invalid limits instead of returning `Result`, and `CompatSend` expects its semaphore to never be closed. | `adaptors/cache_me.rs:71,341,350,497`; `adaptors/throttle_compat.rs:322-325,393-396,423-434,439,454,483`; `adaptors/throttle_compat/request.rs:181-186` | Recover from poisoned mutexes (`unwrap_or_else(|e| e.into_inner())`) or replace with lock-free state; invoke the user callback after dropping guards; return `Result` from `with_settings` (keeping a panicking wrapper only if legacy compatibility requires it, documented). |
| B2-D11 | Low | **Dead code and stale documentation.** (a) The `Either` `Request`/`Requester` impls exist only as commented-out blocks (~50 lines) while `HasPayload for Either` is live — an asymmetric half-feature. (b) The `vecrem` cargo feature is declared as a legacy no-op with no `cfg` usage anywhere in `teloxide-core/src`. (c) `throttle_compat.rs` documents "25 message-send methods" but the allowlist contains 27 (the two widget methods were added after the text was written). (d) `Payload::validate` doc misstates generated behaviour (see Contracts). | `requests/request.rs:3-4,105-131`; `requests/requester.rs:2224-2247`; `requests/has_payload.rs:58-72`; `Cargo.toml:43` (`vecrem`); `adaptors/throttle_compat.rs:9-12` vs `adaptors/throttle_compat/requester_impl.rs:121-150` (27 entries); `requests/payload.rs:47-53` | Delete the commented blocks (history is in VCS) or implement `Either` support; remove or formally deprecate `vecrem`; fix the method count and the `validate` doc. |
| B2-D12 | Info | **Telegram alias payloads duplicate surface across every adaptor.** `GetChatMemberCount`/`GetChatMembersCount` (identical fields/output, different method names) and `KickChatMember`/`BanChatMember` are distinct payload types, each carried through all five adaptor forward lists and the erased triple enumeration. This mirrors the upstream API surface and is compile-enforced, so it is a maintenance cost, not a correctness defect. | `payloads/get_chat_member_count.rs`, `payloads/get_chat_members_count.rs`, `payloads/kick_chat_member.rs`; `payloads.rs:93,95`; `requests/requester.rs` (both methods) | No code change recommended; noted so future per-method work budgets for the alias pairs. If aliases are ever dropped, treat as a breaking API change. |
| B2-D13 | Low | **Verbose tracing prints secret-bearing payload fields.** With `TRACE_REQUESTS_VERBOSE`, the full payload `Debug` is logged, which for `SetWebhook` includes the `secret_token` value. The adaptor is opt-in and documented as a debugging tool, and `InputFile` bytes are not printed by default, so exposure is limited to operators who enable verbose tracing. | `adaptors/trace.rs:25,343-352`; `payloads/set_webhook.rs:37-38` | Redact known secret fields in the verbose formatter (or document that verbose tracing must not be enabled with secret-bearing payloads in shared logs). |
| B2-D14 | Low | **`MultipartRequest` `Deref` bounds are stricter than `JsonRequest`'s.** Direct payload field access (`request.chat_id = …`) through `DerefMut` on a multipart request additionally requires `'static + MultipartPayload + Output: DeserializeOwned`, while the JSON equivalent requires only `Payload + Serialize`. Setters via `HasPayload` work in both cases, so the asymmetry is surprising rather than blocking. | `requests/multipart.rs:84-106` vs `requests/json.rs:83-95` | Align the `Deref`/`DerefMut` bounds with `HasPayload` (payload access should not depend on output deserialization bounds) or document the difference. |

Notes on checked non-defects: there is no `unsafe` anywhere in the scope; the
203 `NonZeroU32::new(1).unwrap()` sites in generated `outbound_hint` impls are
compile-time constants (`1` is always nonzero; the variable-weight arm uses
`unwrap_or(NonZeroU32::MIN)`, `payloads/codegen.rs:1484-1489`); the panic in
`method_policy` for an unclassified method (`payloads/codegen.rs:1392-1395`) is
inside test-only generator code and is an intentional loud failure; `SendPoll`
parse-mode coverage limited to the explanation is intentional and pinned by test
(`tests/bot_api_10_4_integration.rs:633-712`).

## Test coverage

In-scope unit tests (79 by attribute count):

| File | Tests | What is covered |
|---|---|---|
| `requests/validation.rs` | 23 (20 `#[test]` + 3 `#[tokio::test]`) | Field-path formatting; draft-id validation; rich buttons (action count, align, callback length, count limits); ephemeral text-or-rich requirement; end-to-end "invalid payload rejected before HTTP" and "valid payload reaches transport" against a loopback server; thinking-block contexts incl. nested paths in details/list/blockquote; draft/inline direct-upload rejection with exact paths; label/login-url/media-id rules; keyboard styles; inline-result hooks per context; validation does not initialize attachment ids |
| `requests/multipart_payload.rs` | 7 | `SendPoll` nested attachment collection (8 files, copy + move) and multipart request type; `PostStory`/`EditStory` collection; inline/guest/web-app/prepared rich results from any result position; `SendRichMessage` nested + top-level document attachments |
| `adaptors/throttle_compat/tests.rs` | 40 (39 `#[tokio::test]`, most `start_paused`) | The legacy throttle contract: allowlist, FIFO, weight accounting, queue-full callback timing/deferral across freezes, cancellation tokens and ghost-job prevention, `RetryAfter` global freeze with single observation timestamp, actor-death direct-send fallback, `limits()`/`set_limits()` semantics — run against a stateful mock bot (file lines 1–2753) |
| `adaptors/cache_me.rs` + `cache_me/policy.rs` | 2 + 2 | `InvalidateOnSuccess` stays `Sync`; every error outcome invalidates; pure disposition table (only Applied/Indeterminate invalidate; only in-flight drops invalidate) |
| `payloads.rs` | 2 | Codegen drift: payload module/re-export block and setters re-exports match the schema |
| `payloads/codegen.rs` | 2 | Codegen drift for all 205 payload files (incl. generated `OutboundPayload` impls); multipart field de-duplication |
| `requests/requester.rs` | 1 | Codegen drift for the 205-method `Requester` trait block |

Relevant integration tests outside the scope directory (read; subset executed, see Scope):

- `tests/adaptor_forwarding_equivalence.rs` (8 tests): direct vs erased vs
  parse-mode vs cache-me wire equivalence against independent expected JSON;
  distinct-chat-id field-identity pin for erased forwarding; erased multipart
  parts byte-exact; error propagation. Only ~5 of 205 methods are exercised.
- `tests/cache_me_invalidation.rs` (7 tests + helpers): dropped-in-flight,
  never-polled, confirmed rejection, transport failure, unparseable response —
  all driven through `set_my_name` only.
- `tests/cache_me_concurrent.rs` (1): `set_my_settings` completing during an
  in-flight `get_me` cannot let the old generation repopulate.
- `tests/cache_me_downstream_compat.rs` (1, compile-only): `CacheMe<B>` works for
  a custom error type with no extra bounds.
- `tests/keyboard_style_validation.rs` (7): native inline/reply keyboard style
  validation, paths, case handling.
- `tests/timeout_hint_contract.rs` (7): client timeout governs JSON and multipart
  transports for present/absent/zero hints; in-flight cancellation.
- `tests/requester_extension_paths.rs` (2): `RequesterExt` re-export paths.
- `tests/shared_input_file.rs` (1): aborting a shared reader-backed upload
  interrupts waiting and late uploads instead of hanging.
- `tests/bot_api_10_4_integration.rs` (parse-mode cases at 303–354, 548–712):
  widget/verification formatting through the full adaptor stack
  (`.cache_me().trace(...).parse_mode(...).erase()`), explicit-entities
  precedence for `sendMessage`, per-item media captions, inline-result content
  vs caption independence, checklist title/tasks, poll explanation-only pinning;
  `tests/bot_api_10_2_integration.rs:40` asserts `EditMessageText` is multipart.

Coverage gaps (facts about absence, not executed-test results):

- `adaptors/parse_mode.rs`, `adaptors/trace.rs`, `adaptors/erased.rs`,
  `requests/json.rs`, `requests/multipart.rs`, `requests/request.rs`,
  `requests/has_payload.rs`, `requests/payload.rs` contain **no** unit tests.
  Parse-mode behaviour is covered only by the integration cases above (no test
  for `AnswerGuestQuery`, B2-D07, and none for the `send_ref` clone path, B2-D02);
  trace logging output itself is never asserted (only `Settings::empty()` compile
  use at `tests/bot_api_10_4_integration.rs:306`).
- Hand-written `MultipartPayload` impls for `SendPaidMedia`, `SendMediaGroup`,
  `EditMessageMedia`, `EditMessageMediaInline` and `CreateNewStickerSet` have no
  direct collection tests (the 7 tests cover the other three manual impls plus
  generated/inline cases); generated impls are covered indirectly by Bot API wire
  tests for common methods (`sendPhoto` etc.).
- No test links the `MultipartPayload` set to the `Bot` Json/Multipart mapping
  (the gap behind B2-D01), and no test exercises validation for the 181 payloads
  without schema hooks beyond keyboard styles (B2-D04).
- `ErasedRequester` forwarding is wire-tested for a handful of methods; the
  remaining ~200 forwardings (incl. the name-based `@convert` arms for
  `prices`/`results`/`stickers`/…) rely on compilation only.
- Codegen drift tests cover payload files, `payloads.rs`, `setters.rs` and the
  `Requester` trait block (all passing, see Scope). Adaptor forward lists are
  completeness-checked by the compiler (missing method = compile error) but the
  *semantic* lists — parse-mode wrapped set, throttle allowlist (pinned by its
  own tests), CacheMe invalidation set, Bot Json/Multipart mapping — have no
  generated cross-check.

## Open questions

- **B2-D01 intent:** does the Telegram Bot API accept file uploads for
  `replaceStickerInSet` and `editEphemeralMessageMedia`, or are uploads forbidden
  there (in which case the payloads' `@[multipart]` annotations are wrong and a
  direct-upload validation hook is missing)? The owning batch for `bot/api.rs`
  should confirm against the official API contract for the exact target version.
- **B2-D07 intent:** is `AnswerGuestQuery` deliberately excluded from default
  parse-mode application (e.g. guest replies should never inherit a bot-wide
  format), or is it an oversight relative to its three sibling result payloads?
- **B2-D06 intent:** is the `!Send + !Sync` nature of `ErasedRequester` an accepted
  documented restriction, or should the erased traits gain `Send + Sync`
  supertraits (breaking for non-thread-safe inner requesters)?
- **B2-D03 completeness:** which methods beyond `set_my_name`/`set_my_settings`
  can change any `BotFullInfo` field (candidates reviewed during this audit:
  `log_out`, `close` — flagged; profile-photo/description methods do not map to
  current `User`/`BotFullInfo` fields)? Is `set_my_settings`' invalidation based
  on a field not present in the current `BotFullInfo`?
- **B2-D04 scope:** is sparse validation an intentional phased rollout driven by
  schema `validation` attributes in the IR (`payloads/codegen.rs:59-63`), and if
  so what is the prioritized list of locally-determinable constraints?
- **B2-D09 intent:** is the unbounded `RetryAfter` retry loop a deliberately
  preserved legacy contract (callers cancel the future to stop), and should
  `Settings` expose an attempt bound?
- **B2-D02 fix direction:** if parse-mode defaults were applied at construction
  time (in the forwarding macros), would the changed semantics for
  entities-set-after-construction be acceptable, or is send-time resolution a
  required contract?
- **`SendPoll` parse-mode pinning:** the test at
  `tests/bot_api_10_4_integration.rs:633` pins explanation-only defaulting while
  `question_parse_mode`/`description_parse_mode`/per-option text modes exist on
  the payload; confirm this remains the intended product behaviour and that the
  `RequesterExt::parse_mode` doc (`adaptors/requester_ext.rs:61-72`) is accurate
  enough ("used during `send_poll`" without qualification).
