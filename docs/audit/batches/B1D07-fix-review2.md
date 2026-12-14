# Independent re-review — B1-D07 fix `0d5a1aa1` (second review)

Commit reviewed: `0d5a1aa1` "fix(core): B1-D07 Venue complete-shape predicates +
explicit selector dispatch (B1F review blocker)", on top of `af788b76`.
Scope is solely the B1-D07 blocker from `docs/audit/batches/B1F-fix-review.md`
Finding 1 (Venue unreachable via deserialization); B8-D32 and B1-D02 were
already accepted with notes there and are not re-reviewed here.

Method: `git show 0d5a1aa1`, adversarial transient probe (source kept in
`target/tmp/b1d07_r2_probe.rs`, copied to
`crates/teloxide-core/tests/b1d07_r2_probe.rs`, run with `--nocapture`, then
deleted), and one mutant (script `target/tmp/b1d07r2_mutant.py`,
read-before-write, original backed up to `target/tmp/b1d07r2_backup.rs`,
restored and verified with `sha256sum -c`). All cargo runs used
`TMPDIR=$PWD/target/tmp`.

Note on tree movement during the review: a parallel merge (`97239bfc`,
origin/next reconciliation) landed on the branch while this review ran.
`crates/teloxide-core/src/types/input_message_content.rs` is byte-identical
between `0d5a1aa1` and that HEAD (`git diff 0d5a1aa1 HEAD -- <file>` empty,
sha256 `6f8190ab…bd8de` both sides), so all results below apply to the
reviewed commit's file; the `types` count difference (478 vs the 451 at
`0d5a1aa1`) is entirely from that merge. Final tree state: clean except the
pre-existing untracked `scripts/audit_inventory.py`.

## Verdict

**accept-with-notes** — the B1F blocking finding is repaired as committed.
The two notes below are inherited, non-blocking semantics already flagged in
the first review, not regressions of this commit.

## Findings

### The blocker is fixed (Venue complete-shape predicates)

`decode_existing` (`input_message_content.rs:159-163`) now computes
`venue = has("address")` and `Location := (latitude || longitude) && !venue`,
so a legitimate Venue payload sets exactly one shape. Probe results:

- Complete Venue `{"latitude":1.0,"longitude":2.0,"title":"t","address":"a"}`
  decodes as `Venue` with all four fields preserved (not `Location`, not an
  error), and a serialized `InputMessageContent::Venue` round-trips through
  `InputMessageContent` deserialization (previously impossible).
- Incomplete Venue payloads error instead of silently decoding as `Location`
  and dropping `address`: no-title → "missing field `title`"; address-only →
  "missing field `latitude`"; no-longitude → "missing field `longitude`";
  no-latitude → "missing field `latitude`".
- Venue combined with any other shape is still "input message content has
  conflicting shapes": venue+text, venue+contact, venue+widget (`html`),
  venue+shared-widget (`widget_id`), venue+invoice, and bare
  address+text all reject with that exact message.
- The in-tree pin (`conflicting_legacy_shapes_are_rejected`, lines 855-875)
  covers complete Venue, incomplete Venue, and venue+text; the previous
  `location + venue (address)` conflict case was correctly removed from the
  conflict list.

### Explicit dispatch by selected shape (arms 1-7, fallthrough only for none)

`decode_existing` (lines 179-200) now matches on `selected`: 1=Text,
2=Location, 3=Venue, 4=Contact, 5=Invoice (each via
`serde_json::from_value::<Struct>`), 6=Widget, 7=SharedWidget (inferred
`from_value`, as before). The legacy untagged decoder is reachable only via
`_` — in practice only `selected == 0` (`NO_DISCRIMINATOR`); `8` is
unreachable on this path because `shapes[7]` is hardcoded `false`.

Verified by probe:

- No-discriminator payloads keep the exact pre-existing untagged error, no
  panic: `{}`, `{"unknown_field":1}`, `{"title":"t"}` →
  "data did not match any variant of untagged enum LegacyInputMessageContent".
- Valid single shapes carrying an extra unknown field still decode to the
  correct variant for all seven shapes (Text, Location, Venue, Contact,
  Invoice, Widget, SharedWidget with `"future_unknown":…` added). None of the
  target structs uses `deny_unknown_fields` (the only hit in `src/types` is
  the unrelated `update.rs:465`), so serde's default ignore-unknown applies
  in the explicit arms just as it did under untagged decoding.
- Incomplete single-discriminator payloads now fail with the selected
  struct's missing-field error (e.g. `{"phone_number":"+1"}` → "missing
  field `first_name`", `{"latitude":1.0}` → "missing field `longitude`")
  instead of the untagged mismatch error. Still a rejection; arguably a
  better diagnostic. No probed payload changed from Ok to Err or to a
  different variant versus the intended single-shape semantics.

### Mutant (venue arm → untagged fallthrough) fails the pin as required

Removing the explicit Venue arm (script above) makes `selected == 3` fall
through to the untagged `_` arm. `conflicting_legacy_shapes_are_rejected`
then **FAILS** at the complete-Venue assertion (line 854): the payload
decodes via untagged order as `Location`, not `Venue` — the exact silent
reinterpretation the explicit dispatch exists to prevent (the incomplete-
Venue assertion would fail the same way). Original sha256
`6f8190ab…bd8de`, mutant `f1254d8d…e0`, restored from backup and
`sha256sum -c` OK; `git diff` for the file is empty afterwards.

### Rich path untouched (confirmed by reading)

The diff hunks touch only `decode_existing` and the tests; the rich branch
(lines 115-128) is unchanged. There the selector still uses the raw mapping
(shape 2 = `latitude || longitude`, shape 3 = `address`), but shape 8 is
hardcoded `true`, so `select_input_content_shape(...) != 8` whenever *any*
legacy discriminant is present — the Venue/Location overlap is irrelevant
because rich-plus-anything conflicts either way. Probes confirm:
rich alone decodes as `Rich`; rich+`address`, rich+complete-Venue
(lat/long/title/address), rich+`latitude` only, and rich+`message_text`
each reject with "conflicting shapes". Semantics preserved.

### Notes (non-blocking, inherited — not introduced by this commit)

- Discriminators are presence-based (`value.get(key).is_some()`), so a
  cross-shape key with JSON `null` counts as that shape: a Location payload
  with `"address":null` now selects Venue and fails with "invalid type:
  null, expected a string" (under `52401460` it failed as conflicting
  shapes; either way it is rejected, never silently accepted), and
  `"provider_token":null` on a Text payload yields conflicting shapes.
  Same semantics as the pre-existing rich selector; already flagged in the
  B1F review.
- A non-discriminator field is still silently ignored where the selected
  struct doesn't declare it: `{"latitude":1.0,"longitude":2.0,"title":"t"}`
  (no address) decodes as `Location`, dropping `title`. This matches the
  pre-fix untagged behavior (Location precedes Venue; `title` is not a
  discriminator for any shape) and is preserved, not introduced, by the
  explicit dispatch. Once `address` is present, `title` is enforced by the
  Venue decoder (see above).

## Test runs

All with `TMPDIR=$PWD/target/tmp` in the worktree.

| Command | Result |
| --- | --- |
| Transient probe `b1d07_r2_probe` (7 singles+unknown, Venue fields/round-trip, 5 incomplete-Venue, 6 venue-conflicts, 3 no-discriminator, 4 rich+legacy, informational null/title cases) | PASS — 1 passed; probe file deleted afterwards, source retained in `target/tmp/` |
| `cargo test -p teloxide-core --lib input_message_content` | PASS — 9 passed, 0 failed |
| `cargo test -p teloxide-core --lib types` | PASS — 478 passed, 0 failed, 1 ignored (on merged HEAD `97239bfc` that landed mid-review; 451 at `0d5a1aa1` itself per the commit message — reviewed file byte-identical, see header note) |
| `cargo test -p teloxide-core --test rich_input_wire` | PASS — 7 passed, 0 failed |
| `cargo clippy -p teloxide-core --all-targets -- -D warnings` | PASS — clean |
| Mutant: Venue arm removed → untagged fallthrough, `conflicting_legacy_shapes_are_rejected` | FAIL as required (complete Venue decodes as `Location`); restored, sha256 verified |

Final verdict: **accept-with-notes** (blocker repaired; notes above are
inherited semantics for the record, no follow-up required for this commit).
