# HUNTR fix review — commit `fc5dd8cd` (renderer hunt R03/R04/R05)

Independent adversarial review of `fc5dd8cd5` ("fix(renderer): hunt
R03/R04/R05 — pre-lang policy alignment, injective tg query encoding,
mention escaping") at HEAD `fc5dd8cd` in worktree `teloxide-audit-wt`,
against `docs/audit/batches/HUNT-renderer-serde.md` (R03/R04/R05).
Diff scope verified with `git show fc5dd8cd`: only
`crates/teloxide-renderer/src/{html,markdown}.rs`,
`crates/teloxide-renderer/src/render/markdown.rs`, and three rows in
`docs/audit/defects.md`. No source file was left modified by this review
(see Test runs; unrelated parallel-session edits in
`teloxide-core` were not touched).

## Verdict

**accept-with-notes** — all three fixes are correct at the byte level,
the new pins are genuine (the R05 verbatim-mention mutant is killed by
the shipped pin), and no regression was found in legitimate inputs.
Notes are non-blocking: the R03 policy is duplicated rather than
shared, the standalone R03 pin omits the backtick/backslash lang cases
(covered here by probe), the R04 `%` encoding intentionally changes
bytes for values containing a literal `%`, and `defects.md` records
R03/R05 one severity notch above the hunt report.

## Findings

### R03 — standalone `code_block_with_lang` aligned with IR pre-language: correct

- Site: `crates/teloxide-renderer/src/markdown.rs:119-126` now strips
  `'\r' | '\n'` from `lang` and applies `escape_code` (whose per-char
  escaper at `markdown.rs:162-167` escapes only `` ` `` and `\`, other
  reserved chars verbatim). This is the same two-char escape set and
  the same CR/LF skip as IR `write_pre_language`
  (`render/markdown.rs:139-149`). Filter-then-escape (standalone) vs
  skip-during-escape (IR) are equivalent because the escape set is
  disjoint from CR/LF.
- Corpus equivalence (probe, see Test runs): for 13 langs — `""`, `` "`" ``,
  `"\\"`, `"a`b\\c"`, `"[python]"`, `"c++"`, `"a.b_c"`, `"ru`st"`,
  `r"ru\st"`, `"ru\nst\r"`, `"\n"`, `"\r\n"`, `"a\rb\nc`d\\e[f].g++"` —
  standalone output equals IR `Pre(Some(lang))` start tag followed by
  `x\n\`\`\`` in every case. Explicit pins probed:
  lang `` "`" `` → ```` ```\` ````; lang `"\\"` → ```` ```\\ ````.
- Updated legacy pin (`markdown.rs:296-302`): `"[python]"` is now
  emitted verbatim instead of `\[python\]`, plus `ru\nst\r` → ```` ```rust ````
  and `c++` verbatim. Consistent with the IR policy and with the
  existing IR pin (`render/markdown.rs:199-210`). No other in-tree
  caller pins the old over-escaped bytes (grep over `crates/` finds
  only the definition and this test).
- Note (non-blocking): the standalone and IR policies are parallel
  code, not a shared helper — equivalence holds today by inspection
  and probe, but nothing structural prevents future drift. The
  standalone pin also lacks the single-backtick / single-backslash
  lang cases (the IR test and `test_escape_code` at
  `markdown.rs:391-394` cover the escape set itself). Suggest adding
  those two asserts to `test_code_block_with_lang` or routing both
  paths through one helper in a follow-up.

### R04 — `%` encoded in tg query destinations (injectivity): correct

- Site: `render/markdown.rs:112-128`. The added `'%' => "%25"` arm
  (lines 121-124) is a single left-to-right char pass, so generated
  sequences are never re-encoded. The encoding is injective on the
  special alphabet: a literal `%` in the output only ever introduces
  `%25`/`%26`/`%23` as an encoded unit, so a literal `%26` can no
  longer collide with an encoded `&`.
- Probed pairs (distinct outputs, as required):
  `a%26b&c` → `a%2526b%26c` vs `a&b` → `a%26b`;
  hunt pair `x&unix=999` → `x%26unix=999` vs `x%26unix=999` →
  `x%2526unix=999`. Also `%` → `%25`, `%25` → `%2525`, `%26` → `%2526`,
  `a%23b#c` → `a%2523b%23c`, and `\` / `)` escapes unchanged.
  The shipped pin (`render/markdown.rs:188-195`) asserts the first
  pair end-to-end through the `DateTime` tag.
- Legitimate values unchanged (probed byte-identical):
  `12345`, `wDT`, `dd.MM.yyyy HH:mm`, `yyyy-MM-dd`, `HH:mm:ss`, `""` —
  none contain `%`, `&`, `#`, `\`, or `)`, so the new arm cannot fire.
- Note (non-blocking, intentional): any value containing a literal
  `%` changes bytes (e.g. a pre-encoded `%26` supplied by a caller now
  renders as literal `%26` after percent-decoding, not as `&`). That
  is the injectivity fix working as intended for raw field values.
  The shared helper also covers the `CustomEmoji` id path
  (`render/markdown.rs:82`) — inspection only, no dedicated pin; the
  change is consistent there. Whether Telegram percent-decodes before
  or after query splitting remains the pre-existing TG-SILENT
  boundary recorded in the hunt (R04); this fix removes the
  byte-collision that made the answer matter for literal `%26`.

### R05 — HTML `user_mention_or_link` escapes the mention form: correct

- Site: `html.rs:145-153` now returns `escape(&mention)` (was verbatim
  `mention`). `escape` (`html.rs:125-141`) encodes `&`, `<`, `>` —
  sufficient for element-text context; quotes need no encoding outside
  an attribute. Probbed: username `x</b><script>alert(1)</script>` →
  `@x&lt;/b&gt;&lt;script&gt;alert(1)&lt;/script&gt;` (no raw leak);
  `a&b<c>` → `@a&amp;b&lt;c&gt;`.
- Normal case byte-identical: username `abcd` → `@abcd` (probed, and
  pinned by the pre-existing assert at `html.rs:270`).
- Markdown twin untouched by the diff and probed unchanged:
  `markdown::user_mention_or_link` (`markdown.rs:212-217`,
  `Some(mention) => escape(&mention)`) still yields
  `@x</b\><script\>` for `x</b><script>` and `@abcd` for `abcd`.
- Shipped pin at `html.rs:286-296` is a genuine regression guard:
  the verbatim-mention mutant fails it (see Test runs).

### Bookkeeping note

`docs/audit/defects.md` records HUNT-R03 and HUNT-R05 as severity
"medium"; the hunt report rates both low-medium. Cosmetic mismatch,
no code impact.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt` with
`TMPDIR=$PWD/target/tmp`.

| Command | Result |
|---|---|
| `git show fc5dd8cd` | diff inspected; scope as in Verdict |
| `cargo test -p teloxide-renderer` (at HEAD, before probes) | PASS — 58 passed, 0 failed |
| Temporary probe test `audit_probe_r03_r04_r05` injected into `render/markdown.rs` tests via `target/tmp/inject_probe.py` (read-before-write: backup + sha256 recorded in `target/tmp/`), covering the R03 13-lang corpus equivalence + single-backtick/backslash pins, R04 injectivity pairs/legit values, R05 hostile/normal/markdown-twin | PASS — 1 passed (58 filtered out) |
| Probe restore (`inject_probe.py restore`) | sha256 `62da356d…a9d853` identical before/after; `git diff` on the file empty |
| R05 mutant via `target/tmp/mutant_r05.py`: `escape(&mention)` → verbatim `mention`, then `cargo test -p teloxide-renderer html::tests::user_mention_link` | FAIL as required — left `@x</b><script>alert(1)</script>` vs right `@x&lt;/b&gt;&lt;script&gt;alert(1)&lt;/script&gt;` at `html.rs:293` (mutant killed) |
| Mutant restore (`mutant_r05.py restore`) | sha256 `48ec6951…11af` identical before/after; `git diff --exit-code` clean on all three renderer files vs HEAD |
| `cargo test -p teloxide-renderer` (after restores) | PASS — 58 passed, 0 failed |
| `cargo clippy -p teloxide-renderer --all-targets -- -D warnings` | PASS — clean, no warnings |

No Lean evidence was produced by this review (review-only task; the
renderer policy proofs, if required for merge, remain the maintainer's
formal gate per repo `AGENTS.md`).

**Final: accept-with-notes.**
