# B1R-02 + B1-D05 fix review — commits cbdbe2be and a5d8d2e3

Independent adversarial review of:

- `cbdbe2be2d47378ecc08983bba40a8280ec73eb9` — "fix(core): B1R-02 honest
  FileMeta.size Option instead of u32::MAX fabrication"
- `a5d8d2e30805cdbade272ff879d49c1e04d4d6da` — "fix(core): B1-D05 encode wire
  usernames as single URL segments/query values"

against `docs/audit/candidates.md` B1R-02 (second fabricated default:
`FileMeta.size = u32::MAX` when `file_size` absent) and B1-D05 (username
semantic injection / undocumented panic in `t.me`/`tg://resolve` URL helpers
built by `format!` + `parse().unwrap()` in `user.rs`, `bot_full_info.rs`,
`story.rs`, `message.rs`).

Worktree drift note: HEAD advanced past `a5d8d2e3` during this review
(`52401460` B1-D07, `c5d4ce1e`/`fac0adef` B8-D32, plus unrelated dirty files
at times). `git diff a5d8d2e3 HEAD` over all reviewed files
(`file.rs`, `user.rs`, `story.rs`, `message.rs`, `bot_full_info.rs`, both
CHANGELOG copies) is empty, and their final sha256 values below match the
committed blobs. Unrelated concurrent work was not touched. The types-suite
count at review HEAD is therefore 450 (449 at `a5d8d2e3` + 1 B1-D07 test),
explained in Test runs.

Final sha256 of reviewed files:

- `file.rs` `6875ae1b591332f261b30c5aee791f98ddeff9bd40a0f48f26db00d50844fd9d`
- `user.rs` `36f05a7ac5a21882ae69bf8b640b38ea9a6696d8247484cf7bb76d5f4641e958`
- `story.rs` `59261d16a262927dffb49a783f1fd7f7ff8f00e08e7d5928c854e78237aac885`
- `message.rs` `77874016295175a2cda696fea79256d29a9d9189cbf986fbc90321992b82dea2`
- `bot_full_info.rs` `1fc341604e5c884334718b919daf0ae343a3644024f701fbf8521fe813cf7c03`

## Verdict

**B1R-02 (`cbdbe2be`): reject as-is** — the semantic fix is correct
(`Option<u32>` with `default` + `skip_serializing_if`, mutant killed,
workspace `cargo check` and the types suite green, changelog pairs in
sync), but the commit breaks the `File` doctest: the hidden helper line in
the same doctest (`file.rs:103`, `size: 0`) was not updated to
`size: Some(0)` when the visible line was changed to `Option<u32>`.
`cargo test -p teloxide-core --doc` fails 34/35, and CI runs `--doc`
(`.github/workflows/ci.yml:264-267`, non-MSRV legs). The author's
"workspace check clean" claim is literally true for
`cargo check --all-targets` (which does not compile doctests) but does not
cover this. One-line repair required before merge; after it, B1R-02 is
acceptable (stale-comment notes below are non-blocking).

**B1-D05 (`a5d8d2e3`): accept-with-notes** — all three hostile-username
pins discriminate (format+parse mutants killed locally at user, story and
message sites, each restored byte-identical); `path_segments_mut` /
`query_pairs_mut` output was probe-verified across 20 hostile usernames;
`BotFullInfo` panics are documented with `_opt` variants present and
`tme_url` delegating to the encoded `User` helper with no duplicate
`format!`. Notes (non-blocking): (N1) usernames that are exactly `.`,
`..` or empty collapse in `path_segments_mut` instead of forming a segment
(dead/wrong link for already-invalid wire values; no query/fragment
injection results); (N2) no committed hostile pin directly on
`BotFullInfo::tme_url` — coverage is transitive via delegation; (N3)
`mention()`'s `# Panics` section does not steer to `mention_opt()`.

**Overall: reject** until the B1R-02 doctest line is fixed. B1-D05 alone
would be accept-with-notes.

## Findings

### B1R-02

#### 1. `Option<u32>` semantics — correct, including flatten and explicit null

`file.rs:92-93`:

```rust
#[serde(rename = "file_size", default, skip_serializing_if = "Option::is_none")]
pub size: Option<u32>,
```

Reviewer probe (temporary external test file, run with `--nocapture`, then
deleted; source kept at `target/tmp/review-b1/probe_test.rs`) verified the
actual wire behaviour, beyond the committed pins:

| Input | `size` | Serialized |
| --- | --- | --- |
| `file_size` absent | `None` | field omitted (no `null`) |
| `"file_size":null` | `None` | field omitted |
| `"file_size":0` | `Some(0)` | `"file_size":0` |
| `"file_size":42` | `Some(42)` | `"file_size":42` |

Serialization through `File` (where `FileMeta` is `#[serde(flatten)]`) also
omits `file_size` when `None`
(`{"file_id":"F","file_unique_id":"U","file_path":"P"}`) and round-trips
back to `None`; with `Some(42)` the field is present. So absent vs zero vs
explicit `u32::MAX` are now all distinguishable — exactly the honesty the
candidate asked for. The committed `no_file_size` test pins missing→`None`
plus omit-on-serialize (on `FileMeta` directly), and `no_file_path` /
`full_file` pin `Some(42)`. Explicit-null input normalizing to absent on
re-serialize is the documented `skip_serializing_if` design, not a defect.

Mutant killed locally: restoring a missing→`Some(u32::MAX)` fallback
(`default = "mutant_fallback"` returning `Some(u32::MAX)`) makes
`no_file_size` FAIL with `left: ... size: Some(4294967295)` vs
`right: ... size: None` at `file.rs:139`. Restored byte-identical
(sha256 `6875ae1b…44fd9d` before and after; script
`target/tmp/review-b1/mutant.py`, case `b1r02_file`).

#### 2. BLOCKER — `File` doctest broken by cbdbe2be (`file.rs:103`)

The doctest on `Deref for File` was half-updated: line 108 now reads
`let file_size: Option<u32> = file.size;` but the hidden setup line 103
still constructs `size: 0`. Against `Option<u32>` that is a type error:

```
error[E0308]: mismatched types
  --> crates/teloxide-core/src/types/file.rs:104:138 (doctest line)
   | ... size: 0 }, ...
   |          ^ expected `Option<u32>`, found integer
```

`cargo test -p teloxide-core --doc`: **34 passed, 1 failed** — the only
failure is `types::file::File (line 100)`. Attribution is unambiguous:
at `cbdbe2be^`, `size: 0` was correct for `size: u32` and the visible line
was `let file_size: u32`; the commit changed the type and the visible line
but missed the hidden helper. CI exercises this: `ci.yml:264-267` runs
`cargo test --locked --doc` on every non-MSRV leg. A repo-wide grep for
`FileMeta { … size:` finds no other stale literal — this doctest line is
the sole remaining in-workspace usage the BC change missed.
Fix (not applied by reviewer): `size: Some(0)` on line 103, then re-run
`--doc`.

#### 3. Workspace usages and changelog — otherwise clean

- `cargo check --workspace --all-targets --all-features`: **PASS**
  (teloxide-core, teloxide, teloxide-storage, teloxide-renderer,
  teloxide-statistics, teloxide-auth). In-workspace literals/asserts in
  `animation.rs`, `audio.rs`, `photo_size.rs`, `sticker.rs`,
  `unique_gift.rs` were updated to `Some(…)` in the commit diff.
- Changelog pairs: `cmp CHANGELOG.md crates/teloxide/CHANGELOG.md` —
  **identical** (and the README pair too). The `[**BC**]` B1R-02 entry is
  present in both copies (added identically in the commit diff).
- The `types`-filtered suite includes the schema-check tests
  (`codegen_types_checking`, `test_rust_objects`, DOM-subset tests) and
  they pass with the new field type.

#### 4. Minor stale comments (non-blocking)

- `sticker.rs:536-538` still claims "`FileMeta` deliberately synthesizes a
  `file_size` fallback when absent — documented sentinel behavior". After
  B1R-02 that is false; the test passes regardless, but the rationale for
  not asserting full-object equality is now obsolete.
- `codegen/schema_check/rust_types_check_codegen.rs:1220-1221` keeps the
  `IgnoreFieldRequiredName { field_name: "file_size" }` exception with the
  comment "file_size has a fallback". The schema tests pass; the comment
  (and possibly the exception's necessity) is stale. Harmless, worth a
  tidy-up alongside the doctest fix.

### B1-D05

#### 1. `User::tme_url` — single encoded segment, mutant killed

`user.rs:73-77` builds `https://t.me` via `path_segments_mut().push(...)`
with `Option` propagation (no `unwrap` on the parse path; the constant
base parse cannot fail for an https URL). Committed pin
(`a/b?x=1#frag`) asserts path `/a%2Fb%3Fx=1%23frag`, `query() == None`,
`fragment() == None`, plus a normal-name control.

Format+parse mutant (restore
`format!("https://t.me/{}", …).parse().unwrap()`) FAILS the pin:
`left: "/a/b"` vs `right: "/a%2Fb%3Fx=1%23frag"` (`user.rs:187`).
Restored byte-identical (sha256 `36f05a7a…e4641e958`).

Probe-verified outputs (20 hostile names; user/message columns): `/`→`%2F`,
`?`→`%3F`, `#`→`%23`, `\`→`%5C`, space→`%20`, `%`→`%25` (so a literal
`a%2Fb` becomes `a%252Fb`, no double-decoding), non-ASCII→UTF-8 percent
(`héllo`→`h%C3%A9llo`), `/abs`→`%2Fabs`, `../evil`→`..%2Fevil` (single
segment, no traversal, since the slash is encoded and the whole segment is
not `..`). Query and fragment were absent in every non-degenerate case.

`=` (and `&`) are **not** encoded by the url crate in path segments
(`a&b=c` → `/a&b=c`). Evaluated safe: in a path segment `&`/`=` are
sub-delimiters with no structural role; a query can only begin at an
unencoded `?` and a fragment at `#`, both of which are encoded. The
committed pin's `x=1` staying literal inside `%3Fx=1%23frag` demonstrates
exactly this. No injection remains via `=`.

#### 2. `Message::url_of` — same encoding, dependents inherit the fix

`message.rs:3431-3449` pushes the username (or `c`/bare-id for private
channels, probe-verified `/c/1234567890/5` unchanged) and the message id as
segments; the old UNWRAP comment justifying format+parse by Telegram's
username regex is removed. Committed pin asserts
`/a%2Fb%3Fx=1%23frag/5` with no query/fragment. Reviewer format+parse
mutant for the `Some(username)` branch FAILS it (`left: "/a/b"` vs
`right: "/a%2Fb%3Fx=1%23frag/5"`); restored byte-identical (sha256
`77874016…d82dea2`). Dependents `Message::url` (`message.rs:3379`) and
`comment_url_of` (`message.rs:3496-3499`, which sets an integer-only
`comment=` query *after* the encoded base) inherit the protection.

#### 3. `Story::url` — query_pairs round-trip, exactly one `story` param

`story.rs:32-38` uses `query_pairs_mut().append_pair("domain", …)`.
Committed pin decodes pairs and asserts exactly
`[("domain", "gnome&story=999"), ("story", "420")]` — decoded domain equals
the original username and there is exactly one `story` pair. Reviewer
mutant (manual `set_query(format!("domain={username}&story={id}"))`, i.e.
the pre-fix injection) FAILS it, producing a forged pair:
`[("domain","gnome"), ("story","999"), ("story","420")]`. Restored
byte-identical (sha256 `59261d16…aac885`).

Probe: for all 20 hostile names (`&`, `=`, `+`, `#`, `?`, `/`, space, `%`,
unicode, backslash, `~`, `@`, `:` …) the decoded pairs were always exactly
`[("domain", <original username>), ("story", "420")]` — e.g.
`gnome&story=999` encodes raw as `gnome%26story%3D999`, `a b` as `a+b`
(form encoding, which `query_pairs()` correctly decodes back to a space).

#### 4. `BotFullInfo` — documented panics, `_opt` variants, delegation

- `_opt` variants all exist (`username_opt` `bot_full_info.rs:81`,
  `mention_opt` `:87`, `tme_url_opt` `:93`); they pre-existed the commit
  and are retained.
- `# Panics` sections present on `username()` (`:69-73`, steering to
  `username_opt`), `mention()` (`:99-102`) and `tme_url()` (`:110-114`,
  steering to `tme_url_opt`). Note N3: `mention()` does not name
  `mention_opt()` as the non-panicking alternative.
- `tme_url()` (`:116-118`) is `self.tme_url_opt().expect("Bots must have
  usernames")`, and `tme_url_opt()` (`:93-95`) is `self.user.tme_url()` —
  delegation to the encoded `User` helper, no duplicate `format!` in
  `bot_full_info.rs` production code (grep-confirmed). Note N2: there is no
  committed hostile-username pin on `BotFullInfo` itself; a future
  Bot-local format+parse revert would not be caught by the committed
  suite (the normal-name test at `:167` would still pass). Coverage is
  transitive via the `User` pin plus code inspection.

#### 5. No remaining username format+parse in `types/*.rs`

Grep over `crates/teloxide-core/src/types` for `t.me/` and `tg://resolve`:
production hits are only the constant base parses
(`Url::parse("https://t.me")`, `Url::parse("tg://resolve")`, both with
`.ok()?` propagation) plus docs/tests literals. Broader grep for
`Url::parse(format!(…))` / `parse().unwrap()` in production code finds one
remaining site: `user_id.rs:19`
`Url::parse(&format!("tg://user/?id={self}")).unwrap()` — `self` is
`UserId(u64)`, whose `Display` is decimal digits only; it cannot inject
structure or fail to parse, and it is not username-derived, so it is
outside B1-D05's scope. (The `example.com/{n}` hit in
`inline_keyboard_markup.rs:93` is a test helper over an integer.) No
`format!`+`parse().unwrap()` on a username remains.

#### 6. Note N1 — degenerate dot/empty usernames collapse (probe-verified)

For usernames that are exactly `.`, `..` or `""`, `path_segments_mut`
applies WHATWG dot-segment handling instead of forming a segment:
`User::tme_url` yields `https://t.me/` and `Message::url_of(.., ".", 5)`
yields `https://t.me/5` (the message id becomes the first segment). This
is a wrong/dead link, but only for values that can never be valid Telegram
usernames (5–32 chars of `[A-Za-z0-9_]`); it produces no query/fragment
injection and cannot be aimed at another user's path (`../evil` and
`a/../b` are safely single encoded segments, per probe). `Story::url` is
unaffected (`domain=.`/`..` preserved in the query). Non-blocking for
B1-D05's severity; if a literal "always one segment" guarantee is wanted,
empty/dot segments would need a special case.

## Test runs

All cargo invocations with `TMPDIR=$PWD/target/tmp` in
`/home/chechulin/Projects/teloxide-audit-wt`. Mutants were applied by
read-before-write scripts in `target/tmp/review-b1/mutant.py` (sha256
recorded before, backup written to `target/tmp/review-b1/*.bak`, mutant
sha256 printed, file restored in a `finally` block and sha256 re-verified;
script aborts if the pre-mutant sha256 does not match the committed blob).
The URL/FileMeta probe was a temporary external test file copied from
`target/tmp/review-b1/probe_test.rs`, run, and deleted (verified absent
afterwards).

| Command | Result |
| --- | --- |
| `cargo test -p teloxide-core --lib types` | PASS — 450 passed, 0 failed, 1 ignored at review HEAD (`fac0adef`/`c5d4ce1e`); 450 = 449 at `a5d8d2e3` + 1 unrelated B1-D07 test (`52401460`). Includes the three hostile pins and the schema-check tests matched by the `types` filter. |
| `cargo clippy -p teloxide-core --lib --all-features -- -D warnings` | PASS (clean) |
| `cargo check --workspace --all-targets --all-features` | PASS — all workspace crates checked (does not compile doctests; see next row) |
| `cargo test -p teloxide-core --doc` | **FAIL — 34 passed, 1 failed**: `types::file::File (line 100)` E0308, `size: 0` expected `Option<u32>` (`file.rs:103`). Attributable to `cbdbe2be`. This is the sole reason for the reject verdict. |
| Mutant B1R-02: missing `file_size` → `Some(u32::MAX)` fallback, then `no_file_size` | FAIL as required (`Some(4294967295)` vs `None`); restored byte-identical, sha256 `6875ae1b…44fd9d` |
| Mutant B1-D05 user: `tme_url` back to `format!(…).parse().unwrap()`, then `tme_url_encodes_hostile_username_as_single_segment` | FAIL as required (`"/a/b"` vs `"/a%2Fb%3Fx=1%23frag"`); restored byte-identical, sha256 `36f05a7a…e4641e958` |
| Mutant B1-D05 story: `set_query(format!("domain={username}&story={id}"))`, then `url_encodes_hostile_username` | FAIL as required (forged `[("story","999")]` pair); restored byte-identical, sha256 `59261d16…aac885` |
| Mutant B1-D05 message: format+parse branch for `Some(username)`, then `url_of_encodes_hostile_chat_username_as_single_segment` | FAIL as required (`"/a/b"` vs `"/a%2Fb%3Fx=1%23frag/5"`); restored byte-identical, sha256 `77874016…d82dea2` |
| Reviewer probe (`--test b1_review_probe -- --nocapture`, 20 hostile usernames + FileMeta matrix; file deleted after) | PASS (2/2 probe tests) — outputs cited in Findings: `/ ? # \ space %` encoded, query/fragment absent, `&`/`=` literal-but-safe in path, Story pairs round-trip with exactly one `story`, `.`/`..`/`` collapse (N1); FileMeta missing/null→`None`+omitted (also through `File` flatten), `0`→`Some(0)`, `42`→`Some(42)` |
| `cmp CHANGELOG.md crates/teloxide/CHANGELOG.md` | PASS — identical (README pair also identical) |
| Grep `t.me/` / `tg://resolve` / `Url::parse(format!` over `types/*.rs` | PASS — no production username format+parse left; sole remaining production `format!`+parse is `user_id.rs:19` over a `u64` id (digits only, safe, out of scope) |
| Lean formal gate | NOT RUN — outside the prescribed review scope; no proof claim made either way |

Final state check: sha256 of all five reviewed production files unchanged
from the committed blobs after every mutant (listed at the top); no
reviewer edits remain in production sources. The only files added by this
review are this report and the scratch scripts/backups/probe source under
`target/tmp/review-b1/` (git-ignored).

**Final: reject** — B1R-02 needs the one-line doctest repair
(`size: Some(0)` at `file.rs:103`) and a `--doc` re-run; B1-D05 is
accept-with-notes (N1 dot/empty-segment collapse, N2 no direct BotFullInfo
hostile pin, N3 `mention()` doc steering).
