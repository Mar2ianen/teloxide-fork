# B4C1-fix-review2 — Independent adversarial review of `ac5073d0` (B4-D04 typed recording)

Commit reviewed: `ac5073d0c1c7a03e26bc7d32835a3fcc37c71f96`
("fix(multipart): B4-D04 typed attachment recording replaces lexical scan
(REQUEST CHANGES)"), worktree `teloxide-audit-wt`, examined with
`git show ac5073d0` at its tree state. Context: `B4C1-fix-review.md`
(review of `d453eb92`, F2 = the lexical-scan false positive this commit
must remove), `B4-core-codegen-multipart.md` (B4-D04).

Method: full re-read of the changed code at the reviewed tree
(`types/input_file.rs:322-363`, `serde_multipart/mod.rs`,
`serde_multipart/serializers.rs`, traversal impls in
`requests/multipart_payload.rs` / `local_macros.rs`), grep for bypass
paths (`serialize_with`, manual `attach://` emission, `.id()` callers),
one traversal-break mutant, and four temporary probes (nested-JSON
caption, attach-like `FileId`/`Url`, recorder reentrancy/thread
isolation, panic behaviour) — probes and mutant fully reverted;
restored files verified byte-identical to `ac5073d0` by sha256.
During the review the parent session landed `ad55d79e`/`8d110868` on
top; `git diff ac5073d0 HEAD` over `serde_multipart/` + the recorder
code in `input_file.rs` is empty (only the unrelated wasm error-type
hunk in `input_file.rs`), so findings below apply unchanged. See
"Test runs".

## Verdict

**accept-with-notes**

The replacement is sound for every generated and hand-written
`MultipartPayload` in the crate: recording is now type-aware (only
`InputFile::serialize` with `needs_attach()` records, into a recorder
scoped synchronously by `to_form`/`to_form_ref`), user text is never
inspected, and the correspondence check demonstrably still fires when
traversal breaks — including through the nested-JSON path
(`serde_json::to_writer` inside `JsonPartSerializer`), proven by
mutant below. The maintainer's reproducer (caption =
`attach://` + 32 hex) passes on both the scalar path and, per probe,
the nested-JSON path, in both ownership modes.

Notes are non-blocking: (N1, Low) the thread-local restore is not
panic-safe — a panicking `Serialize` leaves a stale recorder installed
on that thread (probe-proven; subsequent scoped calls still recover,
so impact is a retained/leaking Vec plus fail-closed diversion, not
silent corruption) — a Drop guard would close the class;
(N2, Low/Info) detection is narrowed by design to
`InputFile`-originated references — hand-emitted `attach://` strings
and attach-like `FileId`/`Url` values are no longer caught, which is
the accepted trade-off of the REQUEST CHANGES and confined to
custom/divergent code; (N3, Low, test gap) the committed reproducer
test exercises only the scalar `SendPhoto` caption despite its
"nested JSON" comment — the nested case works (probe) but is not
pinned in-tree.

## Findings

### F1 (Verified) — Typed recording completeness: every in-crate path goes through `InputFile::serialize`

- The recorder push sits at the top of the single `Serialize for
  InputFile` impl (`types/input_file.rs:349-363`), gated on
  `needs_attach()` (`Read|File|Bytes`); `Url`/`FileId` skip both the
  push and id initialization, symmetrically with
  `collect_attachments`/`check_attach_correspondence` filtering on
  `needs_attach()` (`serde_multipart/mod.rs:73-74,91`). The existing
  `remote_file_values_are_borrowed_and_need_no_attachment_id` test
  (no id initialized for remote values) still passes.
- Path trace through the multipart serializers: top-level struct
  fields and flatten-map values land in `PartSerializer` (scalar
  `serialize_str` from the `Cow<str>` returned by
  `attach_or_value()`, `Option`/`newtype` forwarding), struct/seq
  fields land in `JsonPartSerializer`, whose fields/elements are
  written with `serde_json::to_writer(buf, value)`
  (`serializers.rs:508-512,540`) — i.e. a real serde_json serializer,
  so every nested `InputFile` (media, thumbnail, cover, paired
  live-photo files, sticker fields in internally-tagged enums such
  as `InputMedia*`/`InputPaidMedia*`) reaches
  `InputFile::serialize` and records. The mutant in "Test runs"
  proves this path records all 3 nested ids. No
  `serialize_with` on any `InputFile` field exists in `src` (grep;
  the one `serialize_with` in codegen templates is for
  `reply_to_message_id`), `attach_or_value` is private and called
  only from `InputFile::serialize`, and all other `.id()` callers
  are part naming (`mod.rs:126,160`), the correspondence check, or
  tests — there is no second emission site for a generated
  `attach://` reference to bypass the recorder.
- Map keys go through `serde_json::to_value` (`serializers.rs:265`);
  an `InputFile` cannot be a map key in practice (no `Hash`/`Ord`
  impls), and even then `to_value` would call
  `InputFile::serialize` and record (fail-closed direction).
- Recording happens *before* the downstream serializer runs. If that
  fails, `to_form` returns the error and the per-call recorder is
  discarded, so no spurious state survives; a custom `Serialize`
  that catches the error and substitutes a fallback could leave a
  spurious record, which mismatches and errors — fail-closed.

### F2 (Verified) — `copy_files` clones and the multiset check

- `InputFile` derives `Clone` over `id: OnceCell<Arc<str>>`
  (`input_file.rs:43-50`): clones made after initialization copy the
  initialized `Arc` (shared id), clones made before get an
  independent empty cell (documented at `:212-215`). Order in both
  entry points is serialize-then-collect (`mod.rs:41-44,56-59`), so
  by collection time originals are initialized and
  `copy_into` clones inherit the shared id; `move_into` returns the
  initialized original via `take()`.
- Both pinned behaviours pass under the new recorder in the suite:
  pre-init clones record two distinct ids, collect two distinct ids,
  emit two parts (`clone_before_id_initialization_…`); post-init
  clones record `[id, id]`, collect `[id, id]`, then dedupe to one
  part (`clone_after_id_initialization_…`, B4-D03 first-wins). A
  clone of a never-serialized file would mint a fresh id at
  collection and mismatch — fail-closed.
- Side benefit: the O(JSON-bytes) lexical scan per JSON part is gone;
  cost is now one mutex lock + one `String` push per emitted
  reference.

### F3 (Low, recommended follow-up) — Panic inside the recorder scope leaves a stale recorder installed on the thread

`with_attach_recorder` (`input_file.rs:337-347`) restores `prev`
only on the normal return path; there is no Drop guard. Probe
(temporary test, removed) confirmed the full behaviour:

- Normal error path is fine: a serializer `Err` is a return value,
  restore executes, `?` propagates in `to_form` — slot is clean.
- On panic (a `Serialize` impl that panics), the slot keeps the
  dead call's recorder `Arc` for the thread's lifetime. The next
  scoped `to_form`/`to_form_ref` on the same thread still works
  correctly (it replaces the slot, records into its own recorder —
  probe asserted `is_ok()`), then restores the stale Arc as `prev`.
  So subsequent multipart sends are *not* corrupted.
- Residual effects: (a) standalone `InputFile` serialization outside
  any scope on that thread (e.g. `serde_json::to_string(&file)` in
  application code on a long-lived tokio worker) pushes ids into the
  stale Vec forever — retained memory and unbounded growth, one
  32-char string per serialization; (b) nested case: if a custom
  `Serialize` catches an inner `to_form` panic and continues, outer
  records divert into the inner stale recorder and the outer
  correspondence check errors — fail-closed, no silent wire bug;
  (c) corner: a panic while holding the recorder `Mutex`
  (practically only allocation failure inside `push`/`id()`)
  poisons it, after which standalone serializations into the stale
  recorder panic at `lock().unwrap()`.
- Severity Low because a panicking `Serialize` already aborts the
  operation and every later scoped call recovers. Recommended fix
  (non-blocking): a small Drop guard restoring `prev`, which also
  covers (b). Info-adjacent: `ATTACH_RECORDER.with(..)` would panic
  if serialization were ever invoked from a thread-local destructor
  during TLS teardown — exotic, same guard does not fix it, no
  in-crate path does this.

### F4 (Verified) — Reentrancy and parallel isolation

- Nested `to_form`/`to_form_ref` inside an active scope: inner call
  replaces the slot, records into its own recorder, restores the
  outer `prev` on return (temporaries implementing `replace` are
  dropped before `f()` runs, so no `RefCell` borrow is held during
  serialization that `InputFile::serialize`'s short `borrow()` could
  conflict with). Probe: outer recorder received records before and
  after a nested `to_form_ref`; inner recorder stayed untouched by
  outer records; slot is `None` after the outermost scope.
- Parallel threads: thread-local by construction; probe showed a
  spawned thread serializing an `InputFile` does not contaminate the
  spawning thread's recorder. The suite also runs 35 multipart tests
  under libtest parallelism against the shared code path. A custom
  `Serialize` that deliberately serializes sub-values on *other*
  threads would record into those threads' slots (missing here, or
  contaminating an unrelated in-flight call there) — both directions
  surface as correspondence `Err`, fail-closed; no generated payload
  does this.

### F5 (Low/Info, accepted trade-off) — Detection narrowed to `InputFile`-originated references

By design of the REQUEST CHANGES, only references emitted by
`InputFile::serialize` are checked. Consequences, probe-confirmed
where marked:

- A hand-written `MultipartPayload` whose `Serialize` emits
  `attach://<32hex>` manually (string formatting, `serialize_bytes`
  — the old F3 bypass of `B4C1-fix-review.md`, now generalized) or
  whose traversal disagrees with a manual emission is no longer
  detected. No in-crate impl does this (F1 grep evidence).
- User-supplied values that literally are `attach://` + 32 hex in a
  `FileId` or a `Url`-scheme `InputFile` now pass `to_form_ref`
  (probe) and would dangle on the wire. These are fields the caller
  sets verbatim; a real Telegram `file_id` never has this shape, and
  distinguishing this from caption text is impossible — which is
  exactly the maintainer's point. Accepted; noted so the narrowing
  is explicit in the record.

### F6 (Low, test gap) — Committed reproducer does not pin the nested-JSON case its comment claims

`user_text_containing_attach_like_string_is_not_a_reference`
(`integration_tests.rs:947-963`) uses `SendPhoto` twice — a top-level
scalar caption. The second payload's comment says "nested JSON text
too", but no nested type is involved; the original F2 failure was a
caption inside the JSON `media` part (`SendMediaGroup` /
`InputMediaPhoto`), which the old substring scan caught and the old
scalar exact-match would also have caught for the first (whole-string)
caption. Probe (temporary, removed) verified the nested case passes
today in both `to_form_ref` and `to_form` for 32-hex, longer-hex (34),
uppercase, and quoted variants — but a future change reintroducing a
JSON-only scan would not be caught by the committed test.
Recommended one-liner follow-up: extend the pinned test with a
`SendMediaGroup`/`InputMediaPhoto` caption variant. Given the scan
machinery is fully deleted in this commit, this is a regression-pin
gap, not a defect in the fix.

### F7 (Verified) — No new `!Send` future surface (async-audit item 5)

- Structural: the recorder is installed only around the synchronous
  `val.serialize(..)` call (`mod.rs:41-42,56-57`); the scope ends
  before `finish_form` returns `impl Future`, and the returned future
  (`append_attachments`) captures only `Form` + `Vec<InputFile>`.
  `InputFile::serialize` is a sync trait method; its `RefCell` borrow
  and `Mutex` guard are confined to single statements with no
  `.await` anywhere in the changed functions. The thread-local
  `RefCell` is `!Send` as static storage but is never part of any
  future's state. The serializer structs actually lost an
  `Arc<Mutex<..>>` field.
- Empirical: workflow-lint clippy on `teloxide-core` (below) reports
  zero diagnostics in any `ac5073d0`-changed file; all 9
  `future_not_send` warnings are in pre-existing
  `throttle_compat`/`self_check` code and the 2 `large_futures` in
  pre-existing test code — consistent with the async-audit failure
  already present at `d453eb92`. This commit adds none.

Positives worth recording: both `Error::Custom` correspondence
errors remain pre-transport and map to
`is_multipart_serialization_error()` (unchanged `mod.rs:67-83`
logic); the lexical machinery (`record_attach_ids`, `attach_id_of`,
recorder plumbing through three serializer types) is deleted rather
than patched, removing the false-positive class entirely instead of
narrowing its boundary conditions.

## Test runs

All with `TMPDIR=<wt>/target/tmp`, `--features "full nightly"` unless
noted. Thread-local probes and the mutant were applied, run, and
reverted; restored files sha256-match `ac5073d0` blobs; tracked tree
clean afterwards (only pre-existing untracked
`scripts/audit_inventory.py`).

| Run | Result |
|---|---|
| `cargo test -p teloxide-core --lib serde_multipart` (baseline at `ac5073d0`) | PASS 35/35, incl. committed reproducer `user_text_containing_attach_like_string_is_not_a_reference` and both clone-identity tests |
| Temporary probes (added to `integration_tests.rs`, run, file restored): nested `SendMediaGroup`/`InputMediaPhoto` caption `attach://`+32hex / +34hex / uppercase / quoted, via both `to_form_ref` and `to_form`; attach-like `FileId` and attach-scheme `Url` payloads; nested recorder restore + cross-thread isolation; panic-in-scope stale slot + scoped recovery | PASS 4/4 — nested captions pass (F6: behaviour correct, unpinned in-tree); `FileId`/`Url` attach-like pass (F5); restore/isolation correct (F4); panic leaves stale slot, standalone serialize leak-pushes into it, next scoped call still `Ok` and stale Arc restored as `prev` (F3) |
| Mutant: `SendMediaGroup::move_files` no-op (`requests/multipart_payload.rs:30-32`) → `multipart_preserves_all_input_file_sources` | FAIL as expected: `Custom("multipart attach correspondence mismatch: serialized [\"<3 ids>\"] vs collected []")` — typed recording through the nested-JSON (`serde_json::to_writer`) path still fires. Restored, sha256-verified |
| `cargo test -p teloxide-core --lib` (full, post-restore) | PASS 814 passed, 3 ignored, 0 failed |
| Post-restore re-run `serde_multipart` suite (tree since advanced to `8d110868`; recorder code unchanged, verified by diff) | PASS 35/35 |
| `cargo fmt --all -- --check` | PASS |
| Async-lint clippy (workflow flags, `-p teloxide-core --all-targets --features full,nightly`): `-W await_holding_lock, await_holding_refcell_ref, let_underscore_future, async_yields_async, future_not_send, large_futures` | 9× `future_not_send` (all `adaptors/throttle_compat{,/request,/tests}.rs`, `self_check.rs`) + 2× `large_futures` (`outbound/adaptor.rs:2700` test, `tests/shared_input_file.rs:77`); 0× `await_holding_*`/`let_underscore_future`/`async_yields_async`; **0 diagnostics in any `ac5073d0`-changed file** |

NOT RUN: workspace-wide async-audit clippy (only `-p teloxide-core`
per brief; local toolchain nightly 2026-03-31 vs CI-pinned
nightly-2025-06-12 — `future_not_send` absence in changed files is
toolchain-independent given F7's structural argument, but the exact
CI job was not reproduced); a baseline clippy count at `d453eb92`
(comparison made by changed-file absence + no-async-code-added
argument, per F7); wasm32 compile/run of the `thread_local!`
const-`RefCell` (host target only; reasoning: const-initialized TLS
is supported on wasm single-thread targets, and the wasm
`finish_form` branch does not touch the recorder); teloxide facade
test suites (no public API change: new items are `pub(crate)`).
