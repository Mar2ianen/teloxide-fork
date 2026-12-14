# B2 — Independent adversarial review (`B2-core-payloads-requests.md`, B2-D01…D14)

Reviewer verdicts against **current code**, not the B2 audit base.

- Code reviewed: `60ef6e74` (`origin/next`). The worktree HEAD carries docs-only
  commits on top; `git diff 60ef6e74..HEAD -- crates/` was empty at review time.
- B2 audit base: `00e24f93`. Local branch `next` still points at `00e24f93`
  (stale — both B2-D01 payloads are `JsonRequest` there); `origin/next` and
  `60ef6e74` agree. Several verdicts below are "corrected" solely because the
  rebase changed the code between `00e24f93` and `60ef6e74`.
- Method: re-read of the in-scope files at `60ef6e74`, full re-enumeration of
  the sets B2 sampled (every `MultipartPayload` type vs the `Bot` mapping;
  every payload carrying `InputRichMessage`; every payload with a
  `parse_mode`-family field; `CacheMe` invalidation vs `BotFullInfo` fields),
  and re-execution of the relevant tests (see Verification).
- Verdict vocabulary: **confirmed** = defect stands as written at HEAD;
  **corrected** = a defect stands, but scope, severity, mechanism or cited
  evidence had to be changed; **refuted** = does not stand at HEAD.

## Summary table

| ID | Verdict | Severity after review | Basis (short) |
|---|---|---|---|
| B2-D01 | **corrected** (split) | High for the residual half | ReplaceSticker fixed in `3c3194a7`; EditEphemeralMessageMedia still `JsonRequest` — and the split is *not* justified |
| B2-D02 | confirmed | Medium | `send_ref` deep-clones; send-time semantics are pinned by test, so the obvious fix breaks a contract |
| B2-D03 | corrected | Low (narrowed) | Only `log_out`/`close` lifecycle remains; field audit resolves B2's open question — no other uncached mutator exists |
| B2-D04 | corrected | Low (additive UX, except empty-edit) | 24/205 hooks confirmed, but missing checks surface as server errors, not wire corruption; empty-edit inconsistency is real and has a second sibling |
| B2-D05 | confirmed | Medium | Unbounded recursion in 4 validator families; validation runs before any `stacker` growth; depth cap alone is an incomplete fix (Drop/Clone/Serialize still recursive) |
| B2-D06 | confirmed | Medium | Triple enumeration (2,995 lines) and `!Send + !Sync` erased containers, exactly as reported |
| B2-D07 | confirmed | Low | `AnswerGuestQuery` identity-forwarded, no `VisitParseModes`, no reason/test |
| B2-D08 | confirmed | Low (unreachable today) | Dummy `GetMe` disconnected from the sent request |
| B2-D09 | confirmed | Low | Unbounded `RetryAfter` loop; actor-death direct send also skips retry classification |
| B2-D10 | corrected | Low | Panic sites real, but the headline mechanism is wrong at HEAD: `last_queue_full` is *not* held during the callback; `on_queue_full` is |
| B2-D11 | confirmed | Low | All four sub-items reproduce at HEAD |
| B2-D12 | corrected | Info | Aliases real; B2's `payloads.rs` line refs are wrong at HEAD |
| B2-D13 | corrected | Low | Verbose trace leaks `secret_token` — and also `provider_token` (B2R-03) |
| B2-D14 | confirmed | Low | Deref bound asymmetry real; practical impact near-zero for generated payloads |
| B2R-01 | **new** | High (candidate) | `EditEphemeralMessageText`: rich uploads allowed by validation, sent as JSON, no `MultipartPayload` impl exists — B2's enumeration missed it because it has no `@[multipart]` |
| B2R-02 | **new** | Low | Zero-duration `RetryAfter` → tight unbounded retry loop (amplifies B2-D09) |
| B2R-03 | **new** | Low | Verbose trace also prints `provider_token` (`SendInvoice`, `CreateInvoiceLink`) |

## B2-D01 — corrected (split; coordinator note verified, split evaluated as wrong)

Coordinator's note is exact: at `60ef6e74`/`origin/next`,
`ReplaceStickerInSet` is already `MultipartRequest`
(`crates/teloxide-core/src/bot/api.rs:1357`) while `EditEphemeralMessageMedia`
is still `JsonRequest` (`bot/api.rs:2209`). At the B2 base `00e24f93` both
were `JsonRequest` (verified by `git show`); fix commit `3c3194a7`
("send sticker replacement uploads as multipart") is an ancestor of
`60ef6e74` but not of `00e24f93`, and ships
`crates/teloxide-core/tests/replace_sticker_wire.rs` (3 tests, re-run: PASS,
including exact-binary attachment in both send modes).

**Is the remaining split justified? No.** Evidence that ephemeral-media
uploads are legal and intended, i.e. that `JsonRequest` at `bot/api.rs:2209`
is a residual wiring bug, not a deliberate restriction:

- The payload declares the upload contract:
  `crates/teloxide-core/src/payloads/edit_ephemeral_message_media.rs:8`
  (`@[multipart = media]`), generated from the explicit override
  `crates/teloxide-core/src/codegen/schema_overrides.json:672-675`
  (`"multipart": ["media"]`), and the IR flags the method multipart:
  `crates/teloxide-core/src/codegen/bot_api_ir.json:16244`
  (`"multipart": true` for `editEphemeralMessageMedia`).
- The non-ephemeral sibling is multipart on both sides: manual impl
  `crates/teloxide-core/src/requests/multipart_payload.rs:35-43` and
  `type EditMessageMedia = MultipartRequest<…>` (`bot/api.rs:1131`).
- Nothing forbids the upload locally: the payload has **no** `@[validate]`
  hook (`edit_ephemeral_message_media.rs:7-11`), and the official method
  page checked for this review contains no upload prohibition (contrast
  `sendRichMessageDraft`, whose payload doc states the prohibition
  explicitly at `payloads/send_rich_message_draft.rs:19`).
- A fix flipping exactly this assoc. type (plus a multipart-attach test)
  exists as commit `bbe767ac` ("fix(core): support ephemeral message media
  uploads") — but it is **not** an ancestor of `60ef6e74`; it lives only on
  `remotes/origin/upstream/bot-api-10.3`. The flip was evidently lost in a
  later rewrite/rebase even though the generated `@[multipart]` survived.

Full re-enumeration at HEAD: 24 generated `@[multipart]` payloads
(e.g. `payloads/send_photo.rs:11`) + 8 manual impls
(`requests/multipart_payload.rs:15-117`) = 32 `MultipartPayload` types;
31 map to `MultipartRequest` in `Bot`, exactly 1 (`EditEphemeralMessageMedia`)
maps to `JsonRequest`. Verdict: **corrected** — B2-D01 as written ("both")
is refuted for `ReplaceStickerInSet` at HEAD, **confirmed at High** for
`EditEphemeralMessageMedia` alone. B2's recommended cross-check (assert the
32-type set against the `Bot` mapping) is still missing and would have
caught both the original defect and the lost fix; no such test exists at
HEAD (the multipart tests at `requests/multipart_payload.rs:162-345` cover
other payloads only).

## B2-D02 — confirmed (Medium), with two corrections to B2's framing

Core claim stands verbatim at HEAD: `DefaultParseModeRequest::send_ref`
clones the whole inner request and sends the clone, with `SendRef = Send`
(`crates/teloxide-core/src/adaptors/parse_mode.rs:64-82`, clone at `:81`),
against the contract "expected that calling this method is better than just
cloning requests" (`crates/teloxide-core/src/requests/request.rs:67-76`).

Corrections/strengthenings found by re-checking:

1. **The clone cost for file bytes is overstated; the structural cost is
   real.** `InputFile` memory payloads are `bytes::Bytes`
   (`crates/teloxide-core/src/types/input_file.rs:56`), whose `Clone` is a
   refcount bump, and reader-backed files are a shared `TakeCell`. What
   *is* deep-copied is the payload itself (texts, media lists, markup), and
   reader state is shared between the original and the clone — so a
   parse-mode `send_ref` of a reader-backed multipart payload consumes the
   one-shot reader exactly like `send()` would. The contract violation and
   the `Clone` bounds are unaffected by this correction.
2. **The clone also happens at configuration time**, before the future
   exists — in tension with the laziness note at `requests/request.rs:11-19`
   ("keep it lazy"), not only with the cheaper-than-clone note.
3. **B2's preferred fix direction is contract-breaking as-is.**
   `send()`-time resolution is pinned by
   `crates/teloxide-core/tests/bot_api_10_4_integration.rs:564-591`:
   entities set *after* construction must suppress the default entirely
   (no `parse_mode` key on the wire). Applying the default in the
   forwarding macro (`parse_mode.rs:112-119`) would leave
   `parse_mode = Some(default)` set when later setters add entities.
   B2 did flag "needs a deliberate decision"; the review strengthens this
   to: the test is an existing pinned contract, so the fix needs interior
   shared state or an explicit contract change, not a macro tweak.
4. Bounds detail confirmed and broadened: the 36 `Clone` bounds sit on the
   whole `Requester` impl (`parse_mode.rs:139-178`, wrapped list at
   `:181-219`), so an inner requester with even one non-`Clone` request
   type cannot use `DefaultParseMode` at all. `.erase().parse_mode()` indeed
   fails (`ErasedRequest` has no `Clone` impl,
   `crates/teloxide-core/src/adaptors/erased.rs:47-49`), while
   `.parse_mode().erase()` works and is the order the integration test pins
   (`tests/bot_api_10_4_integration.rs:304-310`). Undocumented on
   `RequesterExt::parse_mode` (`adaptors/requester_ext.rs:61-80` lists
   methods but no stacking constraint).
5. Test-coverage correction to B2: there *is* one `send_ref` parse-mode
   case at HEAD (`capture_send_ref` for checklist,
   `tests/bot_api_10_4_integration.rs:698`), so "none for the send_ref
   clone path" is too strong — but it asserts wire output only, not the
   clone/erase-order behaviour.

## B2-D03 — corrected (Low; B2's open question resolved against HEAD types)

Confirmed core: only `set_my_settings` and `set_my_name` are wired through
`InvalidateMeRequest` (`crates/teloxide-core/src/adaptors/cache_me.rs:121-131`);
`log_out`/`close` forward plainly (`cache_me.rs:133-135`) despite the
"Self-mutating methods invalidate the cache" claim (`cache_me.rs:50-56`).

Corrections from a field-level audit B2 left open — which methods can
actually change the cached value? `Me` is `BotFullInfo`
(`crates/teloxide-core/src/types/bot_full_info.rs:112-113`) with fields at
`:13-64` (flattened `User` at `types/user.rs:11-39` plus
`can_join_groups`, `supports_inline_queries`, `inline_query_placeholder`,
`can_connect_to_business`, `has_topics_enabled`, …). Against that list:

- `set_my_settings` maps field-for-field
  (`payloads/set_my_settings.rs:16,26,40` — `supports_inline_queries`,
  `can_join_groups`, `has_topics_enabled`, …): correctly wired.
- `set_my_name` changes `User.first_name`: correctly wired.
- `set_my_description`/`set_my_short_description`/`set_my_profile_photo`/
  `remove_my_profile_photo`/`set_my_commands`/`set_my_default_administrator_rights`
  map to **no** `BotFullInfo` field in this version (descriptions are not
  part of `getMe`'s type; `User` has no photo field): no invalidation needed
  for cache correctness.
- `log_out`/`close` are lifecycle, not field, mutations: the cached `Me`
  stays servable locally after the credential is revoked. That is the
  whole residual defect — rare path, same-process clones only.

Severity Medium → **Low**, and B2's recommendation narrows to wiring
`log_out`/`close` (plus a test); the "audit remaining self-mutators"
work item is done by this review with a negative result.

## B2-D04 — corrected (Low; counting confirmed, impact/mechanism adjusted)

Counts reproduce at HEAD: exactly 24 payloads carry `@[validate = …]`
(13× `validate_ephemeral_send_target`, e.g. `payloads/send_message.rs:12`;
11 others), 181 rely on the macro's keyboard-field check alone
(`crates/teloxide-core/src/local_macros.rs:223-247` →
`requests/validation.rs:922-940`), and documented numeric/length
constraints (e.g. `SendMessage.text` 1–4096 at `payloads/send_message.rs:19`)
are unchecked locally.

Corrections:

1. **Severity.** Missing local checks degrade to server errors; they do
   not corrupt the wire. The validation trait itself disclaims guarantees
   (`requests/validation.rs:201-206`: success does not imply Telegram
   acceptance; checks must be value-determinable). Sparse, hook-driven
   coverage reads as a phased rollout (`codegen/schema_overrides.json`
   `validation` keys), so Medium overstates a general UX gap. **Low**,
   except item 2.
2. **Empty-edit inconsistency is real and has two instances, not one.**
   `validate_edit_message_text` returns `Ok` when `rich_message` is `None`
   regardless of `text` (`requests/validation.rs:849-855`), and
   `validate_edit_message_text_inline` does the identical thing
   (`validation.rs:857-863`, missed by B2). Both payloads serialize `text`
   with `skip_serializing_if = "String::is_empty"`
   (`payloads/edit_message_text.rs:27-28`,
   `payloads/edit_message_text_inline.rs:23-24`), so empty-text/no-rich
   sends no text at all. The ephemeral sibling does it correctly
   (`validate_edit_ephemeral_message_text`, `validation.rs:835-840`:
   text-or-rich required) — the inconsistency, not the general coverage
   gap, is the actionable defect.

## B2-D05 — confirmed (Medium), fix recommendation incomplete

Unbounded recursion confirmed at HEAD, no depth parameter anywhere in
`requests/validation.rs` (`grep depth` — no hits). Recursive families:
`validate_blocks`/`validate_block` (`validation.rs:360-530`; `List` at
`:393-405`, `Blockquote`/`Collage`/`Slideshow`/`Details`/
`ExpandableBlockquote` at `:406-491`), `validate_rich_text_at` +
`validate_nested_rich_text` (`:573-681`; `List` self-recursion at
`:582-588`), `validate_buttons` (`:990-…`, via `:477`), and —
**not cited by B2** — `validate_rich_button_label` (`:1103-1131`), which
recurses over `List`/`DateTime` with a cloned path per level. Call order
confirms B2: in `bot.rs` every execute path validates first
(`crates/teloxide-core/src/bot.rs:260,300,333`) and only the JSON path
then grows the stack for serialization (`bot.rs:262`,
`stacker::maybe_grow(256KB, 1MB, …)`); the multipart path goes straight
to `serde_multipart::to_form` (`crates/teloxide-core/src/serde_multipart/mod.rs:29-39`)
with no growth wrapper, and `validate` itself is never wrapped.

Two adversarial amendments:

1. **A validation depth cap is necessary but not sufficient.** `Clone`,
   derived `Serialize` (multipart path), and `Drop` of a deeply nested
   `InputRichMessage`/`RichText` are themselves recursive in Rust; a
   value deep enough to overflow validation can overflow on drop after a
   clean `Err` return. (JSON serialization is protected by `stacker`;
   drop is not.) The complete fix needs a documented max depth enforced
   at construction/deserialization boundaries, not only in `validate`.
2. `validate_optional_caption` clones the whole field path per caption
   (`validation.rs:567`), as do `validate_photo`/`validate_video`
   (`:741,751`) — path copying is O(depth) per node on top of the
   recursion. Minor, but it means deep values are quadratic before they
   are fatal.

Threat-model note supporting Medium rather than High: depth is program-
constructed (serde_json parsing caps nesting at 128), so this is a
footgun/abort in-process, not a remote-input crash. Deep-nesting probe:
NOT RUN for this review (code-structure evidence only); B2's test
evidence was re-run for the surrounding suites (see Verification).

## B2-D06 — confirmed (Medium)

All three sub-claims reproduce exactly at HEAD
(`crates/teloxide-core/src/adaptors/erased.rs`, 2,995 lines):

- Triple enumeration: `requester_forward!` list (`:190-397`), hand-written
  `ErasableRequester` trait (`:401-1458`), blanket impl (`:1459-2995`).
- Name-based conversion: `fwd_erased!(@convert …)` dispatches on parameter
  *names* (`:141-182`; `into_iter().collect()` for `media`/`options`/
  `results`/`prices`/… at `:146-178`, catch-all `.into()` at `:179-181`).
  Adversarial check: no live mis-conversion found — every arm is
  type-checked against the inner signature at the blanket-impl call sites,
  so the risk is maintenance brittleness (a future method whose arg named
  e.g. `options` is not an `IntoIterator`), not a current wrong wire.
- `!Send + !Sync`: `Arc<dyn ErasableRequester<'a, Err = E> + 'a>` with no
  `Send`/`Sync` supertrait (`:14-16`; trait at `:401-403` bounds only
  `Err`), and `Box<dyn ErasableRequest<…> + 'a>` likewise (`:47-49`, trait
  at `:110-116`). `ErasedRequester::new` (`:24-29`) and
  `RequesterExt::erase` (`adaptors/requester_ext.rs:23-30`) impose no
  `B: Send + Sync`. The futures themselves *are* `Send`
  (`BoxFuture` at `:80-82`, `Request::Send: Future + Send` at
  `requests/request.rs:31`), so the restriction is purely the containers:
  an erased bot cannot be moved to or shared across threads even when the
  inner `Bot` can. Note the irony B2 missed: `ErasedRequester` is
  hand-implemented `Clone` (`:39-43`, `Arc::clone`) — a clonable handle
  that still cannot leave the thread. No `#[cfg(test)]` module exists in
  the file at HEAD.

## B2-D07 — confirmed (Low)

`answer_guest_query` sits in the identity-forward list
(`crates/teloxide-core/src/adaptors/parse_mode.rs:349`), there is no
`VisitParseModes` impl for `AnswerGuestQuery` (siblings at `:461-479`:
`AnswerInlineQuery`, `AnswerWebAppQuery`, `SavePreparedInlineMessage`),
while its payload carries the identical `result: InlineQueryResult`
(`crates/teloxide-core/src/payloads/answer_guest_query.rs:19`) that the
siblings' `visit_parse_modes_in_inline_query_result` handles
(`parse_mode.rs:545-609`). No test pins the exclusion (grep of
`tests/` for `AnswerGuestQuery` + parse-mode: none). Intent (deliberate
guest-reply isolation vs oversight) remains undocumented either way —
confirmed as stated.

## B2-D08 — confirmed (Low, unreachable today)

`CachedMeRequest` stores a disconnected dummy:
`CachedMeRequest(self.bot.get_me(), …, GetMe::new())`
(`crates/teloxide-core/src/adaptors/cache_me.rs:118`),
struct tuple field 2 at `:347`, and `HasPayload` serves the dummy
(`:378-388`) while `send`/`send_ref` execute the inner request's own
payload (`:357-375`). Contract: `requests/has_payload.rs:26-30`.
Unreachable only because `GetMe` is fieldless today
(`crates/teloxide-core/src/payloads/get_me.rs:12-14`, empty `impl_payload!`
body); the first future `GetMe` field silently breaks `CacheMe` uniquely
— every other adaptor delegates (`InvalidateMeRequest` at
`cache_me.rs:442-452`, `TraceRequest` at `adaptors/trace.rs:371-384`,
`CompatRequest` at `adaptors/throttle_compat/request.rs:68-78`,
`DefaultParseModeRequest` at `adaptors/parse_mode.rs:97-110`). Confirmed.

## B2-D09 — confirmed (Low), with an unreported twist

Unbounded retry confirmed: `loop` at
`crates/teloxide-core/src/adaptors/throttle_compat/request.rs:175`,
`retry` defaults to `true` (`crates/teloxide-core/src/adaptors/throttle/settings.rs:94`),
retry path sleeps until the freeze deadline and re-queues with no attempt
counter (`request.rs:271-279`), `RetryAfter` classification at
`:284-307`. Actor-death direct send at `:210-219` and `:246-255`:
B2 said "only a log line" — it is `log::error!` (level is fine) but names
neither method, chat, nor payload, so it is not actionable in logs.
**Twist B2 missed:** both direct-send fallbacks `return request.send_once().await`
immediately — even with `retry = true` and a `RetryAfter` outcome, the
request is *not* retried or frozen once the actor is dead; the fallback
bypasses the whole classification in `finish_attempt`. Documented
legacy-compat behaviour (`adaptors/throttle_compat.rs:31-44` contract),
so Low stands.

## B2-D10 — corrected (Low; headline mechanism refuted at HEAD)

Panic sites reproduce, but B2's central mechanism does not:

- **Refuted sub-claim:** "`notify_queue_full` holds the `last_queue_full`
  mutex while invoking the user closure." At HEAD the timestamp lock is
  scoped and dropped *before* the callback
  (`crates/teloxide-core/src/adaptors/throttle_compat.rs:431-441`, with an
  explicit comment at `:424-430`). What *is* held during invocation is the
  **other** mutex: `(state.on_queue_full.lock().unwrap())(pending)`
  (`throttle_compat.rs:444`) — the temporary guard lives for the call
  expression. A panicking factory therefore poisons `on_queue_full` only,
  and the next `notify_queue_full` panics at `:444` inside the send path
  (`throttle_compat/request.rs:233-234`). The cascade exists; B2 named the
  wrong mutex and missed that the spawned future itself (`:445`) runs
  outside any lock, so only a panicking *factory* (not a panicking async
  body) cascades.
- Confirmed: `CacheMe` `RwLock::unwrap()` ×4 (`cache_me.rs:90,360,369,516`)
  — but poisoning requires a panic while holding the lock, and both write
  sections are a bare assignment/clone (`:90-93`, `:515-516`), so the
  practical risk is lower than B2 implies.
- Confirmed: `limits()` panics on actor death — documented intentional
  legacy (`throttle_compat.rs:389-396`); `with_settings` panics on invalid
  limits (`:324-325`) while `set_limits` logs and keeps old limits
  (`:412-417`) — the asymmetry B2 flagged is real; semaphore
  `expect("the pending-slots semaphore is never closed")`
  (`throttle_compat/request.rs:181-186`) — the semaphore is never closed
  anywhere in the file, so this is a benign invariant assertion.

Verdict corrected, severity Low retained.

## B2-D11 — confirmed (Low)

All four sub-items reproduce at HEAD:

- `Either` half-feature: live `HasPayload for Either`
  (`crates/teloxide-core/src/requests/has_payload.rs:58-72`) vs commented-out
  `Request` impl (`crates/teloxide-core/src/requests/request.rs:105-131`)
  and `Requester` impl (`crates/teloxide-core/src/requests/requester.rs:2226-2246`).
- `vecrem` declared legacy no-op with zero `cfg` uses:
  `crates/teloxide-core/Cargo.toml:42-43`; `grep -rn vecrem crates/teloxide-core/src`
  — no hits.
- Stale count: doc says "25 message-send methods"
  (`crates/teloxide-core/src/adaptors/throttle_compat.rs:10-11`); the
  allowlist at `adaptors/throttle_compat/requester_impl.rs:121-149`
  contains 27 entries (counted: `send_message` … `send_game`).
- `Payload::validate` doc ("use this default unless…")
  (`crates/teloxide-core/src/requests/payload.rs:47-53`) vs the macro,
  which always installs the keyboard-checking override in both arms
  (`crates/teloxide-core/src/local_macros.rs:223-247`) — generated
  payloads never actually use the `Ok(())` default.

## B2-D12 — corrected (Info; evidence lines wrong at HEAD)

Alias duplication is real: `GetChatMemberCount`/`GetChatMembersCount`
have identical fields (`chat_id: Recipient`) and output (`u32`), differing
only in doc text (`payloads/get_chat_member_count.rs:10-14` vs
`payloads/get_chat_members_count.rs:10-14`); `KickChatMember`/
`BanChatMember` likewise (`payloads/kick_chat_member.rs:13-25` vs
`payloads/ban_chat_member.rs:13-25` — fields/output `True` identical,
docs differ). B2's cited `payloads.rs:93,95` are wrong at HEAD; the
re-exports are at `crates/teloxide-core/src/payloads.rs:324-325`
(count pair), `:237` (`BanChatMember`), `:363` (`KickChatMember`), with
`Bot` assoc. types at `bot/api.rs:365,374,688,697`. Info-only as B2
concluded; no code change recommended.

## B2-D13 — corrected (Low; scope extended by B2R-03)

Confirmed: verbose request tracing prints the full payload `Debug`
(`crates/teloxide-core/src/adaptors/trace.rs:343-348`, gated on
`TRACE_REQUESTS_VERBOSE` at `:343`), which includes
`SetWebhook.secret_token` (`crates/teloxide-core/src/payloads/set_webhook.rs:37-38`).
Mitigations B2 noted hold: opt-in, `log::trace!` level, and `InputFile`
`Debug` is non-verbose by default (`crates/teloxide-core/src/types/input_file.rs:291-302`
— `Bytes` payload printed only under `{:#?}`). Correction is scope only:
B2 named one secret field; there are three (see B2R-03). Response-side
verbose logging (`trace.rs:359-362`) prints full `Output`/`Err` `Debug`
— checked, no credential-bearing response type identified for `getMe`-class
outputs, so no additional exposure claimed there.

## B2-D14 — confirmed (Low)

Asymmetry exact at HEAD: `MultipartRequest` `Deref`/`DerefMut` require
`P: 'static + Payload + MultipartPayload, P::Output: DeserializeOwned`
(`crates/teloxide-core/src/requests/multipart.rs:84-106`) while
`JsonRequest` requires only `P: Payload + Serialize`
(`crates/teloxide-core/src/requests/json.rs:83-95`); setters via
`HasPayload` need only `P: Payload` in both cases (`multipart.rs:69-82`,
`json.rs:68-81`). One refinement B2 omitted: the asymmetry runs both
ways — the JSON `Deref` demands `Serialize` (which multipart's does not),
so neither bound set contains the other. Practical impact confirmed
near-zero: all 205 generated payloads derive `Serialize` and their
`Bot` assoc. types already enforce the multipart bounds at the
`Request` impl (`multipart.rs:28-41`); only hand-constructed
`MultipartRequest<CustomPayload>` with an exotic `Output` can notice.

## Missed by B2

### B2R-01 — High (candidate): `EditEphemeralMessageText` rich uploads are dangling, and unfixable by the user

B2 enumerated the mismatch class as "payloads with a `MultipartPayload`
impl mapped to `JsonRequest`" (D01). Re-enumerating by *upload-allowed
content* instead of by impl finds a second, worse instance that B2's
method structurally cannot see:

| Payload | `Bot` type | Uploads allowed by validation? | Verdict |
|---|---|---|---|
| `EditMessageText` | `MultipartRequest` (`bot/api.rs:1072`), `@[multipart = rich_message]` (`payloads/edit_message_text.rs:11`) | Yes (`Edit` context, catch-all `true` at `requests/validation.rs:795`) | correct |
| `EditEphemeralMessageText` | **`JsonRequest` (`bot/api.rs:2188`)**, no `@[multipart]` (only `@[validate]` at `payloads/edit_ephemeral_message_text.rs:11`); `rich_message: InputRichMessage` at `:33` | **Yes** (`EphemeralEdit` also catch-all `true`, `validation.rs:795`) | **broken (candidate)** |
| `EditMessageTextInline` | `JsonRequest` (`bot/api.rs:1090`) | No — `FileId \| Url` only (`validation.rs:791-794`) | correct |
| `SendRichMessageDraft` | `JsonRequest` (`bot/api.rs:2297`) | No — `FileId` only (`validation.rs:788-789`); doc: "Direct upload … isn't supported" (`payloads/send_rich_message_draft.rs:19`) | correct |
| `SendRichMessage` | `MultipartRequest` (`bot/api.rs:2291`) | Yes (`Send` context) | correct |

For `EditEphemeralMessageText` the IR also flags multipart
(`crates/teloxide-core/src/codegen/bot_api_ir.json:16144`,
`"multipart": true`) but the schema override carries no `multipart` key
(`crates/teloxide-core/src/codegen/schema_overrides.json:701-718`), so
codegen emits no `MultipartPayload` impl at all. Consequences, each
stronger than D01's residual half:

1. A rich message with a memory/file-backed attachment passes validation
   (`EphemeralEdit` allows every source kind) and serializes over JSON
   with a dangling `attach://` id and no multipart part — same failure
   mode as D01, through `bot.edit_ephemeral_message_text(…).rich_message(…)`.
2. **No user workaround exists in the typed API:** unlike
   `EditEphemeralMessageMedia` (whose generated impl lets a user hand-build
   `MultipartRequest::new(bot, payload)`), there is no
   `MultipartPayload` impl for `EditEphemeralMessageText` to build one with.
3. The official `editEphemeralMessageText` page (checked for this review)
   lists `rich_message: InputRichMessage` with no upload prohibition,
   mirroring `editMessageText`.

Confidence caveat, stated plainly: server acceptance of multipart for
this method is *inferred* from the IR flag, the sibling method, and the
absence of any prohibition — not live-tested against Telegram. That is
the same evidentiary position as D01's residual half before commit
`bbe767ac`. Fix shape: add `"multipart": ["rich_message"]` to the
`editEphemeralMessageText` override (regenerating the payload, per
`crates/teloxide-core/AGENTS.md` codegen ownership), flip
`bot/api.rs:2188` to `MultipartRequest`, and add a wire test mirroring
`tests/replace_sticker_wire.rs`. Severity High if confirmed server-side,
because the typed API offers no alternative path for the payload's own
documented `rich_message` field.

### B2R-02 — Low: zero-duration `RetryAfter` spins the unbounded retry loop

`finish_attempt` accepts any `Seconds` from
`AsResponseParameters::retry_after`
(`crates/teloxide-core/src/errors.rs:174-179`) with no floor:
`Some(seconds)` → `duration = seconds.duration()`, retry at
`observed_at + duration` (`throttle_compat/request.rs:291-300`), and the
retry loop sleeps `sleep_until(until)` (`:276`) — for `retry_after = 0`
that is an immediate re-enqueue-and-resend, forever (D09 has no attempt
cap). Each iteration still costs an HTTP round trip and a scheduler
grant, so this is a hammering/rate-abuse amplifier rather than a CPU
spin; Telegram normally sends ≥1s. Fix: floor the retry sleep (e.g.
max(duration, 1s)) or treat 0 as terminal. Missed by B2 because D09
discusses duration growth, never a zero floor.

### B2R-03 — Low: verbose trace also prints `provider_token`

Extends D13: the two other secret-bearing payload fields in the scope are
`SendInvoice.provider_token` (`crates/teloxide-core/src/payloads/send_invoice.rs:44`)
and `CreateInvoiceLink.provider_token`
(`crates/teloxide-core/src/payloads/create_invoice_link.rs:36`), both
printed by the same `{:?}` at `crates/teloxide-core/src/adaptors/trace.rs:344-348`
under `TRACE_REQUESTS_VERBOSE`. A redaction fix scoped to `SetWebhook`
alone (B2's wording) would leave these. Enumeration method: grep of all
payload files for `secret`/`provider_token` fields — exactly these three.

## Checked and not defects (adversarial negatives)

- **`@convert` name dispatch (D06 area):** no live mis-conversion; all
  arms type-check against inner signatures (`erased.rs:146-181` vs call
  sites from `:1459`). Maintenance risk only.
- **Other `HasPayload` dummies:** none — `Trace`/`ThrottleCompat`/
  `DefaultParseMode`/`Erased`/`InvalidateMe` all delegate to the inner
  request (lines in B2-D08); `CachedMeRequest` is the sole dummy.
- **Parse-mode coverage beyond D07:** re-enumeration of every payload file
  containing a `parse_mode`-family field shows all direct-field payloads
  are in the wrapped list (`parse_mode.rs:181-219`); `SendPoll`'s
  explanation-only coverage remains the deliberate, test-pinned behaviour
  (`tests/bot_api_10_4_integration.rs:713-716` asserts
  `question_parse_mode`/`description_parse_mode` stay unset). `AnswerGuestQuery`
  (B2-D07) is the only indirect miss.
- **CacheMe mutators beyond D03:** field audit in B2-D03 — no other
  `set_my_*` method maps to a `BotFullInfo` field.
- **Throttle allowlist vs drafts:** `send_message_draft`/
  `send_rich_message_draft` absence from the 27-method list
  (`throttle_compat/requester_impl.rs:121-149`) matches the documented
  historical set; no defect claimed.

## Verification executed (this review, `60ef6e74` code)

All with `TMPDIR=<wt>/target/tmp`:

- `cargo test -p teloxide-core --features full --lib -- validation multipart_payload cache_me`
  → **PASS** (39 passed, 0 failed).
- `cargo test -p teloxide-core --features full --test replace_sticker_wire`
  → **PASS** (3 passed — the `3c3194a7` fix's wire test, incl. both send modes).
- `cargo test -p teloxide-core --features full --lib -- codegen_payloads codegen_requester_methods`
  → **PASS** (2 passed — generation drift checks; the `Bot` Json/Multipart
  mapping in `bot/api.rs` is hand-maintained and *not* covered by them,
  which is precisely how B2-D01/B2R-01 survive).
- Deep-recursion overflow probe for B2-D05: **NOT RUN** (verdict rests on
  call-graph structure + absence of any depth bound; frame-size/depth
  threshold not measured).
- `ErasedRequester` `!Send/!Sync` compile probe: **NOT RUN** as a
  compile test (verdict rests on the trait-object bounds at
  `erased.rs:14-16,47-49,401-403` — `dyn` without `Send`/`Sync`
  supertraits is `!Send + !Sync` by the language rules).
- Official Telegram method pages fetched for this review:
  `editEphemeralMessageMedia`, `editEphemeralMessageText` — neither
  contains an upload prohibition.

## Bottom line

Of B2-D01…D14: **8 confirmed as written** (D02, D05, D06, D07, D08, D09,
D11, D14), **6 corrected**
(D01 split by the rebase, D03 narrowed by field audit, D04
severity/mechanism, D10 wrong-mutex mechanism, D12 evidence lines,
D13 scope), **0 fully refuted** — every defect B2 reported has a real
residual at HEAD, though D01's `ReplaceStickerInSet` half and D10's
`last_queue_full` half are refuted as stated. The rebase to `60ef6e74`
fixed exactly one of the two D01 payloads (`3c3194a7`) and silently lost
an unmerged fix for the other (`bbe767ac`, still only on
`upstream/bot-api-10.3`); the split is not justified by any local
evidence. B2's enumeration method (by declared `MultipartPayload` impl)
missed **B2R-01** (`EditEphemeralMessageText`, High candidate, no user
workaround), and the smaller **B2R-02** (zero-`RetryAfter` tight loop)
and **B2R-03** (`provider_token` in verbose trace). Priority order for
fixes: B2R-01 + D01-residual (one mapping assertion test over all
upload-capable payloads would close the whole class), then D05
(depth bound incl. construction/drop story), D02 (send-time parse-mode
without clone — needs a contract decision, test at
`bot_api_10_4_integration.rs:564-591` is the constraint), D06
(`Send + Sync` erased traits or documented restriction).
