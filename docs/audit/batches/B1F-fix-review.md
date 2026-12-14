# Independent review — Batch F fixes: B1-D07, B8-D32, B1-D02

Commits reviewed at HEAD `3888fc12`:

- `52401460` fix(core): B1-D07 eight-shape exclusivity on the legacy `InputMessageContent` path
- `c5d4ce1e` fix(renderer): B8-D32 MarkdownV2 code/pre escape only backtick and backslash
- `b9938d60` fix(core): B1-D02 reject duplicate keys in manual `Value` dispatch paths

Method: `git show` of each commit, adversarial transient probes (integration-test
files copied from `target/tmp/`, run, then deleted), and one mutant per commit
(scripts in `target/tmp/mutant_*.py`, read-before-write, original backed up to
`target/tmp/*_backup.rs`, restored and verified with `sha256sum -c`). Tree is
clean after the review except the pre-existing untracked
`scripts/audit_inventory.py`.

## Verdict

**reject** — B1-D07 is blocking as committed (Finding 1). B8-D32 and B1-D02 are
acceptable with the non-blocking notes below.

## Findings

### Blocking

1. **B1-D07 makes the `Venue` variant unreachable via deserialization.**
   `decode_existing` (`crates/teloxide-core/src/types/input_message_content.rs:154-168`)
   feeds raw field presence into `message_policy::select_input_content_shape`:
   shape 2 = `latitude || longitude`, shape 3 = `address`. A legitimate Venue
   payload must carry all of latitude, longitude, title and address
   (`InputMessageContentVenue`, mandatory fields), so it always sets two shapes
   and is rejected as "conflicting shapes". Probe results (transient test):

   - `{"latitude":1.0,"longitude":2.0,"title":"t","address":"a"}` → **ERR** "input message content has conflicting shapes"
   - same payload without `title` → ERR (same)
   - consequently a serialized `InputMessageContent::Venue` value cannot round-trip:
     serializing it and deserializing through `InputMessageContent` always fails.

   The shared selector was designed for the rich branch (any legacy discriminant
   alongside `rich_message` conflicts; overlapping mandatory fields inside one
   legacy shape do not matter there). Reusing the raw-presence mapping on the
   legacy path conflates mandatory Venue fields with the Location shape. The
   new pin even asserts `location + venue (address)` is a conflict, but that
   payload shape is a prefix of every legitimate Venue.

   Note on the baseline: pre-fix, the untagged legacy enum order
   (Text, Location, Venue; no `deny_unknown_fields`) would have matched
   `Location` first and silently dropped title/address — also wrong, differently.
   The correct repair is not a revert: compute mutually exclusive *complete-shape*
   predicates on the legacy path (e.g. Venue := `address` present, with the
   struct decoder enforcing the rest, and Location := `latitude||longitude`
   present without a Venue shape), or special-case a complete Venue before the
   selector, and add a single-shape Venue decode/round-trip pin. All other
   single shapes probed decode correctly (Text+entities, Location, Contact,
   Invoice, Widget `{"html":…}`, SharedWidget `{"widget_id":…}`), and the
   conflict pins behave as intended.

   Verified otherwise for B1-D07:

   - NO_DISCRIMINATOR fallthrough preserved: `{}`, `{"unknown_field":1}` and
     `{"title":"t"}` all produce the old legacy untagged error
     ("data did not match any variant of untagged enum LegacyInputMessageContent"),
     not the new conflicting-shapes error.
   - html/widget paths intact in probes (single `html` → `Widget`,
     single `widget_id` → `SharedWidget`, `html`+`widget_id` → conflict error;
     `selected == 6/7` dispatch unchanged).

2. **Mutant (B1-D07)** — disabling the conflict check
   (`false && selected == CONFLICTING_DISCRIMINATORS`) fails
   `conflicting_legacy_shapes_are_rejected` as required:
   `{"message_text":"hi","latitude":1.0,"longitude":2.0}` decoded as `Text`.
   Original sha256 `34b9d412…f4fa6b65d`, mutant `6388dc50…d285`, restored and
   `sha256sum -c` OK.

### B8-D32 — accept with notes

Verified:

- Depth tracking (`render.rs:310-344`): Code/Pre `Start` increments depth before
  writing the tag, `End` does `saturating_sub(1)` before writing the tag, so the
  first character inside a span and the first character after it are classified
  correctly. `MidNewLine` (only ever generated for Blockquote/ExpandableBlockquote,
  `render.rs:194`) does not touch depth; probe of Code-inside-Blockquote spanning a
  newline (`"x.y\nz_w"`) kept characters after the newline in code context
  (`` ` "**>`x.y\n>z_w`" `` — underscore verbatim). Multiline Pre likewise stays
  inside. Overlapping Code∩Pre entities kept code context until both ended;
  adjacent span correctly switches back (`a.b.c` with Code on `[0,3)` →
  `` `a.b`\.c ``).
- HTML path is byte-identical by construction: `render/html.rs:18,20` sets both
  `write_char_fn` and `write_code_char_fn` to the same text writer, so depth
  misclassification cannot change HTML bytes. The new pin asserts HTML output,
  and a probe with `&<>\`` inside a code span confirmed `&amp;&lt;&gt;` escaping
  with literal backslash/backtick.
- Standalone `escape_code` now delegates to the shared `write_escaped_code_char`
  (`markdown.rs:197-203`); semantics are identical to the previous inline fold
  (prefix only `` ` `` and `\`) and the existing `test_escape_code` passes.
- Mutant (markdown `write_code_char_fn` := text writer) fails
  `markdown_code_and_pre_escape_only_backtick_and_backslash` with the old
  over-escaped output (`` `a\.b\_c\*d\\e\`f` ``). Original sha256
  `2fe45ff9…2fe3f50`, mutant `10932b72…b232`, restored and `sha256sum -c` OK.

Notes (non-blocking):

- Zero-length Code entity through the unchecked `Renderer::new` leaks depth:
  End-before-Start tag ordering plus `saturating_sub` leaves `code_depth == 1`
  for the rest of the text (probe: `"a.b"` with a zero-length Code → `` "``a.b" ``,
  dot unescaped). This input is outside the supported domain (`try_new` rejects
  zero-length ranges, and unchecked construction already documents incorrect
  markup for such inputs, including end-before-start HTML tags), so it is not a
  regression for valid inputs; `saturating_sub` does prevent negative depth.
- `write_code_char_fn` field added to `pub struct TagWriter`: the commit message
  calls this construction-breaking for downstream literal constructors.
  Criticality is low in practice — grep shows only the two in-tree statics
  (`render/html.rs`, `render/markdown.rs`) construct `TagWriter`, and the type
  lives in the private `mod tag` (`render.rs:15`) with no `pub use` re-export,
  so downstream code cannot name the type or construct it literally today.
  If `TagWriter` is ever publicly exposed, a `Default`/`#[non_exhaustive]`
  story should be decided then.

### B1-D02 — accept with notes

Verified by probes (all rejected with "duplicate decoded JSON object key" unless
noted):

- RichBlock / RichTextObject / RichText: duplicate `"type"` (plain and
  `\u0074ype`-escaped), duplicate inside a nested blockquote block and inside an
  array element — all rejected; legitimate payloads still decode.
- `InputMessageContent` legacy capture: duplicate top-level `message_text`
  (plain and `\u006dessage_text`-escaped) rejected; nested duplicate inside an
  `entities` element rejected; legitimate Text+entities still decodes.
  Duplicate `rich_message` still yields `duplicate field 'rich_message'` (unchanged).
- Binary (non-human-readable) path: via RON, a duplicate-key map for both
  `RichBlock` and `InputMessageContent` is rejected, and the existing RON
  struct-form `InputMessageContent` decode (`rich_input_wire.rs:86`) still works
  — the `UniqueBinaryJsonValue` dispatch by `is_human_readable` is exercised and
  type-correct. `serde_json::from_value` (Value deserializer) legit rich decodes
  also pass via the existing test suite.
- Mutant (rich helper body := plain `Value::deserialize`) fails
  `duplicate_type_keys_are_rejected`: `{"type":"paragraph","type":"divider"}`
  decodes as `Divider` again. Original sha256 `e82e577e…2469b72f`, mutant
  `f17bd2e1…60818a`, restored and `sha256sum -c` OK.

Notes (non-blocking):

- RON round-trip of a *serialized* `RichBlock` (`(type:"paragraph",text:"hello")`)
  fails to decode both at HEAD and under the plain-Value mutant
  (`ExpectedIdentifier`) — a pre-existing JSON-centric manual-dispatch limitation
  (cf. open B1-D08), not introduced by this commit.
- Duplicate detection is inherent-boundary-limited as before: payloads already
  collapsed into a `serde_json::Value` by the caller cannot be re-checked;
  the text/binary deserializer paths (the ones patched) are covered.

Minor note applying to B1-D07 generally: shape discriminators are presence-based
(`value.get(key).is_some()`), so a cross-shape key present with JSON `null`
(e.g. `"provider_token":null` on a Text payload) now counts as a conflicting
shape instead of being ignored. This matches the pre-existing rich-selector
semantics; flagged only for completeness.

## Test runs

All with `TMPDIR=$PWD/target/tmp` in the worktree.

| Command | Result |
| --- | --- |
| `cargo test -p teloxide-core --lib types` | PASS — 451 passed, 0 failed, 1 ignored (baseline and again after mutant restorations) |
| `cargo test -p teloxide-renderer` | PASS — 58 passed, 0 failed (+ 0 doc-tests) |
| `cargo test -p teloxide-core --test rich_input_wire` | PASS — 7 passed, 0 failed (incl. RON path and duplicate numeric keys) |
| `cargo clippy -p teloxide-core -p teloxide-renderer --all-targets -- -D warnings` | PASS — clean |
| B1-D07 mutant: `conflicting_legacy_shapes_are_rejected` | FAIL as required (payload decodes as Text); restored, sha256 verified |
| B8-D32 mutant: `markdown_code_and_pre_escape_only_backtick_and_backslash` | FAIL as required (old over-escaped bytes); restored, sha256 verified |
| B1-D02 mutant: `duplicate_type_keys_are_rejected` | FAIL as required (duplicate `type` decodes as Divider); restored, sha256 verified |
| Transient probes (deleted afterwards): IMC shape matrix incl. Venue, NO_DISCRIMINATOR cases, `\uXXXX` duplicates, RON binary duplicates; renderer Pre/Code/Blockquote/overlap/adjacent/zero-length/HTML cases | Venue legit payload rejected (Finding 1); all other probed valid/single-shape and duplicate cases behave as described above |

Final verdict: **reject** (until Finding 1 is repaired; B8-D32 and B1-D02 may
land as-is with the notes recorded).
