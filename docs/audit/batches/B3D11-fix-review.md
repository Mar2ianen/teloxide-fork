# B3-D11 — review of fix commit 0abcac9d

Reviewed commit `0abcac9d29c6888526765db63364f5174f9c161b`
("fix(core): B3-D11 token redaction choke point for download streams +
generalized hide_token"): terminal `hide_token` map in the free
`net::download_file_stream` plus generalized `redact_bot_token_in_path`
in `crates/teloxide-core/src/errors.rs`. Context:
`docs/audit/candidates.md` B3-D11 and
`docs/audit/batches/B3-core-net-bot-outbound.md` §B3-D11 (hide_token only
in the `From<reqwest::Error>` impls and `Bot::download_file_stream`; the
free `net::download_file_stream` returned raw reqwest errors carrying
the token URL; hide_token had no tests).

The worktree HEAD advanced past 0abcac9d during the review (parallel
audit commits); both reviewed files are blob-identical to 0abcac9d
(sha256 in Test runs), so all runs below exercise the committed code.

## Verdict

**accept-with-notes**

The scoped defect is fixed: every item of the free
`download_file_stream` (send, status, and — by construction — chunk
errors, native and emscripten branches) passes through `hide_token`,
the generalized redactor handles standard/`file/`/path-prefixed URLs
with the established `token:redacted` format, and the mutant check
proves the new stream test discriminates the pre-fix leak. Notes,
none blocking the scoped fix: (N1) only the *first* valid token-shaped
segment is redacted — a second token-shaped segment in the remainder
of the path, or one in the query/fragment (preserved by `set_path`),
still leaks in a synthetic URL; internally constructed URLs
(`method_url`/`file_url`) carry exactly one token segment and no
query/fragment, so this is a hardening follow-up, not a production
gap. (N2) The pre-existing second `hide_token` pass in
`Bot::download_file_stream` now drops the URL entirely (safe
direction, loses the redacted-URL diagnosability the entry point had
before). (N3) Test-quality gaps: chunk/status/emscripten coverage and
a few exact-format/Display pins are probe-verified but not committed.

## Findings

### F1. Reproducers discriminate — verified by mutant

- **Terminal-map mutant.** Removing the terminal
  `.map(|res| res.map_err(crate::errors::hide_token))` (and its
  comment) from `net/download.rs` makes the committed
  `download_file_stream_errors_redact_token` test FAIL, with the
  panic message showing the raw leak the fix removes:
  `error sending request for url (http://127.0.0.1:1/file/bot535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao/photos/x.jpg)`.
  This is exactly the pre-fix behaviour of the free function.
  Restored afterwards; sha256 identical to the 0abcac9d blob.
- **hide_token committed test** (`hide_token_redacts_standard_file_and_prefixed_urls`,
  real refused connections to `127.0.0.1:1`): standard URL asserts
  `token:redacted` present and the secret absent from URL, `Display`
  and `Debug`; file URL asserts the exact substring
  `/file/token:redacted/photos/x.jpg`; prefixed custom base asserts
  `/telegram/file/token:redacted/photos/x.jpg`; short secret
  (`bot123:test`) asserts the URL is dropped entirely. All four cases
  are correct as written. Discrimination: the prefixed case fails on
  the pre-fix first-segment-only logic (first segment `telegram` is
  not `file`/`bot…`, so the old code fell back to `without_url` and
  the `contains("/telegram/file/token:redacted/…")` assert fails);
  standard/file/short-secret are regression pins that also passed
  pre-fix. Minor test weakness (N3): the standard case pins only
  `contains("token:redacted")`, not the exact URL (reviewer probe
  F3 pins it exactly and passes); file/prefixed cases assert on the
  URL only, not `Display`/`Debug` (the standard case covers those
  two surfaces for the same code path).

### F2. Generalized search semantics — mostly verified; multi-occurrence residual (N1)

Reviewer probe method: 12 temporary `#[tokio::test]`s added inside
`errors::tests` (run, then fully reverted), each driving the real
`hide_token` through a refused `127.0.0.1:1` connection. 9 passed,
3 failed — the failures are the N1 residual below.

- **First *valid* shape wins; invalid segments are skipped.**
  `/bot123:short/bot<valid>/getMe` redacts the second segment and
  preserves the first verbatim
  (`/bot123:short/token:redacted/getMe`) ✓. Loop progress is
  guaranteed: on a shape mismatch `search_from` advances to
  `token_start` (past the matched `/bot`), strictly increasing.
- **Percent-encoded segments / non-ASCII prefix — no offset breakage.**
  `url.path()` returns the percent-encoded ASCII path, and every
  slice index derives from ASCII delimiters (`/` before `bot`, `/`
  or end after the token), which are char boundaries in any case.
  Probe with prefix `/префикс/bot<token>/getMe` passed: encoded
  prefix `%D0%BF%D1%80%D0%B5%D1%84%D0%B8%D0%BA%D1%81` preserved,
  `token:redacted` present, secret absent, no panic ✓. Fail-safe
  direction elsewhere: a percent-encoded colon (`%3A`) in the token,
  or `bot<token>` not at a segment start (`/abbot<token>/…`), yields
  no valid shape → whole URL hidden (`probe_…_falls_back` tests) ✓.
- **Query token does not falsely trigger — and cannot leak alone.**
  The search runs only over `url.path()`, so `?x=/bot<token>` with a
  token-free path finds nothing and falls back to `without_url()`:
  probe asserts `err.url().is_none()` and no secret in
  `Display`/`Debug` ✓ (over-hiding is the safe direction).
- **N1 (residual, non-blocking): occurrences after the first valid
  path segment are not redacted.** Three probes FAILED as designed,
  each leaking a second, distinct token-shaped secret
  (`999999999:BBF7-…`):
  - second `/bot…` segment in the filename remainder:
    `…/telegram/token:redacted/photos/bot999999999:BBF7-…/x.jpg` —
    `redact_bot_token_in_path` returns after the first valid segment;
  - token in the query when the path also has a valid token:
    `…/token:redacted/getMe?x=/bot999…` — `url.set_path()` preserves
    the query verbatim;
  - token in the fragment: same, `#x=/bot999…` preserved.

  Reachability against the scoped defect: every URL teloxide itself
  builds (`method_url`/`file_url` in `net.rs`, via
  `path_segments_mut().push("bot{token}")`) contains exactly one
  token segment and no query/fragment. A second token-shaped path
  segment could only enter through the caller-supplied file `path`
  (server-returned `GetFile` paths are `documents/…`-shaped; a
  crafted segment would have to be supplied by whoever already knows
  a token-shaped string) or through a custom base URL carrying a
  query/fragment (`Bot::set_api_url` rejects only cannot-be-a-base
  URLs). So no production URL constructed by the crate leaks its bot
  token this way. Recommended follow-up hardening, not blocking:
  iterate the redaction until no valid segment remains, and strip or
  shape-check query/fragment (or drop the URL if either contains a
  token shape). The doc comment's singular "a `bot<token>` path
  segment" wording is accurate as scoped.
- **Shape validation.** `is_bot_token_shape`: non-empty all-digit id,
  `:` separator, secret ≥35 bytes of `[0-9A-Za-z_-]` — same charset/
  length rule as the old code, byte-wise instead of char-wise
  (equivalent for the ASCII charset; non-ASCII secrets fail either
  way and hide the URL). One tightening vs old code: the old
  `id.chars().all(is_ascii_digit)` was vacuously true for an empty
  id (`/bot:<secret>/…` would have been shape-preserved); the new
  `!id.is_empty()` falls back to `without_url()` (probe passes).
  Degenerate-token-only format change, safe direction, accepted.
- Token at end of path with no trailing slash redacts exactly
  (`http://127.0.0.1:1/token:redacted`) ✓. A segment merely
  containing `bot` after a non-slash (`/abbot…`) does not match
  `"/bot"` and hides the whole URL ✓.

### F3. Format compatibility — standard/file outputs unchanged

- Reviewer probe pins the standard URL exactly:
  `http://127.0.0.1:1/bot<token>/getMe` →
  `http://127.0.0.1:1/token:redacted/getMe`. This matches the old
  code's derivation byte-for-byte (old: `"" + "token:redacted" +
  remainder`, `set_path` supplying the leading slash; new:
  `"/" + "token:redacted" + remainder`, where the leading `/` is the
  byte before the matched `/bot`). File URLs likewise keep
  `/file/token:redacted/…` (committed test), and the remainder of
  the path (including encoded segments) is preserved byte-for-byte
  because the redactor splices only `[token_start-3, token_end)`.
- Existing suites green: full `teloxide-core --lib` run passes
  (772 passed, 3 ignored — see Test runs), and the `errors`/`net`
  filter runs pass with the new tests included.

### F4. Completeness — choke point covers send/status/chunk; Bot double-pass loses diagnosability (N2)

- **Terminal map placement.** In `net/download.rs:152-170` the
  `.map(hide_token)` sits *after* the `flat_map`, so it sees every
  stream item from every source: the `into_stream()` send error and
  the `error_for_status` error (both funnel into
  `Either::Right(once(ready(Err)))`), native `unfold` chunk errors,
  and emscripten `bytes_stream` items. Static coverage is complete;
  the branches share the unified `reqwest::Result<Bytes>` item type.
- **Status errors — probe-verified.** Temporary test with a local
  TCP server returning `500`: free stream yields the status error
  with URL `…/file/token:redacted/photos/x.jpg` retained and no
  secret in `Display`/`Debug` ✓.
- **Chunk errors (native unfold) — probe-verified, with a caveat.**
  Temporary truncated-body server (`Content-Length: 100`, 3 bytes
  sent, connection closed): the stream yields a chunk `Err` whose
  `Display`/`Debug` contain no secret, and `err.url()` is `None` —
  so `hide_token` early-returns on the no-URL case and the safety
  there currently rests empirically on reqwest chunk errors not
  carrying a URL (true for the pinned reqwest version, verified
  here, but it is dependency behaviour, not something this code
  enforces). Either way no token surfaces.
- **Emscripten branch — static only.** The map is outside the
  `#[cfg]` arms, so `bytes_stream()` items get the same treatment by
  construction; the emscripten+workers target was not compiled or
  run in this review (evidence boundary, N3).
- **N2: `Bot::download_file_stream` double pass.** `bot/download.rs:58`
  still applies `hide_token` on top of the free stream. The first
  pass produces `/file/token:redacted/…`, which contains no `/bot`
  segment, so the second pass finds no valid shape and applies
  `error.without_url()`. Reviewer probe of the exact composition
  (`hide_token(hide_token(err))`): URL becomes `None`, no secret
  anywhere. Security-wise this is the safe direction, and it
  incidentally re-redacts a second token segment for Bot callers
  (the free function alone does not — see N1). The cost is
  diagnosability: `Bot` stream errors (the primary public entry
  point) now lose the redacted URL that the free function and the
  pre-fix Bot path retained. Acceptable for this fix; recommended
  follow-up is to make `hide_token` idempotent for an
  already-`token:redacted` segment (return the error unchanged) or
  drop the now-redundant Bot-layer map. Not blocking.
- **Other surfaces unchanged and single-pass:** `RequestError`/
  `DownloadError` `From<reqwest::Error>` impls call `hide_token`
  once; the non-stream `net::download_file` reaches it once via the
  `?` conversion. Grep confirms the `hide_token` call sites are
  exactly those two impls, the free stream map, and the Bot stream
  map. The recorded residual (public `Network` variants remain
  directly constructible with unsanitized errors; sealing would be
  breaking) is unchanged by this commit and already noted in
  `docs/audit/defects.md` — accepted as scoped.

### F5. Scope of diff

`git show 0abcac9d` touches only `errors.rs` (generalized redactor +
shape helper + one test), `net/download.rs` (terminal map + one
test), and the `defects.md` B3-D11 status line. No public signature
changes (`hide_token` stays `pub(crate)`); no new dependencies.

## Test runs

All cargo invocations with `TMPDIR=$PWD/target/tmp` in the audit
worktree. Temporary probes/mutants were applied only to
`crates/teloxide-core/src/errors.rs` and
`crates/teloxide-core/src/net/download.rs` and reverted with
`git checkout`; sha256 of both files is identical before all
mutations, after every restore, and to the 0abcac9d blobs:
`errors.rs` `6eb9eaca…78d`, `net/download.rs` `32b0f036…ed`.

| Command | Result |
|---|---|
| `cargo test -p teloxide-core --lib errors` | PASS — 15/15 (includes committed `hide_token_…` test) |
| `cargo test -p teloxide-core --lib net` | PASS — 26/26 (includes committed stream test) |
| `cargo test -p teloxide-core --lib hide_token_redacts_standard_file_and_prefixed_urls` | PASS — 1/1 |
| `cargo test -p teloxide-core --lib download_file_stream_errors_redact_token` | PASS — 1/1 |
| Mutant: remove terminal `.map(hide_token)` in `net/download.rs`, then stream test | FAIL as expected — panic shows raw `…/file/bot535362388:AAF7-…/photos/x.jpg` in Display; restored byte-identical |
| Temporary probes in `errors.rs` (12 tests, run then reverted): standard exact format, first-invalid→second-valid, query-only token, non-ASCII prefix, token-at-end, empty-id fallback, double-`hide_token`, `%3A` colon fallback, non-segment-start fallback | PASS — 9/9 as designed |
| Temporary probes in `errors.rs`: second `/bot` in filename, path-token+query-token, path-token+fragment-token | FAIL as designed — second secret leaked in each spliced URL (finding N1); probes reverted |
| Temporary probes in `net/download.rs` (local TCP servers, run then reverted): truncated-body chunk error; HTTP 500 status error | PASS — status error keeps `/file/token:redacted/…` URL with no secret; chunk error carries no URL and no secret in `Display`/`Debug`; probes reverted |
| `cargo test -p teloxide-core --lib` (full, post-restore) | PASS — 772 passed, 0 failed, 3 ignored |
| `cargo clippy -p teloxide-core --all-targets -- -D warnings` | PASS — clean |
| `cargo fmt -p teloxide-core -- --check` | PASS — clean |

Evidence boundary: emscripten+workers `bytes_stream` coverage is
established by code inspection only (the terminal map is outside the
cfg arms); that target was not built here. Chunk-error URL absence
is empirical for the pinned reqwest version (see F4).

**Final: accept-with-notes** (N1 multi-occurrence/query/fragment
second-token hardening follow-up; N2 Bot-layer double pass drops the
redacted URL; N3 committed tests don't yet pin chunk/status/
emscripten coverage or the exact standard-URL string — all
probe-verified above).
