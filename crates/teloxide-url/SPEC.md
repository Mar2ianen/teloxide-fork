# teloxide-url — specification

Canonical Telegram URL semantics for the Teloxide workspace (#215, #417,
#176). This leaf is the single authority for Telegram-specific link
semantics; generic URL syntax is delegated to the WHATWG `url` crate. It
has no dependency on `teloxide-core` or the `teloxide` facade, performs no
network or DNS access, and deliberately has **no `linkify` dependency** (in
any feature combination, including dev-dependencies).

Independent references, pinned:

- TDLib `f10611ee1f03f91ddae8185483a1ccfd3d664668` —
  `td/telegram/MessageEntity.cpp` (`find_entities` matchers,
  `is_email_address`, `fix_url`/`is_common_tld`),
  `td/telegram/LinkManager.cpp` (`get_link_info`, `parse_t_me_link_query`,
  `parse_tg_link_query`, `get_message_link_info`),
  `td/telegram/misc.cpp` (`is_valid_username`).
- Official deep-link documentation: https://core.telegram.org/api/links
  (including the configured `me_url_prefix` from `help.getConfig`).

## Architecture

```text
teloxide-url (leaf, this crate; deps: url only)
  ^-- teloxide-core        (producers + typed entity/rich adapter in
  |                         types/url_extraction.rs, above the leaf)
  ^-- teloxide-renderer    (Markdown/HTML destination spellings)
  ^-- teloxide-statistics  (format::message_link / user_link)
  ^-- teloxide (facade)    (time tokens, re-exported as teloxide::teloxide_url)
  ^-- teloxide-auth        (generic WHATWG validation via parse_whatwg_url)
```

There is no `core -> url -> core` or `facade -> url -> facade` cycle: the
leaf never names core/facade types. The typed adapter lives in core
because `Message`/`MessageEntity`/rich types are owned there.

## Producer/consumer inventory (#215 matrix)

| Source | Normalization / semantics | Consumer | Leaf entry point |
| --- | --- | --- | --- |
| `Message::url_of/comment_url_of/url_in_thread_of` (core) | chat-kind policy stays in core; path/query grammar in leaf | users/tests | `message_url_username`, `private_message_url` |
| `User::tme_url`, `UserId::url`, `BotFullInfo::tme_url` (core) | leaf validation; invalid wire usernames yield `None` (was parse-panic) | users | `profile_url`, `user_id_url` |
| `Story::url` (core) | story id must fit positive `i32` | users | `story_url` |
| `MessageEntity` text/caption + rich blocks/buttons (core adapter) | UTF-16→byte spans via leaf; native entities override scanner matches on the same span | `extract_text_entities`, `extract_from_message` | `find`, `parse_url`, `parse_telegram_link`, `utf16_range` |
| Renderer markdown/html tags & `user_mention` | destination spellings are leaf constants | Telegram clients | `TG_*_PREFIX`, `TG_*_SUFFIX` |
| Facade time utils (`tg://time`, `tg://emoji`, literal-link validation) | leaf builder/constants; generic validation via WHATWG leaf fn | renderers/bots | `time_url`, `TG_TIME_PREFIX`, `TG_CUSTOM_EMOJI_PREFIX`, `parse_whatwg_url` |
| `teloxide-statistics::format` (`message_link`, `user_link`) | leaf builders, historical fallback for degenerate ids | statistics reports | `private_message_url`, `user_mention_url` |
| Wire `Url` fields + `InputFile` URL/file-id classification (core serde) | any-scheme WHATWG syntax (Bot API may send ftp etc.); Telegram policy not applied | wire codecs | `parse_whatwg_url` |
| `teloxide-auth` OAuth redirect validation | generic WHATWG validation only; OAuth policy (loopback/credentials) stays in auth | OAuth flow | `parse_whatwg_url` |
| Bot API HTTP endpoint construction (`Bot::set_api_url`, net) | **out of scope** (#215): transport base URLs are not Telegram deep links and keep direct `reqwest::Url` parsing | transport | — (documented exception) |
| Test/example fixtures constructing `Url` values | fixtures, not semantics | tests | `url` crate directly (documented exception) |

Grep audit rule: production code must not hand-format `t.me`/`tg://`
strings or re-implement Telegram username/link grammar. Exceptions above
are the complete list; anything else is a regression.

## URL syntax policy (`parse_url`, `parse_whatwg_url`, `normalize_url`)

- `parse_whatwg_url`: unrestricted WHATWG parsing (`url::Url::parse`),
  the shared syntax authority for wire/generic validation.
- `parse_url`: trimmed, non-empty, ≤ 4096 bytes, no whitespace anywhere.
  Absolute inputs keep their scheme; scheme-less inputs gain `https://`.
  Accepted schemes: `http`/`https` (host required) and `tg` (host or path
  required). Unknown schemes are **not** rewritten: a scheme-like prefix
  (`mailto:`, `foo:`) is rejected instead of gaining an `https://` prefix
  (host:port forms like `example.org:8080` keep the fallback). Case-insensitive
  scheme detection (`TG:` etc.) follows WHATWG normalization.
- `normalize_url`: `parse_url` + fragment removal. Returns `None` if the
  resulting spelling exceeds 4096 bytes (encoding and default schemes can
  expand input); otherwise the result can be normalized again unchanged.
  Query order and percent-encoding are preserved as WHATWG parsing produces
  them; no additional canonicalization is claimed.

## Telegram link policy (`parse_telegram_link[with_config]`)

Namespace recognition (mirrors TDLib `get_link_info`):

- Fragment is not part of the route (WHATWG separates it), but counts
  toward the trimmed input 4096-byte limit, including on the emoji route.
- `userinfo` present, or a specified port other than 80/443 ⇒ not a
  Telegram link (`None`). WHATWG default-port elision applies
  (`:443` on https, `:80` on http are invisible).
- Hosts are case-insensitive; a single trailing dot is stripped.
  Punycode/IDNA is WHATWG's: `https://пример.рф` has host `xn--e1afmkfd.xn--p1ai`
  upstream of classification; non-ASCII hostnames never match aliases.
- Static aliases: `t.me`, `telegram.me`, `telegram.dog` (`www.` stripped).
- Configured prefix: `TelegramLinkConfig::with_extra_hosts` injects
  additional hosts (the `me_url_prefix` host snapshot a full MTProto
  client would obtain via `help.getConfig`). Matching is exact-host after
  the same normalization; invalid config entries are dropped. Parsing
  never needs DNS/network, and username resolution
  (`contacts.resolveUsername`) is a separate, caller-side operation.
- Username subdomains of `t.me` (`<name>.t.me`) normalize to path form
  (`/<name>/…`) **preserving the full remaining path and query**
  (start params, message ids, comment/thread context). Disallowed
  subdomains (TDLib list: login, share, proxy, … plus `oauth`) and
  invalid usernames are not Telegram links (`None`). Deviation:
  `www.t.me` is treated as the alias host, not as username `www`
  (TDLib's subdomain-first branch would classify it as a web-app link).
- Repeated `/s/` path prefixes (public preview links) are stripped.
- Path segments: empty segments are collapsed (multiple/trailing slashes
  tolerated — documented leniency deviation from TDLib's empty-segment
  rejection), at most 8 segments are considered, each segment is
  percent-decoded once (invalid UTF-8 becomes U+FFFD and then fails
  username validation). Query values use WHATWG form decoding (`+` is a
  space in queries, literal in paths).

Username validity has two layers — do not conflate them:

1. `is_valid_telegram_username` (link domain, TDLib `is_valid_username`):
   1..=32 chars, first char an ASCII letter, then ASCII alphanumerics or
   `_`, no trailing `_`, no `__`. This decides whether a *link segment*
   denotes a username. Unicode usernames are invalid in links (Telegram
   usernames are ASCII); they may still appear in display text.
2. Registrability (≥5 chars, reserved prefixes, …) is a resolution /
   account-creation policy outside this leaf.

Parsed usernames are canonicalized to lowercase. Builders preserve the
caller's case (historical core behavior).

Route classification (`TelegramLink`):

- `Profile` — `/<username>` with optional unrelated query context kept
  only via the dedicated variants below.
- `Message` — `/<username>/<id>`, `/<username>/<topic>/<id>`,
  `/c/<bare>/<id>`, `/c/<bare>/<topic>/<id>`, `tg://resolve?domain=&post=`,
  `tg://privatepost?channel=&post=`, `tg://openmessage?chat_id|user_id=&message_id=`.
  `topic_id` is the path topic segment; `comment_id`/`thread_id` come
  from `comment=`/`thread=` query params (the spellings core's
  `comment_url`/`url_in_thread` produce). Bare private ids must satisfy
  `0 < bare < 10^12`; the Bot API chat id is `-10^12 - bare`. DM peers
  from `openmessage?user_id=` are represented as `ChatId(user_id)`
  (Bot API DM chat id equals the user id).
- `Story` — `tg://resolve?domain=&story=` and `/<username>/s/<id>`.
  (`/s/live` and other `/<user>/s/…` forms stay `Other`.)
- `BotStart` — `start`/`startgroup`/`startchannel`/`startapp` params and
  direct web-app paths `/<username>/<app>`. When several start params
  conflict, precedence is deterministic and query-order independent:
  startgroup > startchannel > startapp > start (same-key duplicates take
  the first value). Deviation from TDLib's first-match loop, documented
  here and pinned by tests. `app` is set only for `StartApp`, from a
  validated web-app path segment (≥3 chars, username-shaped) or the
  `appname` query param (`tg://resolve`). A bare key (`?startapp`) yields
  an empty payload.
- `Invite` — `/joinchat/<hash>`, `/+<hash>` (non-numeric), `tg://join?invite=`.
  All-digit `+…` stays `AmbiguousPlus` (phone-number ambiguity cannot be
  resolved syntactically).
- `UserId` — `tg://user[/?]id=<u64>`, id > 0.
- `CustomEmojiFallback` — only the strict `tg://emoji?id=<decimal u64>`
  spelling (see `parse_custom_emoji_uri`); a candidate marker, not proof
  of a custom-emoji occurrence.
- `Share` — `/share/url?url=…`, `tg://msg_url?url=`, `tg://share?url=`.
  The documented aliases `/share?url=…` and `/msg/url?url=…` classify
  as Share only with a nonempty `url` and no bot-start parameter. Bare
  profile/Mini App links and the existing `/share/url` behavior stay
  unchanged. The typed link carries the decoded target URL only, not
  the optional draft `text`. The pinned TDLib implementation handles
  `/share/url` and `/msg/url`; bare `/share?url=…` follows the official
  [deep-link documentation](https://core.telegram.org/api/links#share-links).
- `Reserved` — bare reserved first segments (oauth, login, proxy, socks,
  iv, boost, invoice, giftcode, addstickers, addemoji) and the sensitive
  `tg://login|proxy|socks|confirmphone|passport` routes. Reserved routes
  **with** extra segments degrade to `Other` with the full joined path
  preserved instead of dropping context.
- `Other` — Telegram-host/`tg:` routes we do not model (stickers, themes,
  gifts, live stories, `openchannel`, `time`, …). The route string
  preserves the joined path segments (bounded to 8) rather than inventing
  semantics. Host confusion (`t.me@evil`, `t.me.evil.example`,
  `evil-t.me`) is `None`, never `Other`.

## Builders and round-trips

Builders validate and return `None` for non-representable values instead
of fabricating URLs: `profile_url`, `user_id_url` (`tg://user/?id=`,
core's historical spelling), `user_mention_url` (`tg://user?id=`,
renderers' spelling — both parse to `UserId`), `custom_emoji_url`,
`time_url`, `message_url_username`, `private_message_url`,
`bot_start_url`, `invite_url` (all-digit hashes excluded), `joinchat_url`,
`resolve_post_url`, `privatepost_url`, `story_url`, `share_url`.

A syntactically valid username may still collide with a first path
segment reserved by the parser (`c`, `joinchat`, or a `Reserved`
route). The profile, username-message and bot-start path builders reject
these names; the query-form `tg://resolve` builders retain them. Direct
Mini App links also reject the path pair `share/url`, and the share
builder enforces the parser's byte limit on the complete, form-encoded
link rather than the unescaped share target.

Invariants (enforced by unit + property tests):

- `parse_telegram_link(build(x)) == x` for representable `x` in canonical
  form (usernames lowercase; start payloads within
  `is_valid_start_parameter`: 1..=64 base64url chars, empty only where the
  route allows it).
- `normalize_telegram_url` is idempotent and rebuilds canonical spellings
  for representable routes.
- Documented exceptions: (a) username case — builders preserve it, the
  parser and normalizer lowercase it; (b) payloads outside the builder
  charset parse leniently but do not rebuild (`normalize` falls back to
  the WHATWG-normalized original); (c) `Reserved`/`Other` routes are only
  WHATWG-normalized, never rebuilt; (d) `tg://openmessage` DM peers have
  no `t.me` form and normalize to the original spelling; (e) the two
  `user` URL spellings above; (f) the username `s` in path forms —
  `t.me/s/…` collides with the stripped `/s/` preview prefix (found by
  cargo-fuzz, `S.t.me/S79`), so `message_url_username("s", …)` and the
  direct-app `bot_start_url` form refuse to build it while query-form
  and profile forms for `s` remain representable.

## Text extraction (`find` / `find_urls`)

Bounded deterministic scanner (no `linkify`, no regex): ≤ 32 KiB of input,
≤ 4096-byte URLs, ≤ 64 results, spans are byte ranges on char boundaries.

Matchers port pinned TDLib `MessageEntity.cpp` semantics for the kinds
this crate emits — `url`, `email`, `mention`, `hashtag`, `cashtag`,
`bot_command`:

- Mention: `@[A-Za-z0-9_]{2,32}`, preceding char not a word character,
  following char not a word character; 2..3-char names only for
  gif/nft/pic/ufc/vid (TDLib `find_mentions` post-filter). This is the
  *extraction* domain and intentionally differs from link username
  validity (5+ for registrable accounts, 1..32 link-shaped).
- Bot command: `/[A-Za-z0-9_]{1,64}` with optional `@recipient` of
  3..=32 chars **included in the span/value**; an out-of-range recipient
  drops the whole command (the #417 `bot_command-recipient-span` fix).
- Hashtag: `#` + unicode letters/digits/`_`/ZWNJ/middle-dot (at least one
  letter), optional `@username` suffix (≥3 chars, capped at 32).
- Cashtag: `$` + exact `1INCH` or `[A-Z]{1,8}`, optional `@username`
  suffix 3..=32. Lowercase/digit tickers are not cashtags (the
  `cashtag-overreach` fix).
- E-mail: TDLib `is_email_address` rules, including its span quirks
  (`a+b@host` keeps the full local part; `first.last+tag@host` starts at
  `+` due to the `match_urls` restart; `a@b.com@alice` and `a@b.com_`
  yield nothing). `mailto:` is recognized with the span starting after
  the scheme.
- URLs: explicit `http`/`https`/`ftp`/`tg://` schemes and bare hosts.
  Bare hosts require a dotted host whose final label is in the pinned
  common-TLD table (`tlds.rs`, extracted from TDLib `is_common_tld`) or a
  valid punycode label, or a dotted-quad IPv4 host. Invalid ports
  (non-numeric, or > 65535 after leading-zero stripping) are dropped and
  the URL ends at the host, for scheme and bare candidates alike.
  Trailing sentence punctuation is trimmed; closers are trimmed only
  when unbalanced (except `tg://`, where TDLib keeps a trailing `)`).
  Bracketed IP-literal URLs are **not** extracted (TDLib parity; see the
  divergence closure below) although `parse_url` accepts them.
  `tg:` without `//` parses but is not extracted (TDLib requires `//`).

Documented extraction-policy deviations from TDLib:

1. Kinds TDLib also emits — `bank_card`, `phone` (not produced by
   `find_entities` today), `ton_address`, `media_timestamp` — are out of
   scope for this scanner and never emitted.
2. Unicode category approximations: "word character" / "hashtag letter" /
   "separator" use Rust `char` classification instead of TDLib's
   `get_unicode_simple_category` tables. Differences are confined to
   exotic codepoints.
3. Separator-free concatenations: the scanner is token-based, while
   TDLib's `match_urls` slides a domain candidate across glued tokens
   (e.g. `a@b.com🎉t.me/alice/1` is one TDLib URL). On natural
   (space/punctuation-separated) text the matchers agree; glued-token
   spans may differ. Measured locally against the pinned oracle with
   seeded token-soup fuzzing (2000 cases/seed): ~96% exact agreement
   (417: 1909/2000, 1: 1914, 42: 1932, 2024: 1925), with the residual
   concentrated in glued concatenations. These inputs are outside the
   corpus domain; closing them requires a faithful `match_urls` port and
   is tracked as follow-up work, not silent divergence.
4. Case quirk ported faithfully: `is_common_tld` rejects a TLD whose
   lowercasing changes only the first character (`Com` bare is rejected,
   `coM` accepted) — preserved for oracle parity.

## Differential testing (#417) — discrepancy closure

Corpus lane (CI, lightweight): `tests/differential_417.rs` compares
`find` against the frozen pinned-TDLib column of
`fuzz/entity-proptest/tdlib-oracle/corpus-417.jsonl` (51 inputs: 30
antispam fixtures + 21 generated). Initial result was 40 agree / 11
diverge; every divergence is now closed in the leaf:

| Historical classification | Count | Closure |
| --- | ---: | --- |
| `bot_command-recipient-span` | 6 | fixed: recipient included in span/value; invalid recipient drops command |
| `missing-email-kind` | 2 | fixed: `Kind::Email` + TDLib email rules |
| `mention-validity-policy` | 1 | fixed: TDLib mention matcher + short-name allowlist |
| `ipv6-deliberate-extension` | 1 | fixed: extraction aligned to TDLib (bracket literals not extracted; `parse_url` unchanged) |
| `cashtag-overreach` | 1 | fixed: uppercase/`1INCH` tickers only |

Current result: **51/51 agree**, classifications all `agree`. The corpus
`teloxide_url` column was regenerated from the fixed implementation; the
`tdlib` column (independent oracle evidence) is untouched and remains
re-verifiable with the PR #812 `oracle_diff.py` lane locally.

Intensive local lanes (not CI; CI keeps only the bounded tests above, per
the "fuzz hard locally, light in CI" policy):

- 120-case curated probe set (length boundaries, unicode, punctuation,
  glued forms) against the live pinned `render-oracle` binary: 120/120.
- Seeded token-soup differential (above): ~96% exact-multiset agreement;
  residual glued-token class dispositioned in deviation (3).
- `cargo fuzz` target `teloxide_url` (fuzz workspace): parse/extract/
  normalize invariants — no panics, idempotent normalization, span
  boundaries. Run locally with long budgets; minimized findings must land
  as corpus/unit regressions.
- Property tests (`tests/proptest_url.rs`, default case counts in CI):
  builder↔parser round-trips, normalization idempotence, span invariants,
  `utf16_range` boundary safety. Raise `PROPTEST_CASES` locally for
  intensive runs.
- Miri: `cargo +nightly miri test -p teloxide-url --lib` passes locally
  (20 tests) and runs in CI via `.github/workflows/url-leaf.yml`, which
  also enforces the `linkify` dependency ban and generous absolute bench
  thresholds (`FIND_MS`/`PARSE_MS`/`BUILDERS_MS` from
  `examples/bench_parse.rs`, >10× local headroom), plus a daily 600 s
  `teloxide_url` fuzz leg on schedule/dispatch.
- Mutation testing (local, `cargo mutants -p teloxide-url`): 750 mutants
  tested — 471 caught, 223 missed, 37 unviable, 19 timeouts (68% of
  caught+missed). The missed set is concentrated in defensive/equivalent
  branches (constant bounds, unreachable defaults, redundant validation
  already implied by a later check); builder rejection branches covered
  by the suites above were added from the first triage. A report-oriented
  `mutants-teloxide-url` job in `deep-testing.yml` (same non-PR/master
  gating as the existing mutant jobs) re-runs telegram/extract mutation
  and uploads results; burning the equivalent-mutant tail down is
  follow-up work, tracked here rather than hidden.

Lane 2 disposition (typed internal links via
`LinkManager::get_message_link_info`): the public entry point does not
link standalone — it pulls `td::Scheduler::context()` and
`td::Global::get_option_string` through `get_link_info` (exact undefined
symbols recorded in the corpus README from the #812 probe). There is no
upstream-supported isolated seam short of linking most of TDLib with a
global config service, so typed-link conformance rests on (a) the pinned
`LinkManager.cpp` source rules ported above, (b) unit/property round-trip
tests against those rules, and (c) core producer compatibility tests.
This is an oracle-coverage limitation, reported as such — not measured
equivalence.

## Migration notes (from the antispam starter crate)

The starter lived at `teloxide-antispam/crates/teloxide-url` with a
`linkify` scanner and an optional `teloxide` adapter feature. Changes:

- `linkify` removed everywhere; scanner rewritten (see above). No
  `teloxide` dependency: the adapter moved to
  `teloxide_core::types::{extract_from_message, extract_text_entities}`.
  Downstream code using `teloxide_url::adapter::*` must switch to core.
- `Kind::Email` added (exhaustive matches on `Kind` need a new arm).
- Bot-command values now include `@recipient`; mentions follow TDLib
  validity (2..32 + short-name allowlist — `@user` is now found, `@abc`
  is not); cashtags are uppercase-only; bracketed IP literals and bare
  `tg:` are no longer extracted; bare hosts require a common TLD.
- `TelegramLink::Message` gained `comment_id` and `thread_id` fields;
  `TelegramLink::Story` is new. Construction sites need `..` or the new
  fields.
- Username validity for links is now TDLib-shaped (1..=32, letter first,
  no trailing/doubled `_`) instead of the starter's 5..=32 alphanumeric
  rule; parser lowercases usernames everywhere including `BotStart`.
- New: subdomain context preservation, `/s/` stripping, port/userinfo
  rejection, percent-decoded segments, configured-host namespace
  (`TelegramLinkConfig`), `tg://privatepost`/`openmessage`/`story`
  parsing, deterministic start-parameter precedence, and the builder API.
- Core-visible behavior fixes: `User::tme_url` returns `None` for invalid
  wire usernames instead of panicking; `Message::url_of` returns `None`
  for invalid chat usernames instead of fabricating a link.

## Versioning

`teloxide-url` starts at `0.1.0` and follows semver independently. Before
`1.0`, minor versions may break the public API (route-shape additions like
`Story`/`comment_id` are the expected kind); since 1.0, removals and
signature changes require a major bump. The two `tg://user` spellings and
the `Reserved`/`Other` fallback policy are compatibility commitments, not
accidents: removing either is a breaking change.

## Known limitations

- No resolution: nothing here resolves usernames, invites, or message
  links to chats/users, and nothing performs network/HTTP evaluation of
  URLs. `parseable` ≠ `representable` ≠ `resolvable`.
- No moderation/reputation policy: token-bearing links (invites, login,
  start payloads) are carried as data; callers must not log them raw.
- Proof boundary: generic syntax is the WHATWG `url` crate's; TDLib
  matcher ports are covered by differential tests, not formal proofs.
  No Lean model is claimed for this leaf.
