# B4C3 — Independent fix review (round 2) of `02aaa6ab`

- Reviewed commit: `02aaa6ab4c3299cc2a743d344622c7e8b8f58a86` (`git show 02aaa6ab`, 6 files: `codegen.rs`, `codegen/schema_from_ir.rs`, `serde_multipart/integration_tests.rs`, `serde_multipart/mod.rs`, `tools/bot-api-dom/README.md`, plus the round-1 review doc).
- Context: `docs/audit/batches/B4C3-fix-review.md` — round 1 **REJECT** with a single blocker (wasm `into_fetch_part` named the private module `crate::serde_multipart::error::Error`, E0603 under the wasm cfg), plus notes: the `min_prefix` test did not discriminate old vs new code, D15 only partially fixed (tools README stale), D10 only partially fixed (`?` name fallbacks outside `dom_base`).
- Method: diff re-read against current sources, symbol-by-symbol resolution trace of the wasm branch, a standalone `rustc` visibility mirror, a temporary `min_prefix` mutant (old slicing) and a temporary `generate()` probe test — both reverted with `git checkout` and verified clean — plus clean-tree suite runs. All cargo runs: `TMPDIR=<worktree>/target/tmp`, features `"full nightly"`, worktree pinned toolchain. Review HEAD is `1d247274` (docs-only commit on top of `02aaa6ab`); `git diff 02aaa6ab HEAD` over all reviewed code paths and the README is empty. The only untracked file is the pre-existing `scripts/audit_inventory.py`, left untouched; probes live under `target/tmp/` (git-ignored). No production files were modified by this review (mutants/probes restored; `git status` clean apart from the pre-existing untracked file and this review doc).

## Verdict

**accept-with-notes** — the round-1 blocker is fixed (visibility), the `min_prefix` discriminator is real (proven by mutant), the method-name hard error is real (proven by probe), and the nested-caption reproducer passes with the typed recorder as the only `attach://` recording path. All three suites are green. Two non-blocking residuals remain: D10 is still partial (three `unwrap_or("?")` name fallbacks survive in `schema_from_ir.rs`, §3), and the D15 README still carries one stale "Not in scope" section (§5). The real wasm32 check remains **BLOCKED locally** (E0463, std not installed) and must still be run where a wasm std exists; compilability of the wasm branch is proven here by exhaustive symbol resolution plus a mirror compile (§1), which is the strongest evidence available without the target std.

| Item | Verdict |
| --- | --- |
| Round-1 blocker (`pub(crate) mod error`, wasm path) | **Fixed by reading + mirror.** Every symbol of the wasm branch resolves; the mirror of the exact structure compiles and runs. Real wasm check BLOCKED (E0463) — CI/host note. |
| `min_prefix` multibyte test (round-1 note N1) | **Fixed, proven by mutant.** Old slicing `&l[..=i]` panics on the new `éx`/`èy` assert; restored code passes 4/4. |
| D10 — method-name hard error | **Fixed as scoped.** Missing/empty method name → `Err("IR method without a name")`, no panic, valid IR still `Ok` (probe). Empty reference names now also `Err`. **Residual:** param/destination-add/synthetic-method name fallbacks to `"?"` remain (§3) — D10 ledger stays *partial*. |
| D15 — tools README cutover | **Fixed except one stale section.** Title/intro now state canonical post-cutover reality; lines 80–85 ("Not in scope … `schema.ron`") still contradict it (§5). Docs-only residue. |
| Nested caption reproducer | **Passes.** Typed recording is the only path that writes ids; `attach://` does not occur in `serializers.rs` at all (§4). |

## Findings

### 1. Blocker fixed — `pub(crate) mod error;` makes the wasm path nameable; every wasm-branch symbol resolves

The one-word fix is present: `serde_multipart/mod.rs:13` now declares `pub(crate) mod error;` (was plain `mod error;`). The path used by `types::input_file` — `crate::serde_multipart::error::Error` (`input_file.rs:469,479`) — resolves segment by segment:

- `crate::serde_multipart`: `lib.rs:141` declares `mod serde_multipart;` at the crate root. A private item at the root is visible to the whole crate (the root module's descendants are all modules), so this segment is nameable from `types::input_file`. This was never the problem — round 1's E0603 was the *next* segment.
- `::error`: now `pub(crate)` (`mod.rs:13`), visible crate-wide. This is exactly the segment round 1 proved private.
- `::Error`: `pub(crate) enum Error` (`error.rs:8`); variants inherit enum visibility, and `Custom(String)` exists at `error.rs:9`. The constructor call `Error::Custom("…".to_owned())` (`input_file.rs:479-481`) passes a `String` — matches.

The rest of the wasm branch (`input_file.rs:467-483`) uses only items that exist unconditionally:

- `Part`: imported at `input_file.rs:4` (`use reqwest::multipart::Part;`, unconditional).
- `self.take_or_guess_filename()`: defined at `input_file.rs:298` in an unconditional `impl InputFile` block.
- `self.inner` match arms `Url(_) | FileId(_)`, `Bytes(data)`, `File(_) | Read(_)`: `InnerFile` variants are declared unconditionally (`input_file.rs:53-59`) with `use InnerFile::*` at `:61`; the match is exhaustive over the five variants.

The caller side is type-identical, so the `?` needs no conversion:

- `finish_form` (`mod.rs:102-105`) returns `Result<impl Future<Output = Form>, Error>` where `Error` is `error::Error` via `use error::Error;` (`mod.rs:30`) — the *same type* `into_fetch_part` returns. The wasm block's `file.into_fetch_part()?` (`mod.rs:132`) therefore propagates `Error` unchanged; no `From` conversion is involved or required at this `?`.
- Downstream, `to_form`/`to_form_ref` forward that `Error` to `bot.rs:301/334` `.map_err(RequestError::from)`, and `From<Error> for RequestError` (`error.rs:60-70`, defined in the same module as `Error`) sends the non-`Io` arm — `Custom` included — to `RequestError::Io(Arc::new(io::Error::new(InvalidData, error)))` with the multipart `Error` as source, so `is_multipart_serialization_error()` (`error.rs:51-57`) returns `true`. This is the round-1 trace, unchanged; only nameability was broken, and it is now fixed.

A standalone `rustc` mirror of the exact structure (`pub(crate) mod error` + `pub(crate) enum Error::Custom(String)`, named cross-module as `crate::serde_multipart::error::Error` from a sibling subtree, with a `?`-propagating caller) compiles and runs (`mirror ok`; only a dead-code warning on the mirror's own field). Round 1's identical mirror with private `mod error` failed E0603; the visibility change is the only difference. The real `cargo check --target wasm32-unknown-unknown` is still BLOCKED locally — exit 101, E0463 `can't find crate for core` (wasm std not installed), failing inside unrelated dependency crates (`futures-sink`, `memchr`, …) before any `teloxide-core` code is reached, matching the commit message's disclosure. **Recorded as NOT RUN:** a wasm-std host/CI must still run the real check; nothing in the read-through suggests it would find anything beyond what the mirror already excludes.

### 2. `min_prefix` — the new `éx`/`èy` assert genuinely discriminates (mutant-proven)

`codegen.rs:201-203` adds `assert_eq!(min_prefix("éx", "èy"), "é")`, where the *differing* chars are themselves multibyte (`é` U+00E9 vs `è` U+00E8, both 2-byte, differing at byte offset 0). This is precisely the case round-1 note N1 said was missing (the old asserts differed only in ASCII `x`/`y` or took the prefix branch).

Mutant run (temporary edit, then `git checkout` restore): replacing the body at `codegen.rs:174` with the pre-fix slicing `&l[..=i]` makes `multibyte_differing_char` **FAIL** with the expected panic:

```
thread '…multibyte_differing_char' panicked at crates/teloxide-core/src/codegen.rs:174:31:
end byte index 1 is not a char boundary; it is inside 'é' (bytes 0..2 of string)
```

(3 passed / 1 failed under the mutant — the other three `min_prefix` tests do not exercise a multibyte differing char, as expected.) After restore, all 4 tests pass. The test now discriminates old vs new code exactly as intended; the slice arithmetic itself was already proven boundary-correct in round 1 and is untouched by this commit.

### 3. Method-name hard error — real; synthetic-param default is narrower than the commit message says (D10 still partial)

The method-name fix (`schema_from_ir.rs:298-303`) is a genuine hard error at the top of the per-method loop in `generate() -> Result<Schema, String>`:

```rust
let name = method.get("name").and_then(Value::as_str)
    .filter(|n| !n.is_empty())
    .ok_or_else(|| "IR method without a name".to_owned())?
    .to_owned();
```

Verified empirically with a temporary probe test appended to `schema_from_ir.rs` (run, passed, then reverted): an IR method with no `name` key returns `Err("IR method without a name")` — not a panic and not a `"?"` method; an empty-string name likewise; a minimal valid method (`getMe`, string return, no args) still returns `Ok`. Before this loop, `doc_ctx` construction only `filter_map`s names (`:258`), so nothing panics ahead of the `Err`. The same commit also hardens `dom_base`'s reference arm with `.filter(|name| !name.is_empty())` (`:68`), closing round-1 residual (a). `build()`'s caller `.expect("DOM IR lowering to Schema")` (`:42`) keeps any such `Err` loud in the codegen gates. The codegen suite over the real embedded IR + overrides passes 30/30 (below), confirming no current method has a missing/empty name and the synthetic-param default change (sibling-descr map key, `:230`, `unwrap_or_default()`) breaks nothing on real data.

**Residual (non-blocking, but the commit message overclaims):** the message says synthetic param names now default empty instead of `"?"` and describes these as "(remaining `?`-fallbacks outside `dom_base`)". In fact only the *sibling-descr lookup key* at `:230` changed. The actual synthetic-method param construction still reads `p["name"].as_str().unwrap_or("?")` at `:433`, as do the IR-arg name at `:319` and the destination-override add name at `:359`. The probe confirmed this directly: a synthetic spec whose param has no `name` yields `Ok(Schema)` with `Param { name: "?" }` — neither `Err` nor `""`. On current embedded data every param is named, so the 30/30 codegen suite (which regenerates and diffs all payloads/requesters) proves no `"?"` reaches output today; a future nameless param would still degrade to broken generated code / a stale-file gate failure rather than this clean `Err`. This is the same class round 1 recorded as a non-blocking residual, and the commit's scoped claim (method names) is met — but B4-D10 should remain ledgered **partial**: `schema_from_ir.rs:319,359,433` still carry `unwrap_or("?")` name fallbacks.

### 4. Nested caption — typed recording is the only path that writes ids; no lexical scan remains in the serializers

The extended reproducer (`integration_tests.rs:964-974`) adds a `SendMediaGroup` payload whose nested `InputMediaPhoto` caption is `attach://0123…cdef`, asserting `to_form_ref(&payload).is_ok()` — i.e. the correspondence check does not misclassify nested user text inside the media-array JSON. It passes (single-test run, §Test runs), within the unchanged 35-test `serde_multipart` suite count.

The "only path" property holds by inspection:

- `grep attach://` over `crates/teloxide-core/src/serde_multipart/serializers.rs`: **no matches**. The serializers contain no `attach://` literal, no prefix stripping, no scanning of user strings (the only `contains(` hits in that file are `body.contains(..)` assertions in its own tests).
- The sole production recording site is typed: `InputFile::serialize` (`types/input_file.rs:366-373`) pushes `self.id()` into the thread-local `ATTACH_RECORDER` iff `self.needs_attach()` — driven by the `InputFile` value being serialized, never by its text content. `to_form`/`to_form_ref` install that recorder around serialization (`mod.rs:40-42`, `:55-57`, RAII-guarded), and `check_attach_correspondence` (`mod.rs:67-83`) compares the recorded multiset against the traversal-collected ids.
- Remaining `attach://` occurrences under `serde_multipart/` are the module doc comment, the crate `AGENTS.md`, and test code (helpers/assertions and the reproducer's caption literals) — none is a recording path.

No lexical-scan mutant was restored or needed: there is no scan left to revert to in the serializers. (This commit does not touch the recorder mechanism itself; the RAII guard it relies on landed in `ae80151d`, reviewed separately. The commit under review only extends the reproducer to the nested path and it passes.)

### 5. D15 README — cutover framing fixed; one stale section remains

`tools/bot-api-dom/README.md` now opens with the plain title "Bot API DOM lane" (`:1`) and states post-cutover reality (`:6-14`): the lane is the canonical codegen input, byte-identical to `bot_api_ir.json`; `schema.ron` was deleted; `custom_v2.json` and the Python audit survive only as historical snapshots. That resolves round-1 §5's flagged framing. Residual residue: the "Not in scope here" section at `:80-85` still lists "Replacing `test_rust_objects` (`custom_v2.json`) or the `schema.ron` method-generation input" as out of scope — contradicted by `:9` of the same file and by the crate `AGENTS.md` ("`schema.ron` no longer exists"). Documentation-only; recommend a follow-up wording pass, not a blocker.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt`, `TMPDIR=<worktree>/target/tmp`, features `"full nightly"`, HEAD `1d247274` (code paths identical to `02aaa6ab`, verified by empty `git diff`).

| Command / probe | Result |
| --- | --- |
| `cargo test -p teloxide-core --features "full nightly" --lib serde_multipart` | PASS 35/35 |
| `cargo test … --lib serde_multipart::integration_tests::user_text_containing_attach_like_string_is_not_a_reference -- --exact` (incl. new nested media-group caption, `integration_tests.rs:964-974`) | PASS 1/1 |
| `env -u TELOXIDE_CODEGEN_WRITE cargo test -p teloxide-core --features "full nightly" --lib codegen` (check-only) | PASS 30/30 (incl. all generator freshness gates over 205 payloads; proves the method-name hard error and synthetic-param default break nothing on real IR/overrides) |
| `cargo test … --lib min_prefix` (clean) | PASS 4/4, incl. `multibyte_differing_char` |
| `min_prefix` mutant: body temporarily reverted to `&l[..=i]` (`codegen.rs:174`), then restored via `git checkout` | **FAIL as required** — 3 passed / 1 failed; `multibyte_differing_char` panics `end byte index 1 is not a char boundary; it is inside 'é' (bytes 0..2)`; clean 4/4 after restore |
| Temporary `generate()` probe test (missing name, empty name, valid minimal method, synthetic param without name), then reverted | PASS 1/1 — missing/empty → `Err("IR method without a name")`, valid → `Ok`; synthetic param without name → `Param.name == "?"` at `:433` (residual, §3) |
| `cargo clippy -p teloxide-core --features "full nightly" --all-targets -- -D warnings` | PASS (exit 0) |
| `cargo check -p teloxide-core --features "full nightly" --target wasm32-unknown-unknown` | **BLOCKED / NOT RUN** — exit 101, E0463 `can't find crate for core` (wasm std not installed); fails in dependency crates before `teloxide-core` code, matching the commit's disclosure |
| Visibility mirror repro (`rustc --edition 2021`, `pub(crate) mod error` structure mirroring the wasm path, `target/tmp`) | PASS — compiles and runs (`mirror ok`); the identical private-mod structure failed E0603 in round 1 |

Verification boundary: this review proposes no production change. The wasm-branch compilability claim rests on complete symbol resolution by reading (§1) plus the structural mirror — not on a real wasm32 compile, which remains NOT RUN locally and should be executed where a wasm std is available (CI). The two temporary probes/mutants were fully reverted (clean `git status` apart from the pre-existing untracked `scripts/audit_inventory.py` and this doc). No Lean claim is made or needed for this review-only document.

**Final verdict: accept-with-notes** — round-1 blocker and note N1 are closed and proven; D10's method-name item and D15's main README framing are fixed. Notes for follow-up: (i) run the real wasm32 check on a wasm-std host; (ii) D10 remains partial — `unwrap_or("?")` name fallbacks at `schema_from_ir.rs:319,359,433`; (iii) tools README "Not in scope" section (`:80-85`) still references the deleted `schema.ron` input.
