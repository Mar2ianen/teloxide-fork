# B4C1 — Independent adversarial review of `d453eb92` (B4-D03, B4-D04, B4R-05, B2-D01)

Commit reviewed: `d453eb92340d77263b71a94a5ba01b0a306940db`
("fix(multipart): B4-D03 attach dedupe + B4R-05 CRLF filename rejection +
B4-D04 correspondence check"), worktree `teloxide-audit-wt`, examined with
`git show d453eb92`. Context: `docs/audit/batches/B4-core-codegen-multipart.md`
(B4-D03/D04, contracts C7/C9), `B4-review.md` (B4R-05), `B2-review.md`
(B2-D01/B2R-01).

Method: full re-read of the changed multipart code at HEAD
(`serde_multipart/{mod,serializers,error}.rs`, `types/input_file.rs`,
`requests/multipart_payload.rs`, `local_macros.rs` multipart arm,
`bot/api.rs` enumeration, `tests/multipart_conformance.rs`), three local
mutants and four temporary probe tests (all reverted; tracked tree clean
afterwards, only the pre-existing untracked `scripts/audit_inventory.py`
remains). See "Test runs".

## Verdict

**accept-with-notes**

The three production fixes are sound for every generated and hand-written
`MultipartPayload` in the crate: dedupe emits exactly one part per
attachment id, CR/LF filenames are rejected before any part is built on
both cfg paths, and the correspondence check demonstrably fires on both
the scalar (`PartSerializer::serialize_str`) and JSON-buffer
(`JsonPartSerializer` end-scan) paths, in both ownership modes, with a
typed pre-transport error.

One note is must-fix before the conformance test may be cited as a
complete enumeration: the test lists 30 assoc types but `Bot` currently
has **31** `MultipartRequest` assoc types — `SetBusinessAccountProfilePhoto`
is missing, and flipping it to `JsonRequest` leaves the test green
(mutant C below). The production mapping itself is correct today, so this
is a test-gate defect, not a live wire bug; the fix is one asserted line.
The remaining notes (JSON substring false positives, a custom-payload
`serialize_bytes` bypass, CRLF-check overreach on deduped clones, other
C0 controls, one stale doc sentence) are Low/Info residuals, all
fail-closed or custom-code-only.

## Findings

### F1 (Medium, test gate) — Conformance enumeration is incomplete: 31 actual vs 30 asserted

- **Evidence.** Re-enumeration of `crates/teloxide-core/src/bot/api.rs`
  (regex over all `type X = (MultipartRequest|JsonRequest)<…>`, multiline
  included): 205 assoc types, **31** of them `MultipartRequest<…>`.
  `crates/teloxide-core/tests/multipart_conformance.rs:24-55` asserts 30.
  Set difference is exactly `SetBusinessAccountProfilePhoto`
  (`bot/api.rs:1611-1612`, `MultipartRequest<payloads::SetBusinessAccountProfilePhoto>`,
  payload `@[multipart = photo]` at `payloads/set_business_account_profile_photo.rs:8`).
  The missed entry is the one written across two lines — a single-line
  grep for `type … = MultipartRequest<` finds only 30 (the 32nd
  `MultipartRequest<` occurrence in the file is the `Bot::edit_message_rich_text`
  method return type at `bot/api.rs:2481`, not an assoc type).
- **Mutant (survives).** Temporarily flipping
  `SetBusinessAccountProfilePhoto` to `JsonRequest` in `bot/api.rs` and
  running `--test multipart_conformance` still passes 2/2 — i.e. the
  exact B2-D01 failure class (a multipart-capable assoc silently mapped
  to JSON) is not caught for this member. Restored afterwards.
- **No live defect today:** with 24 macro-generated `@[multipart]`
  payloads (incl. `EditEphemeralMessageMedia`) + 8 manual
  `MultipartPayload` impls (`requests/multipart_payload.rs:15-117`) = 32
  payload types, 31 map to `MultipartRequest` in `Bot` and exactly 1
  (`EditEphemeralMessageMedia`) to `JsonRequest` — the intended state.
- **Ephemeral pin is correct** for the two pinned types: both are
  `JsonRequest` at HEAD (`bot/api.rs:2188` Text, `:2209` Media), Media
  carries `@[multipart = media]`, Text carries `rich_message` with no
  `@[multipart]` and no `MultipartPayload` impl (B2R-01). The
  `assert_json` pin will fail to compile if codegen flips either — the
  intended signal works. (`EditEphemeralMessageCaption` is correctly not
  pinned: it has no upload-capable field.)
- **Limitations to state in the test:** (a) the enumeration is manual, so
  a *future* new multipart assoc is also invisible until someone adds a
  line — the test proves the listed set, not completeness against the
  source; a count assertion or source-derived list would close this.
  (b) The traits only witness the wrapper type; the test never asserts
  `P: MultipartPayload` for the payloads, so a payload *losing* its
  traversal impl (the `EditEphemeralMessageText` situation) is outside
  what the enumeration test proves. (c) The file header
  (`multipart_conformance.rs:5-7`, "pinned ignored … un-ignore them")
  contradicts the body: the ephemeral test at `:62-66` is an active
  `assert_json` test, not `#[ignore]`d. Fix the header wording.

### F2 (Low–Medium) — Correspondence recorder: JSON substring scan vs scalar exact match asymmetry (false positives)

Coverage of the two recording points was traced exhaustively:

- `PartSerializer::serialize_str` (`serializers.rs:405-410`) records only
  a **whole-string** match `attach://<32 hex>` (`attach_id_of`, `:33-40`).
- `JsonPartSerializer::end` (`serializers.rs:579`, `:608`) records every
  **substring** `attach://` + 32 hex anywhere in the finished JSON buffer
  (`record_attach_ids`, `:17-31`), with no boundary checks.

Every generated path is covered for genuine references: top-level scalar
fields and `Option`/`newtype` recursion land in `serialize_str`; struct/
seq fields, nested maps, nested `flatten`, internally-tagged enums
(`InputMedia`, `InputPollMedia`, `InputStoryContent`, `InputProfilePhoto`)
and all `serde_json::to_writer` call sites (`serializers.rs:567,569,599`
— the only ones in the module) land in the scanned buffer. Top-level
flatten maps reach `PartSerializer` via `MultipartMapSerializer`
(`serializers.rs:329`) or `serialize_field`, so flattened file values are
recorded too. Map *keys* go through `serde_json::to_value`
(`serializers.rs:312`) and cannot carry a generated reference (field
names are `&'static str`; non-string keys are rejected). Tuple/map/
variant field shapes error `UnsupportedShape` before correspondence.

The asymmetry is a fail-closed false-positive surface, probed
temporarily: a `SendMediaGroup` photo **caption** (rendered inside the
JSON `media` part) containing `attach://0123456789abcdef0123456789abcdef`
as prose makes `to_form_ref` Err with a mismatch, while the identical
text as a top-level scalar caption (`SendPhoto`) passes. Genuine JSON
references are always complete JSON strings (`"attach://<id>"`), so
requiring the surrounding quotes — and a non-hex (or quote) boundary
after the 32 chars, and lowercase-only hex to match both the comment at
`serializers.rs:11-16` and the generated UUID-simple format — would keep
coverage while removing prose false positives, including the `33+ hex
run` case (first 32 chars recorded) and uppercase-hex runs that the
current `is_ascii_hexdigit` accepts. The commit message/code comment do
disclose the general surface; the nested-caption case is broader than
"whole user text equals a reference", and it is inconsistent between
scalar and nested fields of the same payload family. Probability is low
(exact 32-hex suffix required); impact is a spurious typed Err before
transport, never a silent wire corruption. Related accepted interaction:
the check is a *pre-dedupe* multiset (`mod.rs:62-78`), so traversal must
visit duplicate references even though dedupe would make one part
wire-sufficient — consistent with B4-D04's recommendation, noted for
custom impls.

### F3 (Low) — `PartSerializer::serialize_bytes` bypasses the recorder (custom payloads only)

`serializers.rs:412-414` builds `Part::bytes(v)` with no recording or
scan. Probe (temporary test, removed): a hand-written payload whose field
serializes via `serialize_bytes(b"attach://<32hex>")` and whose
`copy_files` visits nothing returns `Ok` from `to_form_ref` — a dangling
reference on the wire is not detected. No generated payload can hit this:
`InputFile` always serializes as `Cow<str>` (`types/input_file.rs:321-328`),
no payload field uses `serde_bytes`/`serialize_bytes` (grep-verified),
and inside JSON parts `serde_json` renders bytes as a number array (and
an orphan collection would Err in the other direction). Residual hole is
confined to hand-written `MultipartPayload` + divergent `Serialize`
impls; scanning `v` in `serialize_bytes` with the same helper would close
it for ~2 lines.

### F4 (Verified; accepted semantics) — Dedupe: first copy wins, second filename lost

- Both cfg paths dedupe identically by attachment id before part
  construction (native `append_attachments`, `mod.rs:153-160`; wasm
  fetch branch, `mod.rs:119-126`). The wasm branch was read, not compiled
  or run (host target only in this review).
- Correspondence is checked **before** dedupe (`mod.rs:37-41` collects,
  checks, then `finish_form` dedupes), so the pinned case — 2 serialized
  refs, 2 collected clones, 1 part — passes the multiset check
  `[id,id] == [id,id]` and then emits one part. The updated test
  (`integration_tests.rs:936-943`) asserts exactly this and drops the
  `assert_attach_ids_match_parts` call, which would (2 refs vs 1 part)
  now fail by design; its other callers use distinct ids and are
  unaffected (suite green).
- Losing the second clone's filename (`other.bin` in the pin) is the
  B4-D03-recommended "first wins" semantics, encoded in the test. Content
  loss is impossible for shared-id clones: post-init clones share the
  inner source (same `Bytes`, shared `Read` cell, same path), so only
  filename *metadata* differs. Acceptable and deliberate; the alternative
  (last-wins) would be equally arbitrary.
- **Doc rot (Info):** `types/input_file.rs:216-217` still states "The
  current serializer emits a part per visited upload, including repeated
  names" — now false. Update alongside the follow-up.

### F5 (Verified, with Low residuals) — CRLF filename rejection; quote/backslash handled by reqwest

- `has_unsafe_filename` (`input_file.rs:282-293`) peeks the *effective*
  name exactly as `take_or_guess_filename` (`:297-305`) computes it
  later: explicit override if present, else the `File` path basename
  (`to_string_lossy`, which retains a raw `\n`/`\r` byte), else `""`.
  `finish_form` (`mod.rs:104-108`) checks every collected attachment
  before either cfg branch builds a part.
- Probes (temporary tests, removed): override CRLF → Err (also the
  committed test, `integration_tests.rs:947-958`); path-derived CRLF
  (`InputFile::file("dir/fi\nle.bin")`) → Err; clean override on the same
  CRLF path → Ok; no-name memory file → Ok and renders `filename=""` on
  the wire. Empty guess-fail names are injection-safe; any empty-filename
  server semantics are pre-existing and unchanged.
- **Quote/backslash is not a residual hole.** reqwest 0.13.5
  (`async_impl/multipart.rs:557-561`) renders
  `filename.replace('\\',"\\\\").replace('"',"\\\"").replace('\r',"\\\r").replace('\n',"\\\n")`:
  embedded quotes/backslashes are escaped inside the quoted-string (probe
  wire: `filename="a\"b\\c.bin"`), and the replacement order prevents
  escape-of-escape. But the CR/LF replacements leave the raw CR/LF bytes
  in place — hence teloxide's own rejection is both necessary and, for
  header-line splitting, sufficient (matches B4R-05's probe).
- Residuals: (a) other C0 controls and DEL in filenames are neither
  rejected here nor escaped by reqwest and reach the header raw —
  B4R-05's "ideally other control chars" was not taken up (Low).
  (b) The pre-dedupe loop rejects a request whose *deduped-away* second
  clone carries a CRLF override, although that filename would never
  reach the wire (probe confirmed). Fail-safe direction; note only.
  (c) The check runs after serialization and attachment collection (on
  `to_form` the files are already taken out of the payload when the Err
  returns) but before any `Part` is constructed — the commit's claim is
  accurate for part construction; the mutation-on-Err pattern itself is
  pre-existing.

### F6 (Info) — Commit scope mixes an unrelated scheduler change

`d453eb92` also bundles `outbound/scheduler.rs` reservation-owner
reordering and a safety-oracle test change (plus B3 docs) with the
multipart fix. Those hunks were outside this review's five questions and
were not assessed here (the author's claimed scheduler suite was not
re-run); flagging only for bisectability of future fixes.

Positives worth recording: both new errors are `Error::Custom`, which maps
through the non-`Io` arm (`error.rs:60-71`) to a wrapped
`RequestError` with `is_multipart_serialization_error() == true`, raised
before transport in both `to_form` and `to_form_ref`; the recorder adds
one O(JSON-bytes) scan per JSON part and one lock per reference — no
material cost.

## Test runs

All with `TMPDIR=<wt>/target/tmp`, `--features "full nightly"` unless noted.

| Run | Result |
|---|---|
| `cargo test -p teloxide-core --lib serde_multipart` (baseline) | PASS 34/34 |
| `cargo test -p teloxide-core --test multipart_conformance` (baseline) | PASS 2/2 (but see F1) |
| `cargo clippy -p teloxide-core --all-targets --features "full nightly" -- -D warnings` | PASS (clean) |
| `cargo clippy -p teloxide-core --all-targets --all-features -- -D warnings` | PASS (clean) |
| Mutant A: macro `move_files` no-op (`local_macros.rs:401-405`) → `crlf_in_filename…` | FAIL as expected at the clean-filename control (`integration_tests.rs:957`): scalar-path correspondence check fires for `SendPhoto`. Restored via `git checkout`. |
| Mutant B: `SendMediaGroup::move_files` no-op (`multipart_payload.rs:30-32`) → `multipart_preserves_all_input_file_sources` | FAIL as expected with explicit `Custom("multipart attach correspondence mismatch: serialized [<3 ids>] vs collected []")`: JSON-buffer scan path fires. Restored. |
| Mutant C: `SetBusinessAccountProfilePhoto` assoc flipped Multipart→Json (`bot/api.rs:1611`) → `multipart_conformance` | PASS 2/2 — mutant **survives**, proving F1. Restored. |
| Temporary probes (added to `integration_tests.rs`, run, file restored): JSON-substring caption vs scalar control; `serialize_bytes` bypass; quote/backslash + empty filename + path-CRLF wire checks; deduped-second-clone CRLF | 4/4 passed, confirming F2, F3, F5 hypotheses above |
| Post-restore re-run: `serde_multipart` + `multipart_conformance` suites | PASS 34/34 and 2/2; `git status` clean for tracked files |

NOT RUN: full `teloxide-core` test suite; scheduler suite (author-claimed
in the commit message, outside this review's scope — see F6); wasm32
target compile/run (dedupe wasm branch verified by reading only);
`cargo fmt --check`.

Coverage note for Q1: wire-level `to_form{,_ref}` correspondence tests
exist for `SendPoll`, `SendPaidMedia`, `PostStory`, `EditStory`,
`SendMediaGroup` (both ownership paths, 5⁴ source product),
`SendPhoto`, `AddStickerToSet`, `SendAnimation`, and custom map/flatten
payloads; `ReplaceStickerInSet` is wire-tested via
`tests/replace_sticker_wire.rs`. Payloads without a direct wire test in
the serde suite (`SendAudio`/`Document`/`Video`/`Voice`/`VideoNote`/
`LivePhoto`/`Sticker`, `UploadStickerFile`, `SetChatPhoto`,
`SetMyProfilePhoto`, `SetBusinessAccountProfilePhoto`,
`SetStickerSetThumbnail`, `SetWebhook`, `Answer*`/`SavePreparedInlineMessage`,
`SendRichMessage`, `EditMessageText` rich, `EditMessageMedia{,Inline}`,
`CreateNewStickerSet`) share the same macro/manual mechanisms, and the
check itself is payload-agnostic and runs on every multipart send — so a
divergence would now fail at runtime on first send rather than silently,
which is the B4-D04 intent.
