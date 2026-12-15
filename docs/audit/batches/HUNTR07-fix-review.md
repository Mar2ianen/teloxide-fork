# Independent review — HUNT-R07 fix (`e833225c`)

Commit reviewed: `e833225cbf6617bfde19c5d264ecb62e2c089596` (verified as
worktree `HEAD` in `/home/chechulin/Projects/teloxide-audit-wt`).
Scope: two test-only files, no production behavior change —
`crates/teloxide-renderer/src/html.rs` (one standalone byte-pin test) and
`fuzz/entity-proptest/tests/tdlib_roundtrip.rs` (deterministic raw-markup
HTML cases, one Pre case, generator variants). Context:
`docs/audit/defects.md` HUNT-R07, `docs/audit/batches/HUNT-renderer-serde.md`
R01/R02 verdict. Pinned TDLib rev `f10611ee1f03f91ddae8185483a1ccfd3d664668`
(same rev as CI `entity-tdlib-oracle.yml:44`); TDLib expectations below were
derived independently from that rev's `td/telegram/MessageEntity.cpp`
(`parse_html`, `parse_markdown_v2`), `td/telegram/LinkManager.cpp`
(`get_checked_link`/`check_link_impl`), and `tdutils/td/utils/HttpUrl.cpp`
(`parse_url`, `HttpUrl::get_url`, `check_url_part`), fetched at the pinned
rev rather than trusting the commit's comments.

## Verdict

**accept-with-notes**

No blocking defect found. Every deterministic expectation in
`tdlib_html_attribute_whitespace_and_controls` is correctly derived from the
pinned TDLib rules, the Pre `"a b"` expectation follows the exact
entity→tag→parse path, all generator variants round-trip lawfully (expected
`Url::as_str()` equals the oracle's `get_checked_link` reconstruction), and
the standalone byte pin kills the `%20` mutant (verified with my own mutant,
production restored byte-identical). The notes are coverage-intent issues in
the generator (two variants are neutralized by `Url::parse` before they reach
the oracle) plus the inherent CI-only oracle execution — none of them can
turn the differential job red or mask a product divergence. Oracle execution
itself is **NOT RUN** locally (`TDLIB_MARKDOWN_ORACLE` unset); it runs only on
the CI differential job that builds the pinned-rev oracle.

## Findings

### F1 — Deterministic HTML attribute cases: all eight expectations correct (verified, no defect)

Test: `fuzz/entity-proptest/tests/tdlib_roundtrip.rs:467` (`tdlib_html_attribute_whitespace_and_controls`).
Independent derivation at pinned rev `f10611ee`:

- `parse_html` quoted-attribute branch copies the value byte-for-byte until
  the closing quote (only `&…;` entities are decoded); none of the cases
  contain `&`, so space/tab/newline/`\x01`/backtick/`(` inside
  `href="…"` reach `LinkManager::get_checked_link` verbatim. This matches
  exactly what standalone `html::link` emits via `write_attribute`
  (`render/html.rs:103`, escapes only `& < > "`).
- `get_checked_link` → `check_link_impl` → `parse_url`: the part after
  `host[:port]` (path+query+fragment) has trailing `is_space`
  (`' ' \t \r \n \0 \v`, `misc.h`) trimmed, an empty remainder becomes `"/"`,
  every remaining byte `<= 0x20` is percent-encoded as uppercase `%XX`
  (`"0123456789ABCDEF"` table), all other bytes verbatim; `get_url()`
  reassembles `scheme://[userinfo@]host[:specified_port]query`.
  Non-tg/non-ton results additionally require `'.'` in the host.

Per case:

| Markup href | Expected in test | Independent derivation |
|---|---|---|
| `https://example.com/a b` | `…/a%20b` | query `/a b` → space `0x20` → `%20`. ✓ |
| `https://example.com/?x=1<TAB>2` | `…/?x=1%092` | (a) **Confirmed:** TDLib `parse_url` does *not* delete tab/newline WHATWG-style anywhere in the input; tab is mid-query (not trailing), so it is encoded `%09`, not removed and not trimmed. ✓ |
| `https://example.com/a<\x01>b` | `…/a%01b` | `0x01 <= 0x20` → `%01`. ✓ |
| `https://example.com/a\`b` | `…/a\`b` | backtick `> 0x20`, verbatim; `check_url_part` applies to host/userinfo only, not the query part. ✓ |
| `https://example.com/a(b)` | `…/a(b)` | parens verbatim in query part. ✓ |
| `https://example.com/a<SPACE>` | `…/a` | (b) **Confirmed:** trailing trim cuts the query `/a ` → `/a`, which is *non-empty*, so the `query = "/"` fallback does not fire and `get_url()` yields `https://example.com/a` with **no** trailing slash — exactly as expected. (The fallback would only add `/` for a wholly empty/whitespace query.) ✓ |
| `https://example.com/a<LF>b` | `…/a%0Ab` | LF mid-query → `%0A` (uppercase `A` from the hex table). ✓ |
| `https://e x.com/` | *no entity, text `x`* | (c) **Confirmed:** host slice is `e x.com`; space fails `check_url_part` (`< 128`, not in the allowed set) → `parse_url` error → `get_checked_link` returns `""` → `parse_html` `<a>` close arm creates **no** entity and returns `Ok` (it is not an error return). The oracle therefore reports success with empty entities and preserved text — **not** `Rejected`. The test asserts exactly that (`batch.request(...).unwrap_or_else(panic…)` + `&[]`). ✓ |

All eight rows (offset 0, length 1, payload via `Entity::from_row`) match.

### F2 — Pre language `"a b"`: path verified end-to-end (no defect)

- Expected side: `MessageEntity::pre(Some("a b"), 0, 4)`, row
  `"pre 0 4 a b"` parsed by `Entity::from_row` (`splitn(4, ' ')`, payload is
  the remainder `"a b"`).
- Render side (`tdlib_roundtrip.rs:533`, `assert_payload_rows` → IR HTML):
  `Kind::Pre(Some(lang))` Start in `render/html.rs:42-48` writes
  `<pre><code class="language-`, then `write_attribute(lang)` (space passes
  verbatim), then `">`. Output is exactly
  `<pre><code class="language-a b">code</code></pre>`.
- Parse side (pinned `parse_html`): quoted `class` value is copied verbatim;
  the `code`+`class` arm takes `attribute_value.substr(9)` — everything after
  `language-`, **whole remainder, no token split** — giving argument `"a b"`;
  on `</code>` it creates a Code entity with that argument, on `</pre>` the
  preceding Code entity with equal offset/length and non-empty argument is
  converted to PreCode. The oracle (`oracle.cc:45-58`) prints PreCode as
  `pre <off> <len> <argument>` → `pre 0 4 a b`, identical to the expected row.

### F3 — Generator variants: round-trip holds for every variant; two coverage-intent notes (non-blocking)

Expected entity URL is `Kind::TextLink.url.as_str()` after `Url::parse`
(`tdlib_roundtrip.rs:199`); the renderer emits that string (HTML
`write_attribute`, Markdown `write_link_destination` escaping only `\` and
`)` at `render/markdown.rs:130`), and the oracle feeds it through
`get_checked_link`/`parse_url`. I probed `url` 2.5.9 (workspace version)
byte-exactly for every variant (scratch probe, removed afterwards):

HTML `link()` variants (`tdlib_roundtrip.rs:33-43`, used only by `html_case`):

| Variant | `Url::parse` result | Oracle reconstruction | Verdict |
|---|---|---|---|
| 0 base | unchanged (`%29` preserved) | query verbatim (`%` `> 0x20`) | identical ✓ |
| 1 space | `…/{id}%20a?x=1%202` | `%20` verbatim | identical ✓ |
| 2 tab + `\x01` | `…/a{id}b?x=` (see note N1) | no `<=0x20` bytes left; `=` not trimmed | identical ✓ |
| 3 backtick https | `…/a%60b({id})` | `%60`, `(`, `)` verbatim | identical ✓ |
| 4 `tg://emoji?id=a b\`c({id}d)` | `tg://emoji?id=a%20b\`c({id}d)` (backtick/`(`/`)` survive in opaque query) | tg arm: strip `tg://`, `parse_url` default-Http, query `?id=…` → `/?id=…` → strip `/` before `?` → `tg://emoji?id=…`; `get_link_user_id` rejects (host ≠ `user`) before `get_checked_link` | identical ✓ |
| 5 space + paren query | `…/{id}/p%20q?r=(s)` | verbatim | identical ✓ |

Markdown variants (`tdlib_roundtrip.rs:127-136`, used only by
`markdown_case`): v0 `…?left=)&right=%29`, v1 `…/{id}%20a?left=)&right=2`,
v2 `…/a%60b({id})?left=)&right=2`. Renderer escapes each `)` as `\)`;
pinned `parse_markdown_v2` destination scan decodes `\`+ASCII(1..126) to the
literal byte and stops only at an unescaped `)`, so the decoded URL equals
`Url::as_str()` exactly, and `parse_url` leaves it unchanged (no byte
`<= 0x20`, `%` case never normalized — input is already the Url string).
Identical ✓.

Divergence sweep (the adversarial cases asked for): `%XX` case — `Url`
emits uppercase hex and the oracle preserves `%` sequences byte-for-byte, so
expected and actual coincide trivially; host lowercase — all hosts are
already lowercase (`example.com`, `emoji`), and both parsers lowercase hosts
anyway; empty-path trailing slash — no https variant has an empty path, and
hypothetically both sides agree (`Url::as_str("https://example.com")` =
`https://example.com/`, oracle `query_="/" ` → same `get_url()`); tg empty
path is handled by the tg arm (no slash inserted before `?`). **No variant
lawfully diverges; no generator finding that would fail CI.**

- **N1 (note, coverage intent):** variant 2 does not actually exercise
  tab/`\x01` through the oracle. WHATWG `Url::parse` removes ASCII
  tab/newline from the input and strips leading/trailing C0-or-space, so
  `a\t{id}b` loses the tab and the *trailing* `\x01` in `?x=\x01` is stripped
  whole-input (probe bytes: result ends `…?x=`). Round-trip still holds, and
  the deterministic cases in F1 cover raw tab/newline/`\x01` differentially,
  so this is a comment/intent mismatch, not a failure. Moving `\x01`
  mid-query (`?x=\x01y` → `%01y`, probe-confirmed) would make the variant do
  what its comment claims.
- **N2 (note, coverage intent):** https backtick in path (HTML v3, Markdown
  v2) becomes `%60` under `Url::parse`, so raw backtick reaches the oracle
  only via HTML variant 4 (tg opaque query, backtick verbatim) and the
  deterministic F1 case. Again no divergence — expected value is the `%60`
  form and the oracle preserves it.

(Minor wording note, no action: the host-space case comment “both emission
paths converge” overstates reachability — the IR path cannot even construct
a spaced-host `Url`; only the standalone `&str` helpers can emit that markup.
The expectation itself is correct.)

### F4 — Standalone byte pin: mutant killed (verified independently)

`test_link_emits_raw_space_control_and_backtick_verbatim`
(`html.rs:210`) pins `link("https://e.com/a b\tc\u{1}\`d(e)", "x")` emitted
with space/tab/`\x01`/backtick verbatim. My own mutant — adding
`' ' => buf.push_str("%20")` to `write_attribute`
(`crates/teloxide-renderer/src/render/html.rs:103`) — made exactly this test
fail (`left: …/a%20b…`, 58 passed / 1 failed for the full renderer suite),
i.e. the pin uniquely kills the `%20`-escape mutant as claimed. Mutant
reverted; `render/html.rs` sha256 before/after identical
(`9ef8f3a3…a6b3aa2`), `git diff` empty, suite green again (59/59).

## Test runs

All cargo runs used `TMPDIR=/home/chechulin/Projects/teloxide-audit-wt/target/tmp`
per machine policy. HEAD verified `e833225cbf6617bfde19c5d264ecb62e2c089596`.

| Command | Result |
|---|---|
| `cargo test -p teloxide-renderer --lib` | **PASS** — 59 passed, 0 failed |
| Mutant `%20` in `write_attribute`, then `cargo test -p teloxide-renderer --lib` | **FAIL as intended** — 58 passed, 1 failed (only the new byte pin); reverted, sha256-identical restore, `git diff` empty, re-run **PASS** 59/59 |
| `cargo test --manifest-path fuzz/entity-proptest/Cargo.toml --features tdlib-oracle --no-run` | **PASS** — harness compiles incl. `tdlib_roundtrip` test target |
| `cargo clippy --manifest-path fuzz/entity-proptest/Cargo.toml --features tdlib-oracle --all-targets -- -D warnings` | **FAIL (pre-existing, unrelated)** — `clippy::double_must_use` at `fuzz/entity-proptest/src/lib.rs:118`, a file untouched by this commit (local nightly 1.96); supplementary run with `-A clippy::double-must-use` **PASS**, and `cargo clippy -p teloxide-renderer --all-targets -- -D warnings` **PASS** |
| `cargo fmt --all -- --check` | **PASS** — no output |
| `url` 2.5.9 scratch probe of every generator variant (external, deleted) | **PASS** — normalizations in F3 byte-confirmed |
| Oracle execution (`tdlib_html_attribute_whitespace_and_controls`, proptest round-trips) | **NOT RUN / BLOCKED locally** — `TDLIB_MARKDOWN_ORACLE` unset, no local oracle binary; execution is CI-only via the `differential` job in `entity-tdlib-oracle.yml` (pinned rev `f10611ee…`, builds TDLib, runs `cargo test --features tdlib-oracle`). This review's TDLib-side verdicts are source-derived from that rev, not executed. |

Final: **accept-with-notes** (notes N1/N2; no blocking findings).
