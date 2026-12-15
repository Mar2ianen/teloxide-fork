# HUNTMP1 fix review — commit b1b83372

Independent adversarial review of `b1b83372`
(`test(core): multipart wire differential — binary contents, duplicate
filenames, edit thumbnail`). Verified `HEAD` =
`b1b83372db05bc20b7bf4d5edd4c955ebf8ecfb4` before review. The commit is
test-only: one file changed, +91 lines
(`crates/teloxide-core/src/serde_multipart/integration_tests.rs`, new tests at
lines 143–232). No production code is touched by the commit.

## Verdict

accept-with-notes

Both new tests assert real wire properties (byte-exact contents per
`attach://` id, id distinctness, exact part counts, single-object edit media)
and pass. My own `files()` Video-thumbnail mutant is killed by the edit pin
through the attach-correspondence check, exactly as the commit message
claims. The notes below concern pin scope and one inaccurate sentence in the
commit message, not correctness of the added assertions; none blocks a
test-only commit. No production change was left behind (mutant restored,
see Test runs).

## Findings

### 1. Binary case and `raw_parts`: correct, and not a vacuous tautology

`crates/teloxide-core/tests/support/multipart.rs:1-40` (`raw_parts`, included
via `#[path]` in the integration tests) is an independent byte-level parser,
not reqwest code. Against the payload
`b"\xff\x00binary\r\n\r\ninside\r\n--not-a-boundary\r\ntrailing\r\n"`:

- It splits on the delimiter bytes `--{boundary}` only, so an embedded
  `\r\n--not-a-boundary` is retained; `--` alone is never treated as framing.
- It strips exactly one framing CRLF after each delimiter and exactly one
  before the next (lines 24–25, `strip_prefix`/`strip_suffix` of a single
  `\r\n`). A content-trailing CRLF therefore survives: content `...trailing\r\n`
  plus the encoder's framing CRLF is `...\r\n\r\n`, of which only the last
  CRLF is removed. (The older `multipart_parts` helper at
  `integration_tests.rs:64-87` uses `trim_end_matches("\r\n")` and would eat
  it; the new test correctly uses `raw_parts`. It is not fully redundant with
  the pre-existing `binary_payloads_ending_in_crlf_or_dashes_survive_byte_framing`
  at line 1126, which lacks the embedded `\r\n\r\n`, leading NUL/non-UTF-8,
  mid-content `--...`, duplicate filename, and JSON-order mapping.)
- Header/body separation takes the first `\r\n\r\n` (lines 26–27). Generated
  headers contain no blank line, so this is the real header terminator; the
  embedded `\r\n\r\n` inside the content is past that offset and untouched.
  Bodies are never UTF-8-decoded (only the ASCII header slice is, line 28),
  so `\xff\x00` survives — the lossy-decoding helper could not assert this.

On tautology: encoder (reqwest) and parser share only the RFC 2046 framing
convention (delimiter is `CRLF--boundary`; the leading CRLF belongs to the
delimiter). reqwest emits `--{boundary}\r\n` + headers + `\r\n\r\n` + data +
`\r\n` per part and `--{boundary}--\r\n` at the end
(reqwest-0.13.5 `src/async_impl/multipart.rs`, `part_stream`); `raw_parts`
independently inverts that. Agreement between encoder implementation and an
independent parser is the differential evidence: it proves teloxide +
reqwest do not mangle contents (no lossy decode, no trimming), part
boundaries land where the parser expects, attach ids in JSON order map to
byte-exact parts, and duplicate filenames do not deduplicate parts
(`by_name.len() == 2 + ids.len()`). It does not prove Telegram's server-side
parser accepts the body — no server parser is exercised — and both sides
share the standard multipart assumption that the boundary does not occur in
the content (reqwest `gen_boundary` picks 4×16-hex-digit random boundary
without scanning the body; the test's `--not-a-boundary` is precisely not a
collision). That residual is inherent to multipart, not a defect of the test.

### 2. Filename header pin: transitive reqwest behavior, acceptable but brittle by design

The expectation `filename="a\"b;ё🦀.txt"` as an exact substring of the raw
body pins reqwest's encoder, not teloxide code. Teloxide passes the filename
verbatim to `Part::file_name` (`src/types/input_file.rs`, `into_part`) and
only rejects CR/LF earlier (`has_unsafe_filename`, enforced in
`finish_form`, audit B4R-05). In reqwest 0.13.5
(`encode_headers` in `src/async_impl/multipart.rs`) the filename is emitted
as `filename="` + `filename.replace('\\', "\\\\").replace('"', "\\\"")...` +
`"` with non-ASCII passed through as raw UTF-8 bytes.

This is acceptable as a regression pin, with eyes open:

- Value: the wire bytes are the contract Telegram sees. The pin catches an
  unescaped quote (broken/injectable `Content-Disposition`) and would catch
  double-escaping if teloxide ever pre-processed filenames itself.
- Stability: `Cargo.lock` is tracked and pins reqwest 0.13.5; CI runs with
  `--locked` (`.github/workflows/ci.yml`), so the pin only moves on a
  deliberate lock update. `crates/teloxide-core/Cargo.toml` allows
  `reqwest = "0.13.3"` caret (`>=0.13.3, <0.14`), so downstream/lock bumps
  can reach a reqwest that percent-encodes the filename (RFC 5987 style,
  which reqwest's own comment rejects for `filename` per RFC 7578 §4.2) —
  failure mode is a loud test failure forcing a conscious re-pin, not a
  silent wire regression. That is the right failure mode for a pin.
- Weakness (minor): `body.windows(...).any(...)` proves at least one of the
  two same-filename parts carries the header, not both; the parsed filename
  from `raw_parts` (tuple element 2) is ignored (`(_, _, contents)`).
  Counting two occurrences would pin both parts. Follow-up nicety only.

### 3. Two parallel traversals: edit pin covers `files()` only; commit-message claim overstates the guard

There are two hand-maintained enumerations of `InputMedia` files:

- `InputMedia::files()`/`files_mut()` (`src/types/input_media.rs:862-887`),
  tuple-based per variant.
- `InputFileLike::copy_into`/`move_into` for `InputMedia` and each media
  struct (`input_media.rs:94-182`), hand-enumerated per field. Unlike
  `InputPollMedia`, `InputPaidMedia`, `InputStoryContent`, etc., whose
  `copy_into` delegates to their own `files()`, the `InputMedia*` impls do
  not delegate — they are a genuinely parallel traversal.

The new edit test exercises only the first: `EditMessageMedia`'s
`MultipartPayload` impl (`src/requests/multipart_payload.rs:35-43`) collects
via `self.media.files()`, and `to_form_ref` then runs
`check_attach_correspondence` (`src/serde_multipart/mod.rs:51-61,67-83`)
comparing serializer-recorded attach ids against that traversal. My mutant
dropping the Video thumbnail in `files()` (`media.thumbnail.as_ref()` →
`None`) failed exactly there (see Test runs).

The commit message parenthetical — "(InputFileLike copy/move traversal is a
parallel implementation not used by the wire path; correspondence check
guards their agreement.)" — is inaccurate on both clauses:

- `copy_into`/`move_into` *are* on production wire paths: the macro-generated
  `MultipartPayload` impls (`src/local_macros.rs:393-407`) call
  `InputFileLike::copy_into(&self.$attr, ...)`, which serves
  `EditEphemeralMessageMedia` (`@[multipart = media]`, `media: InputMedia`)
  and rich-message payloads whose blocks dispatch to
  `InputMediaVideo::copy_into` (`src/types/input_rich_message.rs:441`).
  There is no `clone_files` API (grep: none); `InputFileLike` is
  `pub(crate)` (`src/types/input_file.rs:741`), and its only production
  consumers are those `MultipartPayload` impls feeding `to_form`/`to_form_ref`.
- The correspondence check compares the serializer recorder against
  *whichever traversal the payload uses*; it never compares `files()` against
  `copy_into` directly. A `copy_into`-only divergence (e.g. dropping the
  Video thumbnail at `input_media.rs:137`) would not affect
  `EditMessageMedia`/`SendMediaGroup` (the `files()` path) and is not pinned
  by this commit's edit test.

Risk assessment: bounded and fail-closed, hence a note rather than a blocker.
On payloads where `copy_into` is the traversal, a divergence surfaces as a
typed correspondence error at form construction (no silent dangling
reference or orphan part on the wire) — a user-visible regression, but not
silent corruption, and unreachable from outside the crate. The divergence
risk itself is pre-existing design debt (parallel traversals), not introduced
by this test-only commit. Recommended follow-up (outside this commit):
delegate `InputMedia*::copy_into`/`move_into` to `files()`/`files_mut()` like
the sibling types, or unit-pin id equality between the traversals for all
variants.

### 4. Minor coverage asymmetry in the edit pin

`edit_message_media_thumbnail_attach_ids_match_file_parts` drives only
`to_form_ref` (copy/`files()` path), not the owned `to_form`
(move/`files_mut()`) path for `EditMessageMedia`. This matches the style of
sibling tests, and `files_mut()` agreement is unit-covered in
`input_media.rs` tests (`video_files_include_media_thumbnail_and_cover`,
`files_visit_distinct_files_in_field_order`), but a wire-level owned-path
edit case would close the loop. Non-blocking.

## Test runs

All cargo invocations with `TMPDIR=$PWD/target/tmp`, in the worktree at
`b1b83372`. Pre-mutant cleanliness verified: `git status --porcelain` empty
for `crates/teloxide-core/src/types/input_media.rs` and
`crates/teloxide-core/src/serde_multipart/integration_tests.rs`
(sha256 `5f08aed8…6908` and `e4b25111…5210`); the only pre-existing dirty
entry was untracked `scripts/audit_inventory.py`, untouched.

- `cargo test -p teloxide-core --lib serde_multipart` — PASS, 38/38
  (includes both new tests), 812 filtered out.
- Mutant (files() only): backed up `input_media.rs` to
  `target/tmp/input_media.rs.bak-b1b83372`, changed the `Self::Video` arm of
  `InputMedia::files()` to drop the thumbnail, reran
  `cargo test -p teloxide-core --lib serde_multipart` — FAIL as intended,
  37 passed / 1 failed. Sole failure:
  `edit_message_media_thumbnail_attach_ids_match_file_parts` panicked at
  `integration_tests.rs:211` (`to_form_ref(...).unwrap()`) with
  `Custom("multipart attach correspondence mismatch: serialized [2 ids] vs collected [1 id]")`
  — killed by the correspondence check before any wire assertion, exactly as
  claimed. Restored from backup; sha256 matches the pre-mutant value
  (`5f08aed8…6908`), `git status` clean for the file, backup removed.
- `cargo clippy -p teloxide-core --all-features -- -D warnings` — PASS
  (no warnings).
- Post-restore `cargo test -p teloxide-core --lib serde_multipart` —
  PASS, 38/38. `HEAD` unchanged (`b1b83372…`).
