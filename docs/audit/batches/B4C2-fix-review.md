# B4C2 — Independent fix review of `ded66d59` (B4-D01 / B4-D08 / B4-D09 / B4-D12 / B4R-01)

- Reviewed commit: `ded66d59a4d7687b46a6080c8cdbdb23a4f7e1b0` (`git show ded66d59`, 5 files: `codegen.rs`, `codegen/patch.rs`, `payloads/get_file.rs`, deleted `serde_multipart/unserializers.rs` + `unserializers/input_file.rs`).
- Context: `docs/audit/batches/B4-core-codegen-multipart.md` (B4-D01/D08/D09/D12), `docs/audit/batches/B4-review.md` (B4R-01: both `Patch::Replace` dead).
- Method: diff re-read against current sources, IR/pipeline tracing (`doc_from` → `patch_schema`), clean-tree runs, a stale-file env probe, two local mutants with byte-identical restoration (SHA-256 verified), and a standalone `min_prefix` probe. All cargo runs: `TMPDIR=<worktree>/target/tmp`, features `"full nightly"`, pinned `nightly-2026-04-01`.
- Caveat: the worktree was concurrently edited during this review (sibling multipart work in `serde_multipart/{mod,serializers}.rs`, `types/input_file.rs`, `integration_tests.rs`; HEAD advanced by the docs-only commit `9ce04fef`). The four `ded66d59` code paths are byte-unchanged (`git diff ded66d59 HEAD -- <paths>` empty; hashes below). No ded66 file was left modified by this review.

## Verdict

**accept-with-notes** — all four fixes do what the commit claims; the notes are residual/latent items, none blocking.

| Item | Verdict |
| --- | --- |
| B4R-01 + B4-D12 (`getFile` patches revived, exact-match assert) | **Fixed, proven.** Target `getFile` matches IR `names.0`; search text matches the post-escape, post-`intra_links` markdown exactly once (runtime assert + generated diff). Text-corruption mutant fails on the new assert at `patch.rs:205`. |
| B4-D08 (`TELOXIDE_CODEGEN_WRITE` requires `"1"`) | **Fixed, proven.** Stale-file probe: `=0` and `=true` fail stale and leave the file byte-unchanged; `=1` regenerates it back to HEAD bytes. |
| B4-D09 (`min_prefix` prefix case, `to_uppercase("")`) | **Fixed for the claimed cases**, with residual note N1 (pre-existing multi-byte differing-char panic in the untouched branch). |
| B4-D01 (orphan `unserializers` deleted) | **Fixed.** No references under `crates/`; directory gone; suites + clippy green. |
| Regeneration idempotence | **Proven.** Two `WRITE=1` full runs: zero `regenerated` lines, empty scoped diff; check-only after: PASS. |

## Findings

### 1. B4R-01 / B4-D12 — `getFile` patches really apply; assert is correctly scoped

- Pipeline order makes the new search text exact: `doc_from` (`schema_from_ir.rs:368`) consumes the IR plain `description` (not `description_md`, hence no backticks around the URL), wraps `[File]`/`[getFile]` from `links`, then escapes only `<` → `&lt;` (`schema_from_ir.rs:140`; `>` is left bare). `patch_schema` then runs `intra_links` (the `Target::Any` `Custom` entry precedes the `getFile` entries in `DOC_PATCHES`), rewriting `[getFile]` → ``[`GetFile`]``. The resulting sentence is therefore `...bot&lt;token>/&lt;file_path>, where &lt;file_path> is taken from the response... calling [`GetFile`] again.` — precisely the `text:` at `patch.rs:138` (only `&lt;`, bare `>`, backticked-`GetFile` tail, no backticks around URL/`file_path`). The two independent old defects (target `GetFile` vs IR `getFile` at `bot_api_ir.json:7952`; literal `<token>` + backticks from `description_md`) are both gone.
- Generated output confirms application, not just compilation: `payloads/get_file.rs:8` now carries the `Bot::download_file(file_path, dst)` rewrite and line 12 the `AddLink` definition `crate::net::Download::download_file` (trait method exists at `net/download.rs:72`). This is the only generated diff in the commit.
- Exact-match assert (`patch.rs:201-212`) does not disturb other patch kinds: it lives only inside the `Patch::Replace` arm and only when `key.is_exact()`. `ReplaceLink` (unchanged; exact `Field{sendChatAction, action}` entries already panicked on absent links), `AddLink` (plain insert), and `Custom(intra_links)` (runs on every method) are untouched code paths, and the full codegen suite passing exercises every entry. The single remaining `Replace` in `DOC_PATCHES` is the `getFile` one. Removing the dead `addStickerToSet` patch was necessary, not cosmetic: its sentence occurs nowhere in that method's IR description (`bot_api_ir.json:17545`) or params, so under the new assert it would have panicked with count 0.
- Mutant behaviour corrects one expectation in the tasking: reverting the target to `"GetFile"` does **not** trip the `Patch::Replace` assert, because `check()` (`patch.rs:13`) never calls `patch()` for a non-matching method. It fails instead on the freshness assert (`codegen.rs:98`, "1 generated file(s) are stale") because generated output reverts to the old text — still a loud failure, via the other gate. The exact-match assert itself was proven with a one-character search-text corruption (target correct): panic at `patch.rs:205`, `left: 0, right: 1`, "replace text must occur exactly once".

### 2. B4-D08 — env guard requires exactly `"1"`

`codegen.rs:75` is `var_os(...).is_some_and(|v| v == "1")`. The clean-tree runs alone cannot distinguish write from check mode (nothing to write), so I perturbed `get_file.rs` by one word and used it as a stale probe: with `=0` and with `=true` the `codegen_payloads` test **failed stale and the file hash was unchanged** (`51512676…` before and after each run); with `=1` it passed and restored the file to the HEAD hash (`45a50b67…`, empty `git diff`). Any non-`"1"` value (including unset, empty, `" 1"`) stays check-only — the safe direction; note the B4 recommendation said "trimmed", the implementation is stricter (exact match, no trim), which is acceptable.

### 3. B4-D09 — `min_prefix` fallback is char-boundary-safe; differing-char branch keeps a pre-existing latent panic (N1)

- Fallback branch (`codegen.rs:175`): reached only when `find` sees no differing char, i.e. the shorter string (in chars) is a char-wise prefix of the longer. Then `r.len()` bytes of `l` end exactly on a char boundary (identical char sequence ⇒ identical cumulative byte lengths), so `&l[..r.len()]` cannot panic mid-char. Byte-length comparison `l.len() > r.len()` is equivalent to char-count comparison in this branch. Verified by the three new unit tests (`chat`/`chat_id` both orders, equal, empty) and by a standalone probe with multi-byte prefixes (`ééx`/`é` → `é`, `é`/`ééx` → `é`, equal multi-byte) — no panic. `to_uppercase("")` returns `""` (`codegen.rs:149-155`).
- **N1 (residual, pre-existing, low):** the differing-char branch `&l[..=i]` (`codegen.rs:174`, unchanged by this commit) includes only the first byte of the differing char. The standalone probe with the exact function body panics for `min_prefix("éx", "èy")` ("end byte index 1 is not a char boundary") — the same latent case B4-review flagged. Unreachable today (param names are ASCII snake_case, sentinel is `"\0"`), and not introduced here; worth a one-line fix (`i + ch.len_utf8()`) whenever `codegen.rs` is next touched.

### 4. B4-D01 — orphan deletion is clean

`serde_multipart/unserializers.rs` and `unserializers/input_file.rs` are deleted (directory gone, `git ls-files` shows no entry); `serde_multipart/mod.rs:13-15` declares only `error`/`multipart_policy`/`serializers`, as before. Grep over `crates/` for `unserializers|InputFileUnserializer|StringUnserializer|BytesUnserializer|UnserializerError|forward_to_unsuported` returns **no matches** (remaining mentions are audit docs/tooling outside compiled code). The module was never declared, so deletion cannot break compilation — confirmed by the green suites and clippy below.

### 5. Regeneration idempotence

Two consecutive `TELOXIDE_CODEGEN_WRITE=1` full codegen runs produced **zero** `regenerated` lines and an empty diff scoped to all generated/codegen paths; the check-only run afterwards passes (29/29). The only dirty tracked files during those runs were the sibling's concurrent `serde_multipart` edits (see caveat), not codegen output.

### Notes (non-blocking)

- **N1** — `min_prefix` differing-char slice `&l[..=i]` still panics on a multi-byte differing char (pre-existing; see §3).
- **N2** — Comment at `patch.rs:134-135` says `doc_from` escapes "`<`/`>`"; it escapes only `<` (`schema_from_ir.rs:140`). The patch text itself is correct (`&lt;file_path>` with bare `>`); if `>` escaping is ever added, the assert will fail loud, which is the desired behaviour.
- **N3** — The exact-match assert is gated on `is_exact()`: a future `Patch::Replace` on a non-exact target (`Target::Any`, or `Field` with a `None`) would still fail silently. No such entry exists today (the only `Replace` is exact `Method`).
- **N4** — `patch.rs:267-270` keeps a second `to_uppercase` copy that still unwraps on empty input; unreachable (guarded by `chars().next()` at `patch.rs:229`) and pre-existing (B4-D11 duplication), untouched by this commit.

## Test runs

All runs `TMPDIR=<worktree>/target/tmp cargo test -p teloxide-core --features "full nightly"`, worktree `/home/chechulin/Projects/teloxide-audit-wt`, HEAD `ded66d59` at start (docs-only `9ce04fef` added by a concurrent session mid-review; ded66 code paths unchanged throughout).

| Command / probe | Result |
| --- | --- |
| `--lib codegen` (env unset, baseline) | PASS 29/29 (26 prior + 3 new `min_prefix_tests`) |
| `--lib codegen` with `TELOXIDE_CODEGEN_WRITE=0` (clean tree) | PASS 29/29; `git status` unchanged |
| `--lib codegen` with `TELOXIDE_CODEGEN_WRITE=true` (clean tree) | PASS 29/29; `git status` unchanged |
| Stale probe: one-word perturbation of `get_file.rs`, `--lib payloads::codegen::codegen_payloads` with `=0` | FAIL as expected (stale, `codegen.rs:98`); file SHA-256 unchanged (`51512676…`) ⇒ no write |
| Stale probe, same with `=true` | FAIL as expected (stale); file SHA-256 unchanged ⇒ no write |
| Stale probe, same with `=1` | PASS; file regenerated to HEAD SHA-256 (`45a50b67…`), empty diff |
| `--lib codegen` with `TELOXIDE_CODEGEN_WRITE=1`, run 1 and run 2 (repeat) | PASS 29/29 both; 0 `regenerated` lines; scoped diff empty ⇒ idempotent |
| `--lib codegen` check-only after regeneration + after mutant restoration | PASS 29/29 |
| `--lib min_prefix` | PASS 3/3 (`prefix_related_names`, `differing_names_include_first_difference`, `equal_and_empty_names`) |
| Standalone `min_prefix` probe (exact body copy, `rustc` in `target/tmp`) | Fallback/empty/multi-byte-prefix cases OK; multi-byte differing char ⇒ PANIC (N1) |
| Mutant A: both `getFile` targets → `"GetFile"`, `--lib codegen_payloads` | FAIL exit 101 — `generated file is stale: src/payloads/get_file.rs` at `codegen.rs:98` (patch never invoked; **not** the `Patch` assert — see §1) |
| Mutant B: search text `&lt;token>` → `&lt;tokeX>` (target correct), `--lib codegen_payloads` | FAIL exit 101 — panic `patch.rs:205`: `Patch error: Method(Some("getFile")) replace text must occur exactly once`, left 0 / right 1 |
| `--lib serde_multipart` | PASS 35/35 (33 at B4-review HEAD + sibling-added tests present in the concurrent tree; ded66 deletion itself is grep- and compile-clean) |
| `cargo clippy -p teloxide-core --features "full nightly" --all-targets -- -D warnings` | PASS (exit 0, no warnings reported) |

Mutant restoration: both mutants were undone by reverse edits (never `git checkout`); final SHA-256 of all touched files equals the pre-review baseline — `patch.rs` `80a5ff9d…`, `codegen.rs` `797a7c17…`, `get_file.rs` `45a50b67…`. One mutant attempt initially hit the sibling's mid-edit non-compiling tree (unrelated `serde_multipart` errors); it was restored immediately, verified by hash, and re-run successfully once the tree compiled again. Pre-existing untracked `scripts/audit_inventory.py` and the sibling's concurrent edits were left untouched.
