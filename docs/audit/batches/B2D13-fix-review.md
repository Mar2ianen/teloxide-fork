# B2-D13 / B2R-03 — review of fix commit 6e27e1f7

Reviewed commit `6e27e1f72af82fc9cf55024489e702fe79bf46c3`
("fix(core): B2-D13+B2R-03 redact secret_token/provider_token in verbose trace"):
`redact_secret_tokens`/`redact_field` in
`crates/teloxide-core/src/adaptors/trace.rs`, applied to verbose
request/response formatting. Candidates:
`docs/audit/candidates.md` B2-D13, B2R-03.

## Verdict

**accept-with-notes**

The commit correctly and completely resolves B2-D13 and B2R-03 as
scoped (the `secret_token` / `provider_token` request-payload fields
in verbose trace output): the scan is sound on every realistic
`Debug` shape, both verbose paths are covered, non-verbose paths are
unchanged, and the identity mutant is killed by both committed
tests. One residual note (F4.3, recommended follow-up candidate, not
blocking): verbose *responses* can still carry bearer credentials
that have no `secret_token:`/`provider_token:` field name to match —
the managed-bot-token `String` outputs and invite links. That leak
class pre-dates this commit and is outside the two named defects;
the commit's "only credential-shaped fields" claim is accurate for
request-payload fields but should not be read as covering all
verbose output.

## Findings

### F1. Scan correctness — verified (no defect)

`redact_field` searches `<field>:`, then requires the first `"` after
the colon to be preceded only by whitespace or `Some(`, then scans
the string body honouring backslash escapes and replaces the body
with `<redacted>`. Reviewer-added temporary tests (3 tests, run and
then reverted; see Test runs) confirmed:

- **`None` does not eat the next field.** `secret_token: None,
  url: "https://x"` passes through unchanged (also pinned by the
  committed test). The first quote after the needle is the URL's;
  the intervening text trims to `None, url:` — neither empty nor
  `Some(` — so the match is rejected. Mixed cases verified:
  `provider_token: None, secret_token: Some("s")` and
  `secret_token: None, provider_token: "p"` redact only the `Some`
  field.
- **Escaped quotes/backslashes.** Secrets ending in an escaped
  backslash (`Some("a\\")`) or escaped quote (`Some("a\"")`) are
  fully redacted with trailing text preserved; the skip-next-char
  escape handling (`\` consumed together with the following char,
  via `char_indices`) matches `Debug` string escaping. `\u{1f600}`
  escapes and multibyte content (`héllo🔑`, trailing `ünï`) are
  handled: all slicing points are ASCII delimiters found by
  `find`/`char_indices`, so no char-boundary panics.
- **Multiple occurrences** (same field and cross-field) are all
  redacted; the committed test pins same-field multiplicity.
- **Quote-less values terminate.** `secret_token: 42, url: "x"`,
  `secret_token: 42`, and a bare trailing `secret_token:` all pass
  through unchanged and terminate. Progress is guaranteed: every
  rejected match advances `rest` past the needle, so no infinite
  loop is possible.
- **Unterminated string** (`secret_token: Some("abc`, and with a
  trailing backslash) exits without panic and preserves the tail
  verbatim. Note the fail-open direction: the unterminated tail is
  emitted unredacted. This is unreachable in the real call sites —
  the input is `format!("{:?}", payload/response)`, and Rust
  `Debug` for strings always emits a terminated, escaped literal —
  and the function is private and log-only. Recorded as info, not a
  defect of this fix.
- Empty secret (`Some("")` → `Some("<redacted>")`) and tight
  spacing (`secret_token:"x"`, `secret_token:Some("x")`) work.

### F2. False positives / false negatives / cross-pass interaction

- **Over-redaction is the safe direction where it occurs.** On raw
  strings, literal user text `secret_token: Some("fake")` and even
  substring field names (`my_secret_token: Some("x")`) are redacted.
  Acceptable for log-only best-effort redaction.
- **In the real `Debug` domain, embedded user-text patterns do not
  even trigger — and are not corrupted.** A message text value
  containing `secret_token: Some("fake")` appears in `Debug` output
  with the inner quotes escaped (`Some(\"fake\")`); the pre-quote
  text then contains a backslash (`Some(\`), the match is rejected,
  and the string is preserved byte-for-byte (verified with
  `format!("{:?}", "say secret_token: Some(\"fake\") hi")` and the
  plain-quote variant `secret_token: "fake"`). Rejection advances
  only past the needle and reconstruction preserves all other bytes.
- **Combinatorial two-pass leak — none in the `Debug` domain.**
  `"secret_token"` is redacted first, then `"provider_token"`.
  Verified with derived-`Debug` structs whose *values* embed the
  other field's pattern:
  `provider_token = "AAA secret_token: Some(\"INNER\") BBB"`,
  the reverse for `secret_token`, and a struct carrying both fields
  with cross-embedded patterns. In all cases the output contains
  none of the embedded markers or affixes (`AAA`/`BBB`, `INNER`,
  `S1/S2`, `P1/P2`, …): the inner pattern's quotes are
  `Debug`-escaped so the first pass rejects it without disturbing
  the outer string, and the owning field's pass then scans the
  whole outer body (skipping escaped quotes) and replaces it
  entirely.
- **Known shape limitation (info).** A hypothetical non-`Some(`
  wrapper such as `secret_token: SomeOther("x")` passes through
  unredacted (verified). No real payload type has such a shape:
  `secret_token` and both `provider_token` fields are
  `String`/`Option<String>`, whose `Debug` is exactly `"..."`
  or `Some("...")`.

### F3. Coverage of paths — both verbose paths, non-verbose unchanged

- Request verbose (`trace.rs:412-417`) and response verbose
  (`trace.rs:428-434`) both format through
  `redact_secret_tokens(&format!("{:?}", ...))`. These are the only
  two `TRACE_*_VERBOSE` sites in the crate (`grep` over `crates/`).
- The diff touches only the two verbose arms plus the new helpers
  and tests. Non-verbose arms are unchanged: requests log only the
  method name (`trace.rs:418-420`), responses only the method name
  (`trace.rs:436-437`); neither formats the payload/response at all.
- The `{:?}` → `{}` change with a pre-formatted string is safe:
  braces inside payload text are a format *argument*, not the
  format string.

### F4. Credential-field completeness audit

1. **Request-payload fields: claim holds.** Grep of
   `crates/teloxide-core/src/payloads/` for
   `secret|token|password` (and a workspace grep for `_token:` /
   `secret` / `password` field declarations) finds exactly:
   `secret_token` (`payloads/set_webhook.rs:38`), `provider_token`
   (`payloads/send_invoice.rs:44`, `payloads/create_invoice_link.rs:36`).
   No password-shaped payload fields exist.
2. **Nested occurrence covered anyway.** A broader grep finds one
   more `provider_token`: `types/input_message_content.rs:502`
   (`InputInvoiceMessageContent`, reachable nested inside payloads
   via `InputMessageContent`). Because the redactor is field-name
   based over the whole formatted `Debug` string (not
   payload-aware), the nested `provider_token: Some("...")` is
   redacted wherever it appears. Correct by construction; the
   fake-struct tests in F2 exercise the equivalent shape.
3. **Residual (follow-up recommended, not blocking): verbose
   *responses* can carry credentials with no matching field name.**
   - `GetManagedBotToken` and `ReplaceManagedBotToken`
     (`payloads/get_managed_bot_token.rs:10`,
     `payloads/replace_managed_bot_token.rs:10`) return `=> String`
     — a full bot token. Both are forwarded by `Trace`
     (`trace.rs:278-279`), so `TRACE_RESPONSES_VERBOSE` prints
     `Ok("<token>")`. Reviewer-verified pass-through:
     `redact_secret_tokens(r#"Ok("123456:ABC-token")"#)` is
     unchanged.
   - Invite links: `ExportChatInviteLink` returns `=> String`;
     `CreateChatInviteLink`/`EditChatInviteLink` return
     `ChatInviteLink { invite_link: "..." }`
     (`types/chat_invite_link.rs:12`). `invite_link:` is not
     redacted (verified pass-through). Sensitivity is lower than a
     bot token (a shareable join URL) but it is a bearer credential
     by design.
   - `CreateInvoiceLink` returns an invoice URL `String`
     (shareable link; lower sensitivity, noted for completeness).
   - Out of scope/exotic: `EncryptedCredentials.secret`
     (`types/encrypted_credentials.rs:31`) is reachable only via
     `PassportData` inside a `Message` kind; no payload returns it
     as `Output`. A webhook URL with embedded userinfo would expose
     `Url`'s `password:` in `Debug`; not a payload credential field.
   
   Recommendation: open a follow-up candidate to redact verbose
   responses by request name for the token-returning methods (the
   response closure already has `R::Payload::NAME` available) and
   to decide an `invite_link` policy. This does not block
   B2-D13/B2R-03, whose repros are the request fields named above.

### F5. Committed tests

The two committed tests pin `Some`/plain/`None` (with a following
quoted `url`), escaped quote/backslash, multi-occurrence,
`provider_token`, and a realistic `SetWebhook` payload `Debug`.
Adequate for the fix. Optional (non-blocking): promote the
reviewer's `None`-then-`Some` cross-field and combinatorial
embedded-pattern cases into the committed suite.

## Test runs

All cargo invocations with `TMPDIR=$PWD/target/tmp`.

- Baseline (pre-mutation): `cargo test -p teloxide-core --features
  trace_adaptor --lib adaptors::trace` — **2 passed**.
- Reviewer adversarial tests: temporarily added 3 tests to
  `trace.rs` (`temp_adversarial_edges` — None/next-field, escape-at-
  end, `\u{...}`, multibyte, quote-less values, EOF needle,
  unterminated strings, empty/tight spacing, raw over-redaction,
  `Debug`-escaped user text, `SomeOther` shape;
  `temp_adversarial_combinatorial_debug` — cross-embedded
  field-pattern values via derived `Debug`; 
  `temp_adversarial_residual_shapes` — bare `Ok("...token...")`
  and `invite_link:` pass-through) —
  **5 passed** (2 committed + 3 temporary). Temporary tests then
  fully reverted.
- Identity mutant: `redact_secret_tokens` replaced with
  `debug.to_string()` — **both committed tests FAILED**
  (`secret_token_values_are_redacted_in_debug_output`,
  `set_webhook_payload_debug_is_redacted`). Mutant killed as claimed.
- Restoration: `crates/teloxide-core/src/adaptors/trace.rs` restored
  by `git checkout`; sha256
  `98c444038d11a2d896d7b08e48fed0335f83a86fe4c3ba2c684dbb62d2fef03a`
  identical before mutation, after adversarial-test revert, and
  after mutant revert. `dispatcher.rs` not touched; parallel-tree
  changes elsewhere untouched.
- Full suite: `TMPDIR=$PWD/target/tmp cargo test -p teloxide-core
  --features trace_adaptor --lib` — **770 passed, 0 failed,
  3 ignored**.
- Clippy: `cargo clippy -p teloxide-core --features trace_adaptor
  --lib -- -D warnings` — **clean**; also `--all-targets` — **clean**.
