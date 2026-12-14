# B8-D28 fix review — commit 1b43e66f

Independent adversarial review of `fix(renderer): B8-D28 escape quotes in
standalone html link href (attribute injection)`. Scope per dossier:
`docs/audit/candidates.md` B8-D28 (HIGH) — standalone `html::link` used
text escaping (`&<>`) for the `href` attribute value, so a `"` in the URL
terminated the attribute early (attribute injection), contradicting the
Telegram HTML quoting rules.

## Verdict

accept-with-notes

The fix is correct and complete for the attribute-injection defect:
both attribute-valued standalone helpers (`link`, `code_block_with_lang`)
now route through the single canonical `render::html::write_attribute`
(`& < > "` → `&amp; &lt; &gt; &quot;`). The regression test is
byte-exact and mutant-killed locally. Notes carried (non-blocking): URL
whitespace/scheme policy remains an explicitly recorded TG-SILENT
follow-up (shared with B8-D33), not addressed here by design.

## Findings

### 1. Reproducer fidelity (byte-exact, mutant killed)

`test_link_escapes_attribute_quote` pins two outputs byte-for-byte:

- `link("https://e.com/\"><script>alert(1)</script>", "x")` →
  `<a href="https://e.com/&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;">x</a>`
- `link("https://e.com/?a=\"b\"&c=<d>", "t")` →
  `<a href="https://e.com/?a=&quot;b&quot;&amp;c=&lt;d&gt;">t</a>`

Both expectations match a manual per-character application of
`write_attribute` to the inputs. Mutant check (local, renderer file
only): reverting `link` to the pre-fix body
`format!("<a href=\"{}\">{}</a>", escape(url), escape(text))` makes the
test fail with left side
`<a href="https://e.com/"&gt;&lt;script&gt;alert(1)&lt;/script&gt;">x</a>`
— exactly the dossier probe output (attribute terminated at `"`), so the
reproducer demonstrates the original breakout and the fix kills it.
`html.rs` was restored from a saved copy; sha256 before and after is
identical (`8a710331122715c0d68371ac1ec0e34f7decdc299652312f997e29e1b2491955`),
and `git diff -- crates/teloxide-renderer/` is empty after restore. The
parallel uncommitted work in
`crates/teloxide/src/dispatching/dispatcher.rs` (and other files that
appeared during this review from parallel tasks) was not touched; no
tree-wide checkout/stash was used.

### 2. Completeness — no other unescaped attribute paths in standalone `html.rs`

Grepping `crates/teloxide-renderer/src/html.rs` for `format!` with
quote-bearing templates yields exactly two attribute-valued sites, both
now on `write_attribute`:

- `link` — `href="{href}"`, `href` produced by `write_attribute(url, …)`.
- `code_block_with_lang` — `class="language-{lang_attr}"`, `lang_attr`
  produced by `write_attribute(lang, …)`.

All other `format!` sites are element-content builders with no
attributes (`bold`, `italic`, `underline`, `strike`, `blockquote`,
`expandable_blockquote` — the last has only the literal bare word
`expandable`), or text-context escaping via `escape()` (`code_block`,
`code_inline`, link text). The raw-markup fns document that the caller
string is not escaped, by contract.

`user_mention` builds `tg://user?id={user_id}` and delegates to `link`.
`UserId` is `pub struct UserId(pub u64)` with derived `Display`
(`crates/teloxide-core/src/types/user_id.rs:12`), so the interpolated
value is decimal digits (plus nothing else) — safe by type, and the
result now additionally passes through `write_attribute` inside `link`.
`user_mention_or_link`'s fallback goes through `link(user.url(), …)`
where the URL is built from the same numeric id. (Observation, outside
B8-D28's attribute scope and unchanged by this commit:
`User::mention()` returns `@username` verbatim as element content —
a text-context trust-boundary question for caller-constructed `User`
values with non-TG usernames, not an attribute path.)

For completeness, the render-IR writer's remaining non-`write_attribute`
attribute interpolations (`render/html.rs`) are `TextMention` id
(`u64` Display — digits only) and `DateTime` unix time (integer Display)
— both safe by type, both pre-existing, neither changed here.

### 3. `code_block_with_lang` refactor is byte-identical

Pre-fix: `escape(lang).replace('"', "&quot;")`. `escape` maps
`& < >` and leaves `"` untouched; the subsequent `replace` maps `"`
to `&quot;` and cannot affect the entities `escape` just produced (they
contain no `"`). The composition is therefore exactly the per-character
map `&→&amp;, <→&lt;, >→&gt;, "→&quot;`, which is `write_attribute`.
Inputs that merely look escaped (e.g. literal `&quot;`) map identically
under both (`&amp;quot;`). Byte-identical for all inputs; the existing
`test_code_block_with_lang` (lang `<html>"` → `language-&lt;html&gt;&quot;`)
stays green in the full suite.

### 4. Compatibility — render-IR path semantically unchanged

The diff to `render.rs` / `render/html.rs` is visibility plus
documentation only: `mod html` → `pub(crate) mod html` (with comment)
and `fn write_attribute` → `pub(crate) fn write_attribute` (with doc
comment). No function body, signature semantics, or call site changes.
`pub(crate)` does not widen the public API: `render::html` remains
unnameable outside the crate (`lib.rs` exposes `pub mod render` and
`pub mod html` for the standalone helpers, but not `render::html`).
The full renderer suite (55 tests, including
`renderer_escapes_dynamic_attribute_and_link_values`,
`test_render_pre_with_lang`, and `attributes_are_escaped`) is green.

### 5. Whitespace/scheme residual — correctly labelled TG-SILENT, not silenced

`write_attribute` passes spaces, newlines, controls, and arbitrary
schemes through unchanged. This is explicitly recorded as a follow-up
in both the commit message and the `defects.md` B8-D28 row ("URL
whitespace/scheme policy remains TG-SILENT follow-up", shared with
B8-D33) — surfaced, not hidden.

Checked for a missed Telegram requirement:

- Official Bot API formatting page, HTML style section
  (core.telegram.org/bots/api/formatting, fetched during this review):
  supported tags and the named entities `&lt; &gt; &amp; &quot;` are
  listed (confirming `&quot;` is supported, as the commit states), but
  no scheme allowlist and no whitespace rule for `href` values are
  specified. The page notes clients show an alert with the full URL
  before opening an inline link. So TG-SILENT is accurate at spec
  level; a scheme policy for this `&str` builder would be invented
  policy, not a TG requirement the dossier missed.
- `docs/RICH_TEXT.md` (lines 52–54): the scheme/dot classification there
  is about alias-vs-literal resolution in the rich-text frontend, with
  "the application … owns the final URL" (typed `url::Url` bindings) —
  it imposes no scheme policy on the standalone `html::link` helper and
  was not missed.

Residual risk is therefore spec-conformance/UX (a URL with raw
whitespace or an exotic scheme may be rejected or normalized by TG
clients), not attribute injection: breakout requires `"`, which is now
escaped unconditionally, and `'`/`=` are inert inside a double-quoted
attribute.

### 6. Lean boundary

No new proof is claimed by the commit, consistent with the stated
boundary (attribute escaping reuses the existing canonical helper;
executable byte pins are the evidence). Nothing in the change alters a
proven invariant's statement; visibility widening only.

## Test runs

All runs in worktree `/home/chechulin/Projects/teloxide-audit-wt` with
`TMPDIR=$PWD/target/tmp`:

- `cargo test -p teloxide-renderer test_link_escapes_attribute_quote` —
  PASS (1 passed) on the fixed code.
- Mutant (pre-fix text-escape `href` in `link`) — test FAILS as expected,
  left side reproduces the original breakout byte-for-byte; file
  restored, sha256 verified identical before/after (see Finding 1).
- `cargo test -p teloxide-renderer` — PASS, 55 passed / 0 failed
  (doc-tests 0). Includes `test_code_block_with_lang`,
  `test_user_mention`, and the render-IR attribute tests.
- `cargo clippy -p teloxide-renderer --all-targets -- -D warnings` —
  PASS, clean.
