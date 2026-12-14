# B8-D34 fix review — commit 536b6f99

Independent adversarial review of `fix(renderer): B8-D34 tg:// destination
escaping for emoji id + datetime format` (worktree `teloxide-audit-wt`),
against `docs/audit/candidates.md` B8-D34 and the parent tree.

## Verdict

**accept-with-notes**

Both named forgeries from the dossier are neutralized at the correct layer
and pinned byte-exactly: the CustomEmoji id can no longer close the
`tg://emoji` destination early (`)` / `\` are Markdown-escaped), and the
DateTime `format` can no longer forge a duplicate `unix=` parameter
(`&` → `%26`, `#` → `%23`). Ordinary http(s) destinations keep
`write_link_destination`, so legitimate `&` separators survive. The notes
below are residual surface shared with the still-open B8-D33 (space / `(`
/ newline / controls in destinations) plus one conditional encoding gap
(literal `%`); none of them re-enables either dossier reproducer under
standard split-then-decode query parsing, so none blocks this fix.

## Findings

### 1. Reproducer tests are byte-accurate; both mutants are killed locally

Independent oracle (re-derived from the template strings, then compared
with the pinned expectations):

- Emoji: middle `](tg://emoji?id=` + escaped `1) https://evil.example/ (`
  + end `)` = `](tg://emoji?id=1\) https://evil.example/ ()` — matches
  `custom_emoji_id_cannot_close_destination_early` exactly.
- DateTime: `](tg://time?unix=123&format=` + escaped `x&unix=999` + `)`
  = `](tg://time?unix=123&format=x%26unix=999)` — matches
  `datetime_format_cannot_forge_unix_param` exactly.

Mutants (renderer files only, restored, sha256 verified — see Test runs):

- Verbatim-id mutant (`buf.push_str(&custom_emoji_id.0)` replacing
  `write_tg_query_destination`): emoji test FAILED with
  left `](tg://emoji?id=1) https://evil.example/ ()` (unescaped `)` —
  the original forgery) vs pinned right; the other two tests passed,
  confirming the mutant is surgically scoped.
- Old-policy mutant (`write_link_destination` for the DateTime format):
  DateTime test FAILED with left `...&format=x&unix=999)` (forged
  duplicate param) and the legacy test FAILED with
  left `...&format=x&")\\...` vs pinned `%26` form; emoji test passed.

### 2. Completeness across tg:// destinations: no other verbatim value

`Kind` (`render/tag.rs:72-86`) is exhaustive: Bold, Blockquote,
ExpandableBlockquote, Italic, Underline, Strikethrough, Spoiler, Code,
Pre, TextLink, TextMention, CustomEmoji, DateTime. Auditing every
`write_tag` branch in `render/markdown.rs` (all `push_str`/`write!` in
Start/Mid/End templates):

- `TextMention(u64)` (`tag.rs:83`): the id is a bare `u64`; `to_string()`
  yields `[0-9]+` only, so `](tg://user?id=<digits>)` cannot contain
  `)`, `\`, `&`, `#`, space, or anything else verbatim. Safe by type —
  no escaping needed. (The IR is built from `MEK::TextMention { user }`'s
  numeric id; there is no string-typed user-id path here.)
- `DateTime { unix_time: i64, .. }`: `write!(buf, "{unix_time}")` yields
  digits and optional `-` only. Safe by type.
- `CustomEmoji(&CustomEmojiId)` where `CustomEmojiId(pub String)`
  (`teloxide-core/src/types/chat_full_info.rs:27`): unrestricted string —
  was the verbatim hole, now routed through
  `write_tg_query_destination`. Fixed.
- `DateTime` format (`Option<&str>`, from
  `MEK::DateTime.date_time_format: Option<String>`): was
  `\`/`)`-only escaping, now `write_tg_query_destination`. Fixed.
- `TextLink(&str)`: whole-URL destination via `write_link_destination`
  (escapes `\` and `)`). A caller who chooses the URL already controls
  the entire destination, so `&`/`#` inside it are legitimate URL query
  syntax, not forgery of a sibling parameter; `)` is escaped so the
  destination cannot be closed early to forge following markup. This is
  the unchanged B8-D33 general policy, correctly left alone.
- `Pre(lang)`: not a destination; `write_pre_language` escapes `` ` ``
  and `\` and strips CR/LF. Out of scope, unchanged.
- All remaining branches push only static template strings.

The HTML renderer (`render/html.rs:70-88`) already attribute-escapes both
values (`&amp;`, `&quot;`, …) and is untouched by the commit — consistent
with the candidate note "HTML path escapes both as attributes."

### 3. Legitimate values are byte-identical to the pre-fix output

Probed through the real `write_tag` path (temporary probe test, removed
afterwards, sha256 restored):

- Emoji id `"12345"` → `](tg://emoji?id=12345)` — unchanged (digits were
  already safe verbatim; no legit id contains `\`, `)`, `&`, `#`).
- Format `"dd.MM.yyyy HH:mm"` → `...&format=dd.MM.yyyy HH:mm` — space,
  `:`, and `.` are not in the escape set, so no over-escaping.
- Format `"wDT"` → unchanged; the pre-existing pin at `render.rs:433`
  (`format=wDT`) still passes in the full suite.

The only output bytes that change are for values containing `\`, `)`,
`&`, or `#` — i.e. precisely the hostile/degenerate inputs. For the
DateTime format, `\`/`)` escaping also matches the pre-fix
`write_link_destination` behavior, adding only the `&`/`#` encodings.

### 4. `%26`/`%23` justification is correct; `\&` would be the wrong layer

`&` (0x26) is absent from the crate's own MarkdownV2 reserved set
(`render/literal_policy.rs:3-24`: `! # ( ) * + - . = > [ \ ] _ `` ` ``
`{ | } ~`) and from Telegram's. Markdown-layer escaping therefore cannot
neutralize `&`'s *URI-layer* meaning: in a destination, only `)` and `\`
are recognized escapes (the B8-D33 destination policy), so `\&` would
either pass a literal backslash into the URL or be an invalid escape —
and a URI query splitter would still see the `&` delimiter. Percent-
encoding is the URI-layer mechanism for "this `&` is data, not a
separator," which is what the code comment (`markdown.rs:102-109`,
"percent-encoding of the URI query delimiters `&` and `#`") states,
albeit tersely — it does not explicitly argue against `\&`. Documentation
nit only; the mechanism is right.

Legitimate-format breakage: Telegram `tg-time` format values are a closed
set (`t`, `D`, `Dt`, `r` in this codebase,
`teloxide/src/utils/time/model.rs:50-57`); `docs/RICH_TEXT.md` defines no
free-form date-format mini-language containing `&` (it only documents the
semantic pipeline and `CustomEmojiId("123")`). The wire entity carries
`date_time_format` as a free `String`, but no known Telegram format value
contains `&` or `#`; for a hypothetical unknown future format containing
`&`, `%26` preserves the value under standard percent-decode-after-split
query parsing, whereas the pre-fix output forged a delimiter. No legit
regression.

### 5. Legacy pin update is minimal and does not mask an http regression

`renderer_escapes_dynamic_attribute_and_link_values` (`render.rs:556-597`):
the only changed expectation byte-run is inside the `tg://time` format,
`x&` → `x%26`. The http link expectation remains
`[link](https://example.com/a\\)?x=1&y=2)` — `)` escaped, `&` separator
preserved verbatim. The old-policy mutant (Finding 1) reproduced the
pre-fix left-hand side with the http part byte-identical, proving the
update is exactly the intended `&`→`%26` delta in the tg:// value and
nothing else. The test's HTML assertion (`&amp;` etc.) is unchanged.

### 6. Notes (non-blocking)

- **Literal `%` is not encoded.** Input `x%26unix=999` passes through
  verbatim (`format=x%26unix=999`), indistinguishable from an encoded
  `&`. Under standard query parsing (split on `&`, then percent-decode
  each value) this is still data, not a forged parameter, so the
  reproducer stays dead; but the encoding is not injective, and a
  hypothetical decode-whole-query-then-split Telegram parser would
  revive the forgery via a literal `%26`. Encoding `%` → `%25` (or
  validating the emoji-id charset, as the candidate's proposed fix
  suggested) would close this unconditionally. Recommend a follow-up;
  the reliance on split-before-decode is an unmodelled external boundary.
- **Space, `(`, newline, CR, and controls still pass verbatim** in both
  tg:// destinations (probed: `"a b"`, `"a(b"`, `"a\nb"`, `"a\rb"`,
  `"a\x01b"` unchanged). This is the pre-existing, still-open B8-D33
  surface ("neither escapes space/newline/controls/`(`… TG-SILENT"),
  not introduced or worsened here; note the emoji reproducer's pinned
  output itself contains raw spaces and `(`. Whether Telegram's
  destination scanner tolerates those bytes is unverified by any test
  here (the pins assert bytes, not Telegram acceptance). Carried by
  B8-D33; `defects.md` correctly leaves D33 open.
- **Capacity hint not updated.** `get_extra_size_for_tags`
  (`tag.rs:212-219`) still counts raw id/format length; escaped output
  can be longer (`&`→`%26`). It feeds only `String::with_capacity`
  (`render.rs:296`), so the effect is a possible realloc, never wrong
  bytes — same pre-existing pattern as HTML `&amp;` expansion. Perf nit.
- The commit does not "unify with B8-D33" or "validate emoji-id charset"
  as the candidate's proposed fix mused; it implements the narrower
  destination-escape the defects.md entry now describes. Scope is
  coherent, but the candidate text and the fix diverge — defects.md
  wording matches what shipped.

## Test runs

All runs in worktree `/home/chechulin/Projects/teloxide-audit-wt` with
`TMPDIR=$PWD/target/tmp`; mutants touched only
`crates/teloxide-renderer/src/render/markdown.rs` and were reverted
afterward.

| Run | Command | Result |
|---|---|---|
| Targeted (fixed tree) | `cargo test -p teloxide-renderer --lib -- custom_emoji_id_cannot_close_destination_early datetime_format_cannot_forge_unix_param renderer_escapes_dynamic_attribute_and_link_values` | PASS 3/3 |
| Full suite | `cargo test -p teloxide-renderer` | PASS 57/57 lib (+0 doc/other), 0 failed |
| Clippy | `cargo clippy -p teloxide-renderer --all-targets -- -D warnings` | PASS (exit 0, no warnings) |
| Mutant 1: verbatim emoji id | same targeted filter | FAIL as required: emoji test only (left shows unescaped `1) https://evil…`) |
| Mutant 2: old link policy for format | same targeted filter | FAIL as required: DateTime + legacy tests (left shows `&unix=999`, http `&y=2` intact) |
| Legit-value probe | temp `zz_probe_b8d34_review` test via real `write_tag`, `--nocapture` | PASS: `"12345"`, `"dd.MM.yyyy HH:mm"`, `"wDT"` byte-unchanged; residual verbatim probes recorded in Finding 6 |
| Restoration | `sha256sum -c` against pre-mutant hashes | PASS: `render/markdown.rs` `695ee98c…`, `render.rs` `259155e5…` both intact; `git diff -- crates/teloxide-renderer/` empty |

Notes on environment: the first mutant-1 attempt hit transient
`teloxide-core` compile errors from a concurrent session editing
`crates/teloxide-core/src/types/update.rs` in the shared worktree
(unrelated to this review; not touched). The rerun compiled and produced
the clean mutant kill above. The probe oracle was additionally
cross-checked with an independent Python re-derivation of both pinned
expectations (match).

Final: **accept-with-notes**
