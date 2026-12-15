# HUNTR01R02-verdict-review — independent adversarial check of the TDLib verdict in commit `0dc56e7b`

Scope: the TG-TOLERANT verdict for R01/R02 in
`docs/audit/batches/HUNT-renderer-serde.md:60-87` and its registry echoes
`docs/audit/defects.md:93` (HUNT-R01R02) and `docs/audit/defects.md:228`
(B8-D33). Checked against primary TDLib sources at pinned rev
`f10611ee1f03f91ddae8185483a1ccfd3d664668` (`tdlib/td`), the same rev as
`TDLIB_REV` in `.github/workflows/entity-tdlib-oracle.yml:44`. Method:
static trace of the pinned sources only (no cargo, no TDLib execution);
all line numbers below are at that rev
(`td/telegram/MessageEntity.cpp`, `td/telegram/LinkManager.cpp`,
`tdutils/td/utils/HttpUrl.cpp`, `tdutils/td/utils/misc.h`).

## Verdict

**confirm-with-notes.**

The operative disposition stands: for MarkdownV2 `TextUrl` destinations
with a well-formed scheme/host/userinfo/port segment, no encoding change
is warranted. Raw space/control/`(`/backtick in the path/query segment
are scanned verbatim by `parse_markdown_v2` and then normalized by
`parse_url`, and the standalone-vs-IR byte divergence (R02 `\`` escape vs
verbatim) is semantically equivalent under the v2 scanner.

Not a clean confirm, because two sentences of the verdict are overbroad
as written — "raw space/control/`(`/backtick in destinations are
accepted … both decode to the same entity URL"
(`HUNT-renderer-serde.md:79-82`, echoed at `defects.md:93,228`):

1. Bytes landing in the host/userinfo/scheme/port segment are not
   "accepted": they make `parse_url` fail, `get_checked_link` return
   empty, and the entity is silently dropped (label text kept, no link,
   no parse error). `HUNT-renderer-serde.md:76-77` mentions "Host
   validation applies to the host part only" in one phrase but never
   states this consequence; `defects.md` omits even the phrase.
2. A trailing run of `is_space` bytes in the query is trimmed, not
   percent-encoded (acknowledged parenthetically at
   `HUNT-renderer-serde.md:74-75`, consequence not drawn, dropped in the
   `defects.md:93` summary).

These are inaccuracies of scope/wording, not refutations of the
disposition: in the host-segment cases the two renderer paths still
agree in outcome (standalone: entity dropped either way, escaped or
raw; IR: raw host bytes are not reachable through the already-parsed
typed `reqwest::Url`, per the divergence note at
`HUNT-renderer-serde.md:34-38`), and a dropped entity is graceful
degradation (plain label text, parsing continues), not corruption or
injection. No production encoding change follows.

## Evidence

### 1. `parse_markdown_v2` TextUrl destination scan — verdict claim confirmed verbatim

End-of-entity handling for `TextUrl` (`MessageEntity.cpp:2321-2351`):
after `](`, the destination loop runs to the first `)`:

```cpp
// MessageEntity.cpp:2328-2337
i += 2;
auto url_begin_pos = i;
while (i < text.size() && text[i] != ')') {
  if (text[i] == '\\' && text[i + 1] > 0 && text[i + 1] <= 126) {
    url += text[i + 1];
    i += 2;
    continue;
  }
  url += text[i++];
}
```

- `\` + byte `1..126` yields the literal next byte (so `\``, `\)`, `\\`,
  `\<space>`, `\<0x01>` all decode to that single byte); any other byte
  is copied by the fallthrough `url += text[i++]`.
- Nothing else terminates or specially handles the destination: raw
  space `0x20`, controls (`\x01`, `\t`, `\n`, `\r`, `\x7f`), `(` and
  backtick are copied verbatim. This matters because `(`, `` ` `` and
  `\n` are reserved characters in the main loop
  (`MessageEntity.cpp:2129`, `reserved_characters =
  "_*[]()~`>#+-=|{}.!\n"`; an unterminated entity at `\n` errors at
  `MessageEntity.cpp:2285-2290`) — the destination loop consumes those
  bytes inside the end-of-entity branch, so the main loop never sees
  them. R01's probe set (space, `\n`, `\r`, `\t`, `\x01`, `\x7f`, `(`)
  is therefore included intact, confirming `HUNT-renderer-serde.md:66-70`.
- Only `)` terminates (unterminated destination is a hard error,
  `MessageEntity.cpp:2338-2340`).

### 2. `get_checked_link` → `check_link_impl` → `parse_url` — query claim confirmed, with segment scope the verdict understates

`get_checked_link` returns empty on any `check_link_impl` error
(`LinkManager.cpp:2165-2171`); `check_link_impl` calls `parse_url` via
`TRY_RESULT` (`LinkManager.cpp:2190`) and, for non-tg links, additionally
requires a `.` in the host (or IPv6) before returning
`http_url.get_url()` (`LinkManager.cpp:2216-2219`).

`parse_url` (`HttpUrl.cpp:47-190`) splits the URL positionally: protocol
up to `:`/`://` (`HttpUrl.cpp:50-64`, http/https only when `://` is
present, else default protocol), then `userinfo_host_port` read till
the first `/`, `?` or `#` (`HttpUrl.cpp:65`), port validated
(`HttpUrl.cpp:67-90`), userinfo/host split at the last `@`
(`HttpUrl.cpp:92-94`), and the remainder is the query
(`HttpUrl.cpp:122`, `parser.read_all()`). On the query it does exactly
what the verdict says, with one ordering detail:

- Trailing trim first: `while (!query.empty() && is_space(query.back()))`
  (`HttpUrl.cpp:123-125`). `is_space` is `' '`, `'\t'`, `'\r'`, `'\n'`,
  `'\0'`, `'\v'` (`tdutils/td/utils/misc.h:107-109`) — note `\f`
  (`0x0C`) is *not* in the set, and `\x01` is not either.
- Then every remaining byte `<= 0x20` becomes `%XX` with uppercase hex
  (`"0123456789ABCDEF"[c / 16]`, `[c % 16]`, `HttpUrl.cpp:133-141`);
  every other byte — including `0x7f`, backtick, `(`, `)` (reachable via
  `\)`), `%`, and UTF-8 bytes — is copied verbatim. A query not starting
  with `/` gets one prepended (`HttpUrl.cpp:129-132`).

Worked traces:

- `[t](https://e.com/a b)` → scanned URL `https://e.com/a b` →
  `parse_url` query `/a b` → `/a%20b` → entity
  `https://e.com/a%20b` (`HttpUrl::get_url`, `HttpUrl.cpp:21-45`). ✓
- `[t](https://e.com/a\x01b\tc\nd\re\x7ff` + backtick + `g(h)` → query
  bytes `%01`, `%09`, `%0A`, `%0D` encoded; `0x7f`, backtick, `(` verbatim. ✓
  Matches the verdict's "percent-encoded (or verbatim)" (`HUNT-renderer-serde.md:79-81`).

Host segment — the unqualified corner: `check_url_part`
(`HttpUrl.cpp:143-173`) validates host and userinfo (called at
`HttpUrl.cpp:185-186`) against alnum plus `. - _ ! $ , ~ * ' ( ) ; & + =`
(and `:` only for userinfo), `%` only as a valid `%XX` triple
(`HttpUrl.cpp:152-162`), bytes `>= 128` allowed (`HttpUrl.cpp:165-169`);
anything else is `Status::Error("Disallowed character in URL host")`
(`HttpUrl.cpp:170`). Consequences for the verdict's examples:

- `https://e x.com/` and ``https://e`x.com/`` → host `e x.com` /
  `` e`x.com `` fails `check_url_part` (space and backtick are not in
  the allowed set; `'` is, `` ` `` is not) → `parse_url` error →
  `get_checked_link` returns empty (`LinkManager.cpp:2165-2171`) →
  `skip_entity = true` (`MessageEntity.cpp:2344-2346`) → entity not
  pushed (`MessageEntity.cpp:2399-2411`). The label text remains as
  plain text and parsing continues after `)`; no error, no corruption
  of surrounding text. Same for control bytes (`\x01`, `\t`, `\n`,
  `\r`) and `0x7f` in the host. By contrast `(` in the host *is*
  allowed (`HttpUrl.cpp:147`), so the verdict holds for `(` even there.
- Userinfo, scheme and port segments are equally strict (userinfo via
  the same `check_url_part` with colon allowed, `HttpUrl.cpp:186`;
  unsupported `://` protocol `HttpUrl.cpp:53-60`; wrong port
  `HttpUrl.cpp:88-90`; non-tg host without `.` `LinkManager.cpp:2216-2218`).
  Query percent-encoding only ever applies to bytes that reach the
  query segment (after the first `/`, `?` or `#`).

So "host validation applies to the host part only"
(`HUNT-renderer-serde.md:76-77`) is true about *where* validation runs,
but the verdict's following sentence ("raw space/control/`(`/backtick in
destinations are accepted by Telegram", `:79-82`) does not follow for
pre-query segments. As a disposition this is acceptable: the inputs that
drop are invalid URLs to begin with, both renderer paths converge on
"dropped/unreachable" (see Gaps G1), and the failure mode is loss of the
link, not text corruption.

### 3. `tg://` branch of `check_link_impl` — raw space/backtick in the tg *query* tolerated, host restricted

`check_link_impl` strips `tg:` and an optional `//`
(`LinkManager.cpp:2177-2189`), then runs the same `parse_url`
(`LinkManager.cpp:2190`). For `tg://emoji?id=a b` + backtick + `c(d\))`
(wire form with escaped `)`), `parse_url` on `emoji?id=a b…` yields host
`emoji` and query `/?id=a%20b…` (space encoded, backtick/`(` verbatim,
per §2 above). The tg branch then:

- rejects non-empty userinfo, a specified port, IPv6, or an https/http
  remainder (`LinkManager.cpp:2198-2201`);
- takes the already-encoded `http_url.query_`, strips the synthetic
  leading `/` when followed by `?` (`LinkManager.cpp:2203-2207`), and
- restricts every host byte to alnum, `-`, `_` (plus `.` for tonsite),
  else `"Unallowed characters in URL host"` (`LinkManager.cpp:2208-2212`);
- returns `"tg://" << host << query` (`LinkManager.cpp:2213`).

Hence `tg://emoji?id=a b…` → entity argument `tg://emoji?id=a%20b…`:
raw space in the tg query is tolerated (and normalized) for the
`TextUrl`/`get_checked_link` path, backtick/`(` stay verbatim, while
space/backtick/`(` in the tg *host* are rejected (the first two already
by `parse_url`, `(` only by this tg loop) and the entity is dropped as
in §2. Trailing `is_space` bytes in the tg query are trimmed by the same
`parse_url` step. This confirms the mechanism the task asked about; the
separate CustomEmoji/DateTime `![ ](tg://…)` validation path is *not*
this branch — see Gaps G4.

### 4. Legacy `parse_markdown` (v1) — verdict statement true, "v2 governs" correct for this renderer

In pinned TDLib v1 (`MessageEntity.cpp:1973-2090`), the `[` case either
uses the label text as the URL (no `(` follows, `:2049-2051`) or slices
the destination verbatim to the first `)` with **no escape handling at
all**:

```cpp
// MessageEntity.cpp:2053-2056
i += 2;
while (i < size && text[i] != ')') {
  url.push_back(text[i++]);
}
```

(v1's only escapes are `\_`, `\*`, `` \` ``, `\[` in ordinary text,
`MessageEntity.cpp:1980`; `\)` inside a v1 destination still terminates
it, backslash included in the slice.) The result then goes through the
same `get_checked_link`, silently producing no entity when empty
(`MessageEntity.cpp:2062-2065`).

So the verdict's parenthetical (`HUNT-renderer-serde.md:85-87`) is
substantively right — and directly verifiable in the pinned TDLib
source, which is stronger than the cited aiogram port. It does not
contradict applicability: the renderer emits MarkdownV2
(`crates/teloxide-renderer/src/lib.rs:2`, `render.rs:361`), so v2
semantics govern its output. The boundary is worth stating: the verdict
covers MarkdownV2 parse mode only; the same rendered bytes sent as
legacy Markdown would be scanned by v1 (escaped destination bytes would
retain their backslashes and an escaped-looking `)` would terminate).

## Gaps

- **G1 (host/userinfo/scheme/port segment; wording inaccuracy, disposition unaffected).**
  `HUNT-renderer-serde.md:76-82` and `defects.md:93,228` state without
  qualification that raw bytes in destinations are accepted and decode
  to the same entity URL. Counterexamples at the pinned rev:
  `[t](https://e x.com/)`, ``[t](https://e`x.com/)``,
  `[t](https://e\x01x.com/)` → `parse_url` error
  (`HttpUrl.cpp:170,185`) → empty `get_checked_link`
  (`LinkManager.cpp:2165-2171`) → `skip_entity`
  (`MessageEntity.cpp:2344-2346`). The one-phrase host caveat covers the
  mechanism but not the consequence, and the registry lines drop the
  caveat entirely. Recommended correction is documentary: scope the
  claim to destinations whose pre-query segments are well-formed (all
  R01/R02 probes use `e.com`). Entity-dropped ≠ corruption: label text
  is preserved, no error propagates, following text still parses, and
  standalone raw-vs-escaped inputs converge on the same drop, so "no
  encoding change" remains correct.
- **G2 (trailing `is_space` trim; consequence undrawn).** The trim at
  `HttpUrl.cpp:123-125` (set per `misc.h:107-109`: space, `\t`, `\r`,
  `\n`, `\0`, `\v`; not `\f`, not `\x01`) removes the trailing run
  *before* encoding, so at the TDLib layer a standalone raw trailing
  space/tab in the query is lost (`…/a ` → `…/a`, and an all-space query
  becomes `/`), whereas a `%20` on the wire is preserved verbatim. The
  verdict mentions the trim (`HUNT-renderer-serde.md:74-75`) but its
  "both decode to the same entity URL" sentence (`:81-82`) does not hold
  at the TDLib layer for that trailing run; whether the IR path
  preserves the byte depends on `reqwest::Url` normalization upstream of
  the renderer, which this source-only review did not probe. The
  `defects.md:93` summary also omits the trim.
- **G3 ("same entity URL" is byte-exact only for the probed set).**
  TDLib leaves query bytes `> 0x20` verbatim (`HttpUrl.cpp:138-139`),
  while the IR path's typed `Url` may already have percent-encoded some
  of them upstream (HUNT's own probes: backtick → `%60`, `\x01` → `%01`,
  `HUNT-renderer-serde.md:37-38,50-51`; for bytes `<= 0x20` the two forms
  reconverge at `parse_url`, but for `0x7f`/backtick in a path the entity
  arguments differ byte-wise — raw `` ` ``/`0x7f` vs `%60`/`%7F` — while
  remaining percent-decode-equivalent). "Semantically equivalent"
  (`HUNT-renderer-serde.md:82-85`) is the accurate claim; "same entity
  URL" should be read that way.
- **G4 (tg tolerance is TextUrl-scoped; R04 not settled by this verdict).**
  §3 covers `get_checked_link`'s tg branch. The `![ ](tg://emoji|time?…)`
  CustomEmoji/DateTime destination scanner feeds
  `get_link_custom_emoji_id`/`get_link_formatted_date` instead
  (`MessageEntity.cpp:2353-2383`, `LinkManager.cpp:5047-5087`) and hard-errors
  the whole parse on failure (`MessageEntity.cpp:2380`), with `id`
  required to parse as a non-zero integer. The R01/R02 verdict must not
  be extrapolated to R04's IR tg-query destinations; R04 stands as
  separately filed (`HUNT-renderer-serde.md:116-137`).
- **G5 (sourcing and scope boundaries).** (a) The v1 sentence cites the
  aiogram port; the pinned TDLib v1 lines (`MessageEntity.cpp:2053-2056`)
  confirm it directly and more strongly — cite those instead.
  (b) "v2 governs" presupposes the MarkdownV2 parse-mode contract of the
  renderer output (see Evidence §4); it says nothing about legacy
  Markdown mode. (c) The verdict's framing "Bot API server parses via
  TDLib `parseTextEntities`" (`HUNT-renderer-serde.md:63-64`) was not
  re-verified here against the telegram-bot-api server wiring at its
  pinned rev; what is verified is the `parse_markdown_v2` function itself
  in the pinned TDLib tree, which is also what the CI oracle builds.
  (d) This review is a static code trace (per read-only/no-cargo
  constraints): the worked examples were derived by reading, not by
  executing the pinned TDLib parser.
