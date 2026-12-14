# B4 — Independent adversarial review (teloxide-core codegen / multipart)

## Scope and method

- Audited report: `docs/audit/batches/B4-core-codegen-multipart.md` (commit `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`), defects B4-D01…B4-D15.
- Verified against current code at HEAD `0a2fb2bf069f8a0a6cd1f6743cefd1ab0b91d3e2` (worktree rebased on `60ef6e74`; `00e24f93` is an ancestor). All `file:line` below are current-HEAD lines unless stated otherwise.
- Rebase delta in scope since the audited commit (`git diff 00e24f93..0a2fb2bf` over the B4 files): only `serde_multipart/serializers.rs` (+84, appended map-state unit tests), `serde_multipart/integration_tests.rs` (+94, two ManualMap tests; later line numbers in that file shifted by ~94), and unrelated `requests/validation.rs` button-style changes. No B4-D01…D15 code was fixed by the rebase; every defect below was re-checked at HEAD.
- Method: full re-read of the B4 report's primary files at HEAD (`codegen.rs`, `codegen/{schema,schema_from_ir,patch,convert,schema_check/*}.rs`, `serde_multipart/{mod,serializers,error,unserializers*,multipart_policy}.rs`, `types/input_file.rs`, `self_check.rs`, generator call sites in `payloads/codegen.rs`, `payloads.rs`, `requests/requester.rs`, `local_macros.rs`), plus targeted greps to try to refute each claim, an audit of every hand-written/macro `MultipartPayload` and `InputFileLike` traversal, and the executions in "Test coverage re-verification" below. One temporary probe test for B4R-05 was created, run, and deleted; no tracked file was modified.

## Verdict summary

| ID | Verdict | Severity agreement |
| --- | --- | --- |
| B4-D01 orphan `unserializers` | **confirmed** (strengthened) | Medium stands |
| B4-D02 no multipart limits | **confirmed** (clarified) | Medium stands for the shared-reader path; other allocations are largely caller-sized |
| B4-D03 duplicate part names | **confirmed** | Medium stands (server semantics still unknown) |
| B4-D04 no attach/part cross-check | **confirmed** | Medium as a design gap; no live divergence found in current traversals |
| B4-D05 schema-check blind spots pinned | **confirmed + extended** | Medium stands; the report undercounts the sub-gaps |
| B4-D06 `patch_ty` table duplicated | **confirmed** (naming nuance) | Low–Medium stands |
| B4-D07 HashSet order masked by rustfmt | **confirmed** | Low stands |
| B4-D08 `TELOXIDE_CODEGEN_WRITE` presence check | **confirmed** | Low stands |
| B4-D09 `min_prefix` panic | **confirmed + extended** | Low stands (latent) |
| B4-D10 silent IR-lowering fallbacks | **corrected** | Low (generator-alone) to Low–Medium; most paths fail loud in the full gate suite |
| B4-D11 dead/duplicated generator code | **corrected** | Low stands; one sub-claim (BCI) is refuted, see B4R-03 |
| B4-D12 silent doc patches / `replace_block` panics | **confirmed + strengthened** | Low stands, but the hazard is already realized today, see B4R-01 |
| B4-D13 in-stream file errors / wasm misclassification | **confirmed** (timing nuance) | Low stands |
| B4-D14 schema tests read outside the crate | **confirmed + extended** | Low stands |
| B4-D15 stale runbook text | **confirmed** | Low stands |

No defect is refuted outright. The two corrections that matter (D10, D11) change the mechanism, not the existence, of the problem.

## Verdicts

### B4-D01 — Orphaned `unserializers` module — confirmed, strengthened

- `crates/teloxide-core/src/serde_multipart/mod.rs:13-15` declares only `error`, `multipart_policy`, `serializers`. Nothing outside the orphaned files references `InputFileUnserializer`/`StringUnserializer` (grep over `crates/`).
- `unserializers.rs:1-3` declares `mod bytes; mod input_file; mod string;`, but `git ls-files crates/teloxide-core/src/serde_multipart` shows only `unserializers/input_file.rs` under that directory; `bytes.rs`/`string.rs` do not exist. `unserializers/input_file.rs:9-10` additionally imports the missing `bytes::BytesUnserializer`.
- `forward_to_unsuported_ty!` is invoked at `unserializers/input_file.rs:107` and defined nowhere in the repo (grep; the similarly named `forward_all!` at `requests/requester.rs:1963` is unrelated, as the report says).
- Strengthening the report did not state: the orphan is stale against the *current* `InputFile` shape, not merely undeclared. Its test (`unserializers.rs:91-117`) constructs `InputFile::Url(..)`, `InputFile::FileId(..)`, `InputFile::Memory { file_name, data }`, `InputFile::File(..)` enum variants, but current `InputFile` is a struct with a private `InnerFile` enum (`types/input_file.rs:46-59`, constructors `url`/`file_id`/`memory`/`file` at `types/input_file.rs:148-183`). Its `serialize_newtype_variant` dispatch on variants `File`/`Url`/`FileId`/`Memory` (`unserializers/input_file.rs:57-76,93-98`) can never fire against the current `Serialize` impl, which always serializes a plain string via `attach_or_value` (`types/input_file.rs:304-311,261-276`). So "declare the module and restore two files" (report's alternative) would still not compile or work; deletion is the only sane option, replace path being `deserialize_file_reference` (`types/input_file.rs:66-99`).
- `unreachable!()`s at `unserializers/input_file.rs:162,184` and TODOs at `:58,62,74,173` confirmed as cited.

### B4-D02 — No limits before materialization in multipart — confirmed, clarified

- `collect_attachments` (`serde_multipart/mod.rs:50-65`) pushes every visited upload into an unbounded `Vec`; no count cap. `JsonPartSerializer.buf` grows unbounded (`serializers.rs:387-392,472-493`); scalars clone (`serializers.rs:310-363`); map keys pass through `serde_json::to_value` (`serializers.rs:265`). No `MAX`/limit constant exists in `serde_multipart` (grep).
- Worst case confirmed and slightly worse than stated: the shared-reader slow path (`types/input_file.rs:569-603`, loop at `:579-592`) reads the whole stream into `Vec<Bytes>` in 1 KiB chunks with no ceiling, and this happens inside `append_attachments` (`serde_multipart/mod.rs:108-116`), i.e. while *constructing* the form. In `Bot::execute_multipart` (`bot.rs:300-317`) that future is awaited (`params?.await`, `bot.rs:307`) *before* `net::request_multipart` builds the request, so no client/request timeout (`net.rs:97-102`, a no-op builder wrapper off emscripten) bounds it. An infinite/slow shared reader materializes forever before any transport timeout exists.
- Clarification on severity scope: the scalar/JSON-part allocations mostly copy data the caller already materialized (a huge `String` caption, a `Vec` of pre-built `InputFile`s). The unbounded *amplification* paths are (a) the shared reader above, (b) exclusive readers/files streaming without any length or duration bound (bounded in practice by the server/client timeout during send), and (c) map-key `to_value` trees for custom payloads. Medium stands on (a) alone.

### B4-D03 — Duplicate part names for post-init clones — confirmed

- `append_attachments` (`serde_multipart/mod.rs:108-115`) emits one part per visited upload with no id de-duplication; the wasm fetch branch has the same shape (`serde_multipart/mod.rs:80-87`, not cited in the report).
- Current lines for the pinning test: `clone_after_id_initialization_shares_attachment_identity` at `serde_multipart/integration_tests.rs:928-951` (report's 834-855 shifted by the rebase), asserting two parts under one name with filenames `a.bin`/`other.bin`. The concession in `types/input_file.rs:216-217` is verbatim as cited.
- Adversarial addition: the test suite's own oracles disagree. `multipart_parts` asserts `parts.insert(name, ..).is_none(), "duplicate part"` (`integration_tests.rs:84`), and the SendPoll wire test asserts attach ids are unique (`integration_tests.rs:138`, `attach_ids.len() == attach_id_set.len()`), while `assert_attach_ids_match_parts` (`integration_tests.rs:872-887`) sorts both sides *including duplicates* and therefore blesses the duplicate-name shape. The wire runbook invariant is `docs/development/wire.md:15` ("exactly one intended multipart part named `<id>`" per reference, and vice versa).
- Severity nuance: post-init clones share the same inner source, so contents normally coincide and only the filename metadata (and, for `File` paths, the open-time content if the file mutates between the two opens) can differ. The finding stands as a documented invariant violation with unknown server semantics; the report's open question 1 is the right blocker for choosing dedup vs documentation.

### B4-D04 — No cross-check of collected attachments vs `attach://` references — confirmed

- `to_form`/`to_form_ref` serialize then collect with no comparison (`serde_multipart/mod.rs:33-35,45-47`). `InputFile` serialization renders only a string (`types/input_file.rs:304-311`), so the serializer layer cannot see ids without new plumbing; the report's proposed fixes are the right shape.
- I audited every current traversal for a *live* divergence and found none: hand-written impls (`requests/multipart_payload.rs:15-117`), macro leaf impl (`local_macros.rs:393-407`), and each `InputFileLike` impl (`types/input_file.rs:676-728`, `types/input_media.rs:94-180` incl. LivePhoto pair and video thumbnail+cover, `types/input_paid_media.rs:20-80`, `types/poll_media.rs:78-160`, `types/input_story_content.rs:15-45`, `types/input_profile_photo.rs:46-50`, `types/inline_query_result.rs:84-125`, `types/input_message_content.rs:156-185` — Widget/SharedWidget carry no files, verified in `types/widget.rs:157-294` — `types/input_rich_message.rs:261-270,382-390,427-490,579-590,782-792`). Matches are exhaustive over variants, so a *new variant* fails compilation; the residual risk is a *new field* on an existing struct (e.g. a future thumbnail on a media type) whose `files()` tuple is hand-listed (`types/input_media.rs:861-887`). Medium stands as a future/API-evolution design gap and for downstream custom `MultipartPayload` impls; it is not a live wire bug today.

### B4-D05 — Schema-check blind spots pinned as passing — confirmed and extended

All cited pins verified at HEAD with the report's line numbers (files unchanged by the rebase):

- Method string-enum loss pin: `ron_check.rs:722-739`.
- `RawTy(_) vs any kind` accepted: `ron_check.rs:439-440`; `String|Url vs String{..}` ignores lengths/enumeration: `ron_check.rs:414-417`.
- Object integer min/max/enumeration ignored: implementation compares only the `Kind` discriminant (`rust_types_check_codegen.rs:625-631`, then only Reference/Array/String-enum arms follow), pin at `rust_types_check_codegen.rs:1576-1598`.
- Bool requiredness skipped: implementation guard `rust_types_check_codegen.rs:696-705`, pin at `:1600-1622`.
- Empty-side string-enum skip: implementation `rust_types_check_codegen.rs:654-667`, pin at `:1559-1574`.
- `AnyOf` member loss ignored: pin at `rust_types_check_codegen.rs:1653-1669`; the discriminant check at `:625` passes for any two `AnyOf`s.

Extensions the report missed (same defect class):

1. Method *integer* enumeration is also ignored: `Kind::Integer { enumeration: _ }` at `ron_check.rs:382`. The integer-restrictiveness check (`ron_check.rs:397-412`) compares only min/max.
2. `bool` against a literal-true API type is accepted by pin (plain `bool` admits `false` where the API cell is `True`): `ron_check.rs:705-709` inside `true_literal_does_not_match_unrestricted_bool` (`:696-710`). The reverse pin (True vs unrestricted bool fails) exists at `:700-704`, so the asymmetry is deliberate-but-pinned, exactly like the other gaps.
3. Object-side string `min_len`/`max_len`/`default` are ignored too: the String arm destructures them as `_` (`rust_types_check_codegen.rs:649-652`) and only compares enums when both sides are non-empty.
4. The report's heading says "Four gaps" but enumerates six-plus sub-gaps; with the above there are at least nine distinct unchecked dimensions. Also note `union_arms_are_deliberate_exceptions` (`ron_check.rs:741-772`) pins RawTy-vs-AnyOf acceptance *by design* (Recipient-style wrappers) — the genuine blind spot is that no check verifies the members of the Rust-side wrapper type against the union, which neither pin nor comment states.

### B4-D06 — `patch_ty` table exists twice — confirmed (naming nuance)

- JSON copy: `schema_overrides.json:3129` (11 entries: 1×`String→Url`, 2×`Option<String>→Option<Url>`, 5×`Option<u64>→Option<DateTime>`, 3×`Option<i64>→Option<DateTime>`; `_provenance` at `:7`). Applied copy: `patch.rs:264-300` (entry lists at `:266,272,280-286,292-296`), applied once in `schema.rs:12`. `schema_from_ir.rs:306-311` documents the JSON copy as provenance-only. No Rust code reads `overrides["patch_ty"]` (grep), and no equivalence test exists.
- Nuance the report omits: the JSON `method` fields are camelCase API names (`setWebhook`, `answerCallbackQuery`, … at `schema_overrides.json:3131-3200`) while `patch.rs` keys are snake_case `names.2` values (`set_webhook`, … at `patch.rs:266-296`); the two tables agree today only modulo `to_snake` conversion (`schema_from_ir.rs:156-169,366`). An equivalence test must normalize names, which is presumably why none was written.

### B4-D07 — Determinism rides on rustfmt import reordering — confirmed

- `payloads/codegen.rs:1519-1520` collects uses into `HashSet<String>` (`use` at `:4`), joined in iteration order (`:1539-1547`, crate uses even joined with `""`). `std` HashSet order is per-process randomized, so pre-format output is nondeterministic.
- Stability comes solely from `reformat` (`codegen.rs:28-48`) running external rustfmt with the workspace `rustfmt.toml`, which does not set `reorder_imports` (file is 7 lines, `rustfmt.toml:1-7`) and relies on its default `true` plus nightly-only `imports_granularity = "Crate"` (`:4`). CI pins nightly rustfmt via `RUSTFMT` (`.github/workflows/ci.yml:177-188`, toolchain var at `:31`); `docs/testing.md:33-36` concedes stable rustfmt "may generate a diff". No other generator HashSet feeds output order (the `ron_check.rs:542` HashSet is membership-only; `Doc.md_links` is an insertion-ordered `IndexMap` built from a `BTreeMap`, `schema.rs:1,56`, `schema_from_ir.rs:24-26`).

### B4-D08 — `TELOXIDE_CODEGEN_WRITE` presence check — confirmed

Exactly as cited: `codegen.rs:72` is `std::env::var_os("TELOXIDE_CODEGEN_WRITE").is_some()`, so `=0`, `=false`, and even the empty string all enable write mode, while docs prescribe `=1` (`codegen.rs:63,97`, `docs/testing.md:25`, `docs/development/bot-api.md:25`). The check-only comment at `codegen.rs:68` therefore depends on total absence of the variable. No parsing test exists (grep).

### B4-D09 — `min_prefix` panic on prefix-related names — confirmed and extended

- `codegen.rs:160-166`: zips chars and panics when no differing char exists. Both callers append only a `"\0"` sentinel protecting the *last* pair (`local_macros.rs:2170-2177`, `requests/requester.rs:2280-2287`), so any internal prefix pair (or duplicate name) among `Into`/`Collect` params panics generation. `to_uppercase` (`codegen.rs:146-149`) panics on empty input via `chars.next().unwrap()`.
- Extensions: (a) equal names panic the same way (duplicate param names from a malformed IR/override are at least as plausible as prefix pairs); (b) the slice `&l[..=i]` at `codegen.rs:164` is also not a char-boundary-safe expression — `i` is the byte index of the first char of the differing character, so for a multi-byte differing char (e.g. `("éx","èy")`) the inclusive slice ends mid-char and panics. Param names are ASCII snake_case today, so this is latent in the same class, but the report's recommended fix ("return the shorter string") must also handle (a) equal strings (returning either is fine for distinctness purposes only if callers then also collide — equal input names are a schema error, panic is arguably right there) and (b) char-boundary slicing (`&l[..i + ch.len_utf8()]` or `char_indices` aware prefix length).

### B4-D10 — Silent fallbacks in IR lowering — corrected

The fallbacks exist exactly as cited (`schema_from_ir.rs:49-71` unknown kind → `String`, `or` → first alternative, missing reference name → `RawTy("?")`; `:281,298` `unwrap_or("?")`; `:280,297` missing arrays → empty; `:373,420` `tg_category` → `""`; `:440` api version → `"10.5"`). A malformed IR lowers to `Ok` Schema. But "silent" overstates the end-to-end behavior for most cases, because other gates fail loud (with worse messages):

- Unknown type kind: the checker-side lowering *panics* — `api_schema.rs:62` `panic!("unknown DOM IR type kind {other}")`, reached via `ron_check.rs:456-457`. The generator side would emit `String` payloads, but generator freshness tests then fail against checked-in files unless someone runs write mode blindly.
- Missing reference name: both sides default to `"?"` (`schema_from_ir.rs:61`, `api_schema.rs:53`), and `ron_check` then reports `ParamRawTyDoesNotMatch` (`ron_check.rs:423-434`) — detected, albeit confusingly.
- Missing method/param names (`"?"`): method existence checks fail (`ron_check.rs:544-550,585-587`), and a parameter literally named `?` would make generated Rust unparseable by rustfmt in `reformat` (`codegen.rs:32-42` panics) — loud.
- `or` without override, first alternative a concrete kind: `ParamTyDoesNotMatch` vs the checker's `AnyOf` (`ron_check.rs:441-446`) — detected unless the first alternative lowers to `RawTy`, which the D05 blind spot accepts.
- Genuinely silent: `tg_category` (written at `schema_from_ir.rs:373,420`, read nowhere — grep shows no consumer) and `tg_categories` (see D11), and the api-version default (`:440`): if `api_version.ver` were dropped from overrides, the `"10.5"` default would coincidentally match the current IR version check (`ron_check.rs:533-540`) and only diverge after a version bump — at which point the version-mismatch panic fires anyway.

Verdict: mechanism confirmed, end-to-end silence refuted for kind/name cases. Severity Low is right; the fix (return `Err` from `generate`, whose signature already supports it, `schema_from_ir.rs:194`) remains worthwhile for error quality. See also B4R-04 for the checker side's own silent defaults, which the report missed entirely.

### B4-D11 — Dead and duplicated generator code — corrected

Confirmed sub-claims:

1. `is_multipart_param` is dead — with a wording correction: it is never *called* at all (`schema_from_ir.rs:171-191`); `let _ = is_multipart_param;` at `:363` merely references the function item to silence dead-code. It is not "computed then thrown away" per param.
2. `Method.notes` initialized empty at `schema_from_ir.rs:374,421` (and in the one test fixture, `payloads/codegen.rs:1714`), read nowhere (grep `.notes` over generator code: no hits; field declared `schema.rs:40-41`).
3. `Schema.tg_categories` built at `schema_from_ir.rs:433-444`, declared `schema.rs:22`, read by no generator/check (grep). Per-method `tg_category` (`schema.rs:39`) is likewise write-only (contrast `tg_doc`, which *is* read at `ron_check.rs:297-302`).
4. `Convert::Id(Type)` payload never read: constructed at `convert.rs:20,28,30`, matched only as `Id(_)` at `payloads/codegen.rs:1659`, `local_macros.rs:2164,2213`, `requests/requester.rs:2274,2311`; `#[allow(dead_code)]` at `convert.rs:4`.
5. `to_uppercase` duplicated byte-identically: `codegen.rs:146-149` and `patch.rs:259-262`. (Minor divergence in callers: `patch.rs`'s copy is only called behind a `chars().next()` guard at `patch.rs:221`, so its empty-input panic is unreachable; the `codegen.rs` copy is the reachable one — see D09.)

Refuted sub-claim (within item 6): the ~100-line generic-prefix algorithm *is* duplicated (`local_macros.rs:2141-2257` vs `requests/requester.rs:2252-2355`, prefix computation at `local_macros.rs:2159-2189` vs `requests/requester.rs:2269-2287`), but the `business_connection_id → "BCI"` workaround exists **only** in the `local_macros.rs` copy (`:2186-2188`) and is absent from `requests/requester.rs`. The report's "including the same BCI FIXME workaround" is wrong, and the workaround is currently unreachable — see B4R-03. The two copies have also diverged in small ways beyond their intentionally different output templates (e.g. `Type::Option(_)` vs `schema::Type::Option(_)` at `local_macros.rs:2162` vs `requests/requester.rs:2292`).

Item 7 (doc-link resolution twice) confirmed with a nuance: `DocLinkContext::target_exists`/`doc_from` (`schema_from_ir.rs:83-142`, comment "Mirrors patch.rs intra_links" at `:84`) and `intra_links` (`patch.rs:210-251`) are sequential stages, not identical functions: the first decides which links survive into `md_links` at all (deny-list, existence sets), the second rewrites survivors to `crate::…` paths. One real divergence: capitalization of a lowercase link text uses ASCII-only uppercasing of the first byte in stage one (`schema_from_ir.rs:100-102`) vs full `char::to_uppercase` in stage two (`patch.rs:227,246`, via the duplicated helper) — only distinguishable for non-ASCII link texts, which type-link texts are not today.

### B4-D12 — Doc patches fail silently; opaque `replace_block` panics — confirmed and strengthened

- `Patch::Replace` is bare `str::replace` with no occurrence assertion (`patch.rs:204`), while exact-target `ReplaceLink` panics when absent (`patch.rs:190-192`). `replace_block` panics with empty messages on duplicate markers (`codegen.rs:125,131`) and the "Coulnd't" typo (`codegen.rs:123,129`), exactly as cited.
- Strengthening (report framed this as hypothetical drift risk; it is already realized — see B4R-01 for the full evidence): both `Replace` patches in `DOC_PATCHES` are no-ops against today's IR. The `getFile` patch targets `Some("GetFile")` but method `names.0` is the IR name `getFile` (`bot_api_ir.json:7952`, `schema_from_ir.rs:365-366`), so `check()` (`patch.rs:4-14`) never matches, and generated `payloads/get_file.rs:8` still contains the original download-link text; additionally its search text contains literal `<token>` while `doc_from` has already escaped `<` to `&lt;` (`schema_from_ir.rs:140`, patching happens after in `schema.rs:11`). The `addStickerToSet` patch text (`patch.rs:132-136`) does not occur in that method's IR description at all. Fixing the target case alone would leave the `AddLink` patch (`patch.rs:145-151`) adding a dangling link definition whose phrase the failed `Replace` never inserted.

### B4-D13 — File/read errors become in-stream errors; wasm misclassification — confirmed (timing nuance)

- `File::open` failure becomes a one-item error stream in the part body (`types/input_file.rs:365-383`, error arm `:373-377`); shared-reader failure likewise (`types/input_file.rs:550-567`). Both surface during `reqwest` send, after earlier parts may already have streamed — the report's ambiguous-outcome point stands. (Exclusive-reader mid-stream errors have the same shape via `FramedRead` at `types/input_file.rs:535-536`, inherent to streaming; the report's "open eagerly" fix only covers the `File` path.)
- Wasm path nuance the report blurs: `File`/`Read` sources fail *before* transport, in `finish_form` (`serde_multipart/mod.rs:80-87`) via `into_fetch_part` returning `io::ErrorKind::Unsupported` (`types/input_file.rs:403-413`). The classification defect is real but timing is correct: `Error::Io` maps bare to `RequestError::Io` (`error.rs:63`) without the `InvalidData`-wrapped `Error` source (`error.rs:65-68`), so `is_multipart_serialization_error()` (`error.rs:51-57`, requires `source.is::<Error>()`) returns `false` for a serialization-configuration error. Confirmed as cited.

### B4-D14 — Schema-check tests read files outside the crate — confirmed and extended

- The generated test template reads `../../tools/bot-api-dom/legacy/custom_v2.json` and `../../docs/bot-api-10.5/legacy-object-field-debt.json` relative to `CARGO_MANIFEST_DIR` (`rust_types_check_codegen.rs:1150-1162`, copied verbatim into `rust_types_check_tests.rs:2996-3004`), panicking via `.expect(...)` when absent. I verified with `cargo package --list -p teloxide-core --allow-dirty` that the packaged crate *does* include `src/codegen/bot_api_ir.json` and `src/codegen/schema_overrides.json` but cannot include `tools/` or `docs/` at those relative paths, so `cargo test` on an extracted packaged crate fails in `test_rust_objects` exactly as claimed.
- Extension: the template's own `dom_ir()` helper also reads from disk instead of embedding (`rust_types_check_codegen.rs:1025-1032`; generated copy at `rust_types_check_tests.rs:2879-2884`), unlike `api_schema::get_api_schema` which correctly uses `include_str!` (`api_schema.rs:19`). This one happens to work in a packaged crate because the IR lives under `src/` (package list above), but it is the same anti-pattern and makes the three `dom_subset_rejects_*` unit tests do file IO they don't need.
- `project_root()` (`codegen.rs:151-156`, asserts crate-root `CHANGELOG.md`) and `reformat`'s hard-coded `../../rustfmt.toml` (`codegen.rs:37`) confirmed as cited; both break or misbehave outside a full workspace checkout (in a packaged crate `../../rustfmt.toml` does not exist).

### B4-D15 — Stale runbook text — confirmed

- `docs/development/bot-api.md:7-8` still lists `crates/teloxide-core/schema.ron` as "method codegen source" and `crates/teloxide-core/custom_v2.json` as the local mirror; neither exists in the crate (crate `AGENTS.md` correctly states the IR is canonical and `schema.ron` no longer exists). Additional stale line the report didn't cite: `:17` "then both local method schemas when methods change" (there is now one schema pipeline, IR + overrides).
- `tools/bot-api-dom/README.md:1` titles the lane "(parallel, not a cutover)" and `:6-8` says it runs alongside legacy inputs with "Nothing legacy is removed", while `schema::get()` consumes the IR as sole input (`schema.rs:8-15`) and the same README at `:28` calls `legacy/custom_v2.json` a "historical mirror snapshot (deleted from teloxide-core; pinned drift comparisons only)" — internally inconsistent as well as stale.

## New findings (missed by B4)

### B4R-01 — Both `Patch::Replace` doc patches are already dead (live instance of B4-D12)

- **Severity:** Low (rustdoc content only; no wire/code impact, but the `getFile` doc is the `Bot::download_file` guidance users read).
- **Evidence:** `patch.rs:139,146` target `Target::Method(Some("GetFile"))`; `patch_schema` matches on `method.names.0` (`patch.rs:12-14`), which is the IR name verbatim (`schema_from_ir.rs:365-366`), and the IR name is `getFile` (`bot_api_ir.json:7952`). Generated output confirms the patch never fires: `payloads/get_file.rs:8` still reads "can then be downloaded via the link https://api.telegram.org/file/bot&lt;token&gt;/&lt;file_path&gt;…" instead of the `Bot::download_file` rewrite at `patch.rs:140-143`. Second, independent failure layer: even with the case fixed, the search text at `patch.rs:141` contains literal `<token>`/`<file_path>`, but `doc_from` escapes `<`→`&lt;` during lowering (`schema_from_ir.rs:140`) before `patch_schema` runs (`schema.rs:11`) — visible as `&lt;token&gt;` in the generated doc. The `addStickerToSet` Replace (`patch.rs:132-136`) is likewise a no-op today: its text occurs nowhere in that method's IR description (`bot_api_ir.json` method `addStickerToSet`) or generated doc. All other `DOC_PATCHES` targets use correct camelCase (`sendChatAction` at `patch.rs:48-115`, `addStickerToSet` at `:132`) and the exact `ReplaceLink` patches demonstrably fire (generator tests pass through `schema::get()` → `patch_schema` without panicking).
- **Recommendation:** Fix the target to `getFile`, match the escaped text (or patch before escaping), and implement B4-D12's occurrence assertion — it would have failed loudly on both patches. Add a generated-doc assertion for the `download_file` phrase in `get_file.rs` output.

### B4R-02 — Both schema gates are one-directional; extra params/fields and stale override keys are invisible

- **Severity:** Medium (same gate-integrity class as B4-D05; silent wrong-API-surface risk during Bot API updates).
- **Evidence:** (a) `ron_check` iterates only API-side arguments (`ron_check.rs:258-270`, sibling variant `:132-176`); the reverse existence loop covers *methods* only (`ron_check.rs:542-550`). A schema/override param that does not exist in the API method — a typo'd `destination_overrides.add` name (`schema_from_ir.rs:331-352`), a `drop` typo that fails to drop (`:291-303`), or any extra `param_ty` — is never flagged; the generated payload simply gains a bogus serialized field. (b) `check_object` iterates only API fields (`rust_types_check_codegen.rs:789-808`); extra Rust fields on a hand-written type never produce an error (only `FieldDoesNotExist` in the API→Rust direction exists, `:803-806`), so an invented optional field (or a field that should have been removed after an API revision) passes silently. (c) Override lookups in `generate` are all one-way by-section (`ov_methods` built `:195`, consumed by IR name `:282`; `destination_overrides` `:290`; `param_ty` `:305`; `multipart` `:359-362`; `tg_categories` `:433-438`): override entries keyed by names that do not exist in the IR are silently never consumed, with no subset validation in the Rust gates (the external DOM-lane Python audit may catch some of this, but the Rust check suite — the gate developers actually run — does not).
- **Recommendation:** Add reverse loops with explicit exception lists: schema params → API params (exceptions: synthetic `TargetMessage` destination params and sibling-only params), Rust fields → API fields (exceptions via the existing `IgnoreObjectField` machinery), and override keys → IR names. At minimum, assert in `schema_from_ir::generate` that every `param_ty`/`multipart`/`destination_overrides` key referenced exists.

### B4R-03 — The "BCI" generic-name workaround is dead code, and the duplicated generators have already diverged

- **Severity:** Low (dead code in a test-only generator; latent divergence risk if the parameter's conversion class ever changes).
- **Evidence:** `local_macros.rs:2186-2188` rewrites the prefix for `business_connection_id` to `"BCI"` to avoid clashing with `impl<B> Requester`. But `prefixes` is built only from params that are non-`Option` (`local_macros.rs:2162`) and non-`Convert::Id` (`:2164`), while every `business_connection_id` parameter in the current schema is `RawTy("BusinessConnectionId")` or `Option<RawTy("BusinessConnectionId")>` (all 52 `param_ty` entries plus 6 synthetic-method params in `schema_overrides.json`, verified programmatically; IR base lowering gives the same `RawTy`, `schema_from_ir.rs:61`). `convert_for` maps that to `Convert::Id` (`convert.rs:28`). Hence `prefixes.contains_key("business_connection_id")` is always false today and the branch can never fire. The duplicated algorithm in `requests/requester.rs:2280-2287` has no BCI branch at all, contradicting B4-D11 item 6's "including the same BCI workaround" (see D11 verdict). If `BusinessConnectionId`'s conversion ever became `Into` (e.g. a String-like newtype), the forward-macro copy would suddenly activate this branch while the trait copy would generate a conflicting generic `B` — precisely the divergence the duplication invites.
- **Recommendation:** Delete the dead branch now, or (better, per B4-D11) extract the prefix algorithm into one helper in `codegen.rs` used by both generators, with the BCI rule — if still wanted — applied in exactly one place with a test that constructs a synthetic method exercising it.

### B4R-04 — Checker-side IR lowering (`api_schema`) has its own silent fallbacks; malformed object kinds silently erase objects

- **Severity:** Low-Medium (test-gate integrity; the checker is the reference the generator is validated against).
- **Evidence:** `kind_from_ir` uses `"?"` for missing kind/reference names (`api_schema.rs:25,53`), silently drops enumeration entries of the wrong JSON type via `filter_map` (`:30-33,39-42`), and defaults version/date components to `0`/`"0.0.0"` (`:67-79`). Most importantly, object lowering maps any kind other than `"fields"`/`"elements"` to `ObjectData::Unknown` (`:85-110`) — indistinguishable from the legitimate IR `unknown` kind (10 objects) — and a fields-object whose kind is typo'd therefore contributes *zero* fields to every object check, while the DOM full-objects check also skips non-`fields` objects (`rust_types_check_codegen.rs:1090-1091`). By contrast an unknown *type* kind panics (`api_schema.rs:62`): the two lowerings of the same IR fail in opposite ways (generator side silent `String`, checker side panic) for types, and both sides are silent for object kinds. B4-D10 covered only the generator side.
- **Recommendation:** Make `api_schema::from_dom_ir` panic (or error-collect) on unknown object kinds other than the exact IR `unknown`, on missing names, and on dropped enumeration entries — fail-loud in the checker is correct, it just needs to be uniform and attributable.

### B4R-05 — User-controlled `InputFile` filenames reach multipart headers with CR/LF intact

- **Severity:** Low (header-injection-shaped malformation; requires the application to forward an attacker-controlled filename — plausible for bots that echo user-uploaded file names — and impact is bounded by the server's parser rejecting or misreading the part).
- **Evidence:** Teloxide passes filenames unchecked: setter `types/input_file.rs:186-189` stores any `Cow<str>`; path basename guessing at `:280-288`; every `Part::file_name(filename)` call site (`:380,386,408,536,547`) forwards it verbatim. Empirical probe (temporary integration test using the public `reqwest` multipart API exactly as teloxide calls it, run at HEAD and removed afterwards): a filename `a"<CRLF>Injected: yes<CRLF><CRLF>body` is emitted with the CR/LF bytes *present* in the `Content-Disposition` header value (reqwest 0.13.5 backslash-escapes `"`/`\`/CR/LF but leaves the CR/LF bytes in place, opening a fake header/body boundary). Part *names* do not have this problem (attachment ids are UUID hex, `types/input_file.rs:218-221`; flatten-map keys go through reqwest's percent-encoding `name*=utf-8''` path). The defect is inherited from reqwest's filename escaping, but teloxide owns the boundary where the untrusted filename enters (its own setter and filesystem guessing) and currently documents no restriction.
- **Recommendation:** Reject or strip CR/LF (and ideally other control chars) in `InputFile::file_name` and in guessed path basenames before `Part::file_name`, or document the inherited limitation on `file_name()`; upstream reqwest fix is the systemic cure.

### B4R-06 — `replace_block` cannot find markers in CRLF files; no EOL pin for generated files

- **Severity:** Low (generator portability; Windows checkouts with `core.autocrlf=true`).
- **Evidence:** Block markers are searched as `// START BLOCK {title}\n` / `// END BLOCK {title}\n` (`codegen.rs:104-105`) in the raw file text read at `codegen.rs:102`. A CRLF checkout contains `…{title}\r\n`, which does not contain the `\n`-terminated pattern, so block generators (payload mods `payloads.rs`, requester methods, requester forward) die with the "Coulnd't find start/end" panic (`codegen.rs:123,129`). Newline normalization exists only for the *comparison* in `ensure_files_contents` (`codegen.rs:76-80,141-143`), not in `replace_block`. The repo has no `.gitattributes` pinning `eol=lf` (verified absent), so nothing prevents CRLF materialization of the generated files that contain the markers (`payloads.rs:15,493`, `requests/requester.rs:147,1948`, `local_macros.rs:449,2135`).
- **Recommendation:** Normalize `\r\n → \n` on read inside `replace_block` (write-back already goes through the normalized comparison in write mode), and/or add `.gitattributes` with `*.rs text eol=lf` for the marker-bearing files.

## Checked and rejected (adversarial hypotheses that did not hold)

- **Live traversal divergence (multipart):** audited all hand-written and `InputFileLike` traversals listed under B4-D04, including rich blocks (media variants, collage/slideshow/details nesting, list items), poll media, paid media, stories, live-photo pairs, and inline results. No current shape renders an `attach://` that traversal misses. B4-D04 remains a design gap, not a live bug.
- **Shared-reader `expect()` panics** (`types/input_file.rs:600-601`): unreachable in practice — every waiting clone holds an `Arc` to the outcome sender for its whole `shared_outcome` future, and the reading clone's `PublishReadOutcome` guard publishes `Cancelled` on drop (`types/input_file.rs:484-490,573-574`). No panic path found.
- **`doc_from` link-wrapping cursor** (`schema_from_ir.rs:110-142`): wrapping the first occurrence of the link text at/after a monotonically advancing cursor is correct *given* provider links arrive in document order; I found no generated doc exhibiting a wrongly-wrapped occurrence. Not promoted to a finding without a concrete counterexample; the duplicated-logic concern is already B4-D11 item 7.
- **Missing `stacker` guard in multipart path:** `execute_json` wraps serialization in `stacker::maybe_grow` (`bot.rs:262`) while multipart (`bot.rs:301,334`) does not. Not promoted: for generated payloads, recursive `validate()` runs *before* serialization in both paths (`bot.rs:260,300`) and would recurse first anyway; for custom deep payloads the deserialization side recurses comparably. Asymmetry is real but not independently exploitable within B4 scope.
- **`self_check` order/case sensitivity:** `active_usernames` comparison is order-sensitive (`self_check.rs:85-92`) and username comparison is case-sensitive (`:76-83`). Without an official Telegram guarantee on username-list ordering or canonical casing, these are speculations, not defects; noted here only as rejected hypotheses. The report's self_check coverage observations (async wrappers untested, most of the 12 flags unexercised individually, no `#[non_exhaustive]` on `ExpectedBotCapabilities`) are accurate — the flag macros at `self_check.rs:102-127` are mechanical and the six tests pass (re-verified below).

## Test coverage re-verification (executed at HEAD)

All commands run with `TMPDIR=<worktree>/target/tmp`, features `"full nightly"`, check-only generator mode (tree remained clean for `crates/teloxide-core/src`):

| Command | Result |
| --- | --- |
| `cargo test -p teloxide-core --features "full nightly" --lib codegen` | PASS (26 tests) |
| `cargo test -p teloxide-core --features "full nightly" --lib serde_multipart` | PASS (**33** tests — report said 26 at `00e24f93`; +5 `map_state_tests` in `serializers.rs:559-641` and +2 ManualMap integration tests added by the rebase) |
| `cargo test -p teloxide-core --features "full nightly" --lib schema_check` | PASS (19 tests) |
| `cargo test -p teloxide-core --features "full nightly" --lib self_check` | PASS (6 tests) |
| `cargo test -p teloxide-core --features "full nightly" --test shared_input_file` | PASS (1 test) |

Other executed checks: `bot_api_ir.json` is byte-identical to `tools/bot-api-dom/expected-ir.json` (2,091,648 bytes, SHA-256 prefix `cc29672f…`), with 194 methods / 426 objects (387 `fields`, 29 `elements`, 10 `unknown`) — report's architecture numbers verified. `cargo package --list -p teloxide-core --allow-dirty` confirms `src/codegen/bot_api_ir.json` and `schema_overrides.json` ship in the package while `tools/`/`docs/` paths do not (B4-D14). The B4R-05 filename probe (temporary test, removed) confirmed raw CR/LF emission into the `Content-Disposition` header.

Report coverage claims that remain accurate: generator freshness is self-consistency only (one check run, no generate-twice determinism test, no write-then-check test); `schema_from_ir` has exactly one direct unit test (`schema_from_ir.rs:447-457`); synthetic-method exception list in `ron_check.rs:491-505` matches the 11 overrides synthetics today with no sync assertion between the two (extra instance of B4R-02's one-way theme); multipart wire tests are strong for the shapes listed, with the gaps the report names (no limits, duplicate-name semantics pinned instead of decided, float NaN/inf rendering `NaN`/`inf` as text at `serializers.rs:346-352` vs `null` in nested JSON — a real but merely diagnostic inconsistency, both forms are rejected server-side for out-of-domain coordinates).

## Open questions carried forward (unchanged in substance)

The report's eight open questions stand. Two updates from this review: Q1 (duplicate part names) now also has the contradictory-oracle evidence under B4-D03; Q3 (unserializers revival) is effectively answered by B4-D01's strengthening — revival would require rewriting against the current `InputFile` struct, so deletion is the only proportionate option. B4R-01 should be folded into the B4-D12 fix (case target + occurrence assertion + escaped-text matching).
