# HUNTIQR fix review — commit 094746bb (InlineQueryResult IR wire differential)

Reviewed commit: `094746bbe37e3bf91fe033786c54ad141912606f` in worktree
`/home/chechulin/Projects/teloxide-audit-wt` (HEAD verified at review start and end;
`crates/teloxide-core/src/types/inline_query_result.rs` clean before mutants,
sha256 `fc9fae8f1b32fca70399b3ca31f8eee089ad932373d7c20519a8e81531f197ee`).
Diff reviewed with `git show 094746bb`: test-only change (+171 lines,
`variant_tags_match_pinned_ir_defaults`). Pre-existing untracked
`scripts/audit_inventory.py` was present before this review and left untouched.
No production code remains modified; no commit made.

## Verdict

accept-with-notes

The pin is complete against the public enum and the pinned IR, every one of the
13 wire tags is genuinely exercised on serialize and round-trip, the author's
survived-mutant explanation (public rename is dead for serde wire) is correct,
and an independent raw-tag mutant is killed by the pin. Notes N1/N2 below are
non-blocking oracle-strength observations, same class as the manual-list note
retained in the InputMedia/ChatMember precedents
(`f80fd224`/`2d0641a9`/`97197a76`).

## Findings

### F1 — Completeness verified programmatically (enum = test = IR, 20 / 13)

Independent script extraction (not trusting the test's own assertions):

- Public enum `InlineQueryResult` (lines 24–55): exactly 20 variants —
  `CachedAudio, CachedDocument, CachedGif, CachedMpeg4Gif, CachedPhoto,
  CachedSticker, CachedVideo, CachedVoice, Article, Audio, Contact, Game,
  Document, Gif, Location, Mpeg4Gif, Photo, Venue, Video, Voice`.
- Test fixture vec (lines 1553–1662): exactly 20 `(element_name, variant)`
  pairs, in the **same order** as the public enum, mapping
  `CachedX -> "InlineQueryResultCachedX"` and `X -> "InlineQueryResultX"`.
- Pinned IR `crates/teloxide-core/src/codegen/bot_api_ir.json`
  (`source.api_version = "10.5.0"`,
  `html_sha256 = 2d8be93c21e827d3c9fba747a31f50ed83587a452ede07172f6a25321552bcb1`):
  union `InlineQueryResult` has exactly 20 `elements`, the same 20 names in the
  same order. Each element object's `type` field default was read directly:

  | IR element(s) | `type` default |
  |---|---|
  | `...CachedAudio`, `...Audio` | `audio` |
  | `...CachedDocument`, `...Document` | `document` |
  | `...CachedGif`, `...Gif` | `gif` |
  | `...CachedMpeg4Gif`, `...Mpeg4Gif` | `mpeg4_gif` |
  | `...CachedPhoto`, `...Photo` | `photo` |
  | `...CachedVideo`, `...Video` | `video` |
  | `...CachedVoice`, `...Voice` | `voice` |
  | `...CachedSticker` | `sticker` |
  | `...Article` | `article` |
  | `...Contact` | `contact` |
  | `...Game` | `game` |
  | `...Location` | `location` |
  | `...Venue` | `venue` |

  Distinct wire tags: exactly **13** —
  `article, audio, contact, document, game, gif, location, mpeg4_gif, photo,
  sticker, venue, video, voice` (7 cached/non-cached pairs collapse 14 elements
  to 7 tags; 6 singles add 6). The test additionally hard-pins this collapse
  (`actual_tags.len() == 13` plus set equality with the IR-derived tag set and
  `expected.len() == 20`), so IR drift in count or defaults fails closed.

### F2 — Raw conversion owns the wire; public rename correctly survived

Mechanism from the code (`inline_query_result.rs`):

- Public enum (lines 19–23) derives serde with
  `#[serde(tag = "type")]`, `rename_all = "snake_case"`, **and**
  `#[serde(from = "raw::InlineQueryResult", into = "raw::InlineQueryResult")]`.
  With `from`/`into`, serde delegates: Serialize converts public → raw via
  `From<super::InlineQueryResult> for raw::InlineQueryResult` (lines 283–343),
  Deserialize runs raw's derive then `From<raw::InlineQueryResult>` for the
  public enum (lines 222–281). The public enum's own `tag`/`rename_all`/
  per-variant `rename` attributes (e.g. `#[serde(rename = "photo")]` on
  `CachedPhoto`, line 33) are never consulted by the serde impls.
- Wire tags come solely from the raw enum (lines 195–220):
  `#[serde(tag = "type")] #[serde(rename_all = "snake_case")]`, explicit
  `mpeg4_gif` (line 204) and `sticker` (line 211). Each paired raw variant wraps
  an `#[serde(untagged)]` `*Kind` group (lines 141–193: `AudioKind`,
  `DocumentKind`, `GifKind`, `Mpeg4GifKind`, `PhotoKind`, `VideoKind`,
  `VoiceKind`), which serializes transparently — the tag is injected by the
  outer raw variant, the inner struct contributes only fields.
- Pair splitting happens only in the two `From` impls, e.g. public
  `CachedPhoto -> raw::Photo(PhotoKind::Cached(..))` (lines 310–312) /
  `Photo -> raw::Photo(PhotoKind::NonCached(..))` (lines 313–315), and back
  (lines 249–254); likewise `CachedVoice`/`Voice` (322–327 / 261–266).

Confirmed by execution: mutating only the public attribute
`#[serde(rename = "photo")] -> "picture"` on `CachedPhoto` (line 33) left the
pin green (1/1) and the whole filtered suite green (44/44) — **survived**,
exactly as the commit message states. (Renaming the Rust identifier instead
would merely force updating the in-file `From`/`Into` impls and fixtures to
compile; the wire path above is unchanged either way. The `cfg_attr(test)`
JsonSchema derive is a separate impl and is not serde wire.) Restored
byte-identical after the run.

### F3 — Own raw-tag mutant killed by the pin; restored byte-identical

Mutant: added `#[serde(rename = "voice2")]` to the raw tag enum's `Voice`
variant (raw enum, ~line 208) — i.e. in the enum that actually owns the wire
tag, not inside an untagged `*Kind` group (an internal `Cached`/`NonCached`
rename is wire-invisible under `#[serde(untagged)]`, as the task brief notes).

Result: `variant_tags_match_pinned_ir_defaults` **FAILED** at line 1690 on the
first voice element encountered:

```
InlineQueryResultCachedVoice tag must match pinned IR default
  left: Some("voice2")
 right: Some("voice")
```

So the pin kills the mutant by direct tag mismatch on serialize (before the
round-trip assert is even reached). Mutant reverted; file sha256 back to
`fc9fae8f1b32fca70399b3ca31f8eee089ad932373d7c20519a8e81531f197ee`, verified
with `git diff` (empty for the file).

### F4 — Untagged Cached-first order is safe for serializer-produced JSON

The round-trip half deserializes each serialized value via `from_value`. For
the 7 shared-tag pairs the raw `*Kind` tries `Cached` first, then `NonCached`.
No misclassification is possible for serializer output, because the mandatory
fields are disjoint in every pair (serde structs ignore unknown fields — no
`deny_unknown_fields` — so the discriminant is the *missing required field*):

| Pair | Cached requires (absent in NonCached output) | NonCached requires (absent in Cached output) |
|---|---|---|
| Audio | `audio_file_id` | `audio_url`, `title` |
| Document | `document_file_id` (+`title`, shared) | `document_url`, `mime_type` |
| Gif | `gif_file_id` | `gif_url`, `thumbnail_url` |
| Mpeg4Gif | `mpeg4_file_id` | `mpeg4_url`, `thumbnail_url` |
| Photo | `photo_file_id` | `photo_url`, `thumbnail_url` |
| Video | `video_file_id` (+`title`, shared) | `video_url`, `mime_type`, `thumbnail_url` |
| Voice | `voice_file_id` (+`title`, shared) | `voice_url` |

A serialized NonCached value lacks `*_file_id`, so the Cached attempt fails on
the missing required field and untagged falls through to NonCached; serialized
Cached values symmetrically lack `*_url`/`thumbnail_url`/`mime_type`. Order
would be irrelevant for these fixtures. (A hand-crafted JSON containing *both*
`*_file_id` and `*_url`+required fields would resolve Cached-first with the
extra fields ignored — pre-existing untagged semantics, not producible by
either serializer and not introduced by this commit.)

### N1 — Manual fixture list is not compile-time tied to the enum (note)

`variants.len() == 20` pins the vec length and `expected.len() == 20` pins the
IR count, but nothing asserts the vec against the enum type itself (no
exhaustive match). A future public variant added without a fixture entry would
not fail this test on its own (it would be caught only if the IR also gained
the element, via the tag-set equality). Same retained pattern as the
MessageEntity/InputMedia/ChatMember pins; completeness holds today (F1).

### N2 — Pin's round-trip asserts the tag, not variant/value identity (note)

The pin checks `value2["type"] == tag` after `from_value`, not
`back == *result` (the type derives `PartialEq`, so this would be a one-line
strengthening). A same-tag Cached↔NonCached misclassification would therefore
pass this pin in isolation; it is currently impossible per F4, and the
pre-existing per-variant `*_min`/`*_full` tests in the same module already
assert `assert_eq!(structure, decoded)` for every pair (all in the 44-test
filtered run). Non-blocking; optional follow-up.

## Test runs

All runs with `TMPDIR=$PWD/target/tmp` in the audit worktree at HEAD `094746bb`.

| Run | Command | Outcome |
|---|---|---|
| Baseline (clean tree) | `cargo test -p teloxide-core --lib inline_query_result` | PASS — 44 passed, 0 failed (incl. `variant_tags_match_pinned_ir_defaults`) |
| Public-rename mutant (F2) | same, after `CachedPhoto` rename `photo -> picture` (public enum only) | SURVIVED as claimed — pin 1/1 pass; filtered suite 44/44 pass; restored |
| Raw-rename mutant (F3) | `cargo test -p teloxide-core --lib inline_query_result::tests::variant_tags_match_pinned_ir_defaults` after raw `Voice -> "voice2"` | KILLED — FAILED at line 1690, `InlineQueryResultCachedVoice`: `Some("voice2") != Some("voice")`; restored, sha256 verified identical |
| Post-restore baseline | `cargo test -p teloxide-core --lib inline_query_result` | PASS — 44 passed, 0 failed |
| Clippy | `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings` | PASS — clean, no warnings |
| IR/enum/test extraction (F1) | ad-hoc Python read of `bot_api_ir.json` + enum/test source | 20 public = 20 test = 20 IR elements (same order); 13 distinct defaults listed in F1 |
