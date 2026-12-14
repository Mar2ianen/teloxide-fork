# B9 — Formal verification, CI and test infrastructure audit

## Scope

- Audited at HEAD `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58` (detached worktree
  `/home/chechulin/Projects/teloxide-audit-wt`), read-only except this file.
- In scope: `verification/`, `crates/teloxide-core/lean/**`,
  `docs/development/verification*.md`, `docs/development/testing*.md`,
  `.github/workflows/**`, `fuzz/**`, `Justfile`, `crates/*/tests/**`, root
  `tests/`, `benchmarks/`, `scripts/` (defect hunt), and `[features]` in all
  `crates/*/Cargo.toml`. `docs/testing.md` was read only because
  `docs/development/verification.md:21` and `docs/development/testing.md:3`
  name it the operational guide.
- Method: static inspection + `grep`/`wc` counts. The Lean gate was **NOT RUN**
  in this audit (no `lake build`, no `cargo lean-rust extract/check`); proof
  status below is what the committed lockfile/manifests claim, cross-checked
  for internal consistency (counts agree: 41 models = 41 `proved` = 41 expected
  obligations; 134 `#print axioms` = 134 manifest theorems).
- Untracked files present in the worktree (`scripts/audit_inventory.py`,
  `scripts/audit_gen_inventory.py`, other `docs/audit/` files) are audit-process
  artefacts of parallel batches, not part of HEAD; excluded from findings.

Grep evidence for the Lean tree (`crates/teloxide-core/lean` + `verification`):

```text
$ grep -rn -w 'sorry|admit' --include='*.lean' .        # sorry: 0 hits; admit: only the
                                                        # function name Teloxide.DurableObjectCas.admit
$ grep -rn '^axiom ' crates/teloxide-core/lean           # 2 hits, both generated External.lean
crates/teloxide-core/lean/External.lean:29:axiom core.result.Result.ok
crates/teloxide-core/lean/External.lean:37:axiom core.slice.Slice.binary_search_by_key
$ grep -c 'status = "proved"' verification/utf16/lean-rust.lock   # 41 (of 41 obligations)
$ grep -c '#print axioms' crates/teloxide-core/lean/Proofs/AxiomAudit.lean  # 134
$ grep -c '^\[\[theorem\]\]' verification/utf16/expected-lean-axioms.toml    # 134
```

`sorry` occurs only as a *mutation string* inside the negative-gate script
(`scripts/check_utf16_formal_gate.sh:347,766`), never in committed Lean sources.

## Lean coverage map

### Architecture (what is actually linked to what)

- `verification/utf16/lean` is a symlink to `crates/teloxide-core/lean`;
  `verification/utf16/src/*.rs` (27 files) are git symlinks to production
  modules (mode `120000`), enumerated in `scripts/check_utf16_source_link.py:11`
  (`EXPECTED_LINKS`, 27 entries) and re-verified in CI. Only `src/lib.rs` (the
  `#[lean_rust::model]` wrappers + inline spec blocks) is verification-local.
- Extraction is genuinely source-linked: Aeneas/Charon (`lean-rust 0.5.0`,
  `charon 0.1.313`, Aeneas rev pinned in `crates/teloxide-core/lean/lakefile.toml:6-9`,
  Lean `v4.35.0`) translates the symlinked production helpers; per-item SHA-256
  hashes live in `verification/utf16/lean-rust.lock`, so any production edit
  without re-extraction fails the "source changed since extract" check.
- Three layers per domain: (1) independent `Spec/*.lean` (16 files) or an
  inline spec block in `verification/utf16/src/lib.rs`; (2) extracted Rust
  model (`LeanRustGen/Model/.../Funs.lean`, generated, never hand-edited —
  CI enforces a clean tree after re-extraction); (3) `Proofs/*.lean`
  (26 proof modules + `AxiomAudit.lean`) proving `model_*.proof.refines`
  obligations plus pure-spec theorems.
- Kernel axioms: every audited theorem's dependency set is pinned in
  `verification/utf16/expected-lean-axioms.toml` (134 public theorems, 25
  transitively-audited private helpers) and re-queried with `#print axioms`
  (`Proofs/AxiomAudit.lean`). Allowed set is exactly the standard Lean axioms
  `{Classical.choice, Quot.sound, propext}` (large majority) or subsets
  (13 obligations theorems have `axioms = []`). No `sorryAx`, no custom axioms
  in any audited dependency. The two generated `External.lean` axioms above
  are declared in the manifest but occur in **no** audited theorem's kernel
  dependency set (asserted by `scripts/check_utf16_lean_axioms.py`).
- An executable oracle (`verification/utf16/oracle/Utf16Oracle.lean`, Std-only,
  imports only `Spec.Utf16`) is differentially tested against production Rust
  via the ignored test `crates/teloxide-core/tests/utf16_lean_differential.rs:801`.
  Note its independence is from the Rust *implementation*, not from the spec:
  oracle and proof share `Spec.Utf16`, so this validates Rust↔spec, not spec↔Telegram.

Status legend: **PROVED** = refinement obligation `status="proved"` in
`lean-rust.lock` + audited axioms. **SPEC** = theorems about the Lean spec
itself (no separate Rust link beyond the model). Boundary = what the proof
explicitly does *not* cover.

### Coverage table (production module → spec/proof → status)

| Production Rust module (symlinked) | Lean spec | Proof(s) / obligations | Status & refinement boundary |
|---|---|---|---|
| `teloxide-core/src/types/utf16_offset.rs` | `Spec/Utf16.lean` (declarative prefix model) + `Spec/AeneasLookup.lean` (`byteOffset`, `strictlyIncreasing`) | `Proofs/Utf16.lean` — `model_byte_offset_in`, `model_byte_range_in` (2) + spec theorems (monotonicity, uniqueness, `CheckedRange_ok_iff`, boundaries sorted) | **PROVED under precondition** `strictlyIncreasing` (resp. `…Range`) + `RepresentsTextBoundaries`. **UNVERIFIED:** construction of the table from `str::chars`/`len_utf8`/`len_utf16` (`Spec/AeneasLookup.lean:5-11`). Oracle+differential+exhaustive scalar test cover construction empirically |
| `teloxide-core/src/types/wire_policy.rs` | `Spec/NedoBotUnblock.lean` (`actorShapeCode`, `actorWireKeyCode`) | `Proofs/Utf16.lean:367,377` (2) + 5 spec theorems | **PROVED** pure selection. Serde (de)serialisation outside (`Spec/NedoBotUnblock.lean` header) |
| `teloxide-core/src/types/message_policy.rs` | `Spec/MessagePolicy.lean` (580 lines) | `Proofs/MessagePolicy.lean` + `Proofs/UpdatePolicy.lean` (`discriminator_slot`) — 5 obligations: classify, field-owned, input-content-shape, JSON-number reconstruction, discriminator slot | **PROVED** integer-code policy. String→code mapping and Serde payload parsing outside (spec header) |
| `teloxide-core/src/types/update_policy.rs` | `Spec/UpdatePolicy.lean` | `Proofs/UpdatePolicy.lean` — 5 obligations (update-id state machine, stored-update action, quarantine match) | **PROVED** pure transitions. Serde/JSON representation outside. Enum↔`u8` encoding lives in `lib.rs` wrappers (extracted, but the code assignment itself is by construction, not independently proved) |
| `teloxide-core/src/types/ephemeral_address_policy.rs` | `Spec/EphemeralAddress.lean` | `Proofs/EphemeralAddress.lean` (1) | **PROVED** addressing classification only; request validity/sending outside (spec header) |
| `teloxide-core/src/types/message_link_policy.rs` | inline spec block in `lib.rs` (`ordinary`) | `Proofs/MessageLink.lean` (1) | **PROVED** marker+positive-id predicate; link URL construction outside |
| `teloxide-core/src/types/inaccessible_message_policy.rs` | inline (`timestamp = 0`) | `Proofs/InaccessibleMessage.lean` (1) | **PROVED** `date==0` predicate only |
| `teloxide-core/src/types/chat_permissions_inheritance.rs` | inline (`effective`/`Option.getD`) | `Proofs/ChatPermissions.lean` (1) | **PROVED** inheritance defaults |
| `teloxide-core/src/types/percentage/percentage_policy.rs` | inline (`0..=100`) | `Proofs/Percentage.lean` (1) | **PROVED** range check |
| `teloxide-core/src/adaptors/parse_mode_policy.rs` | inline (`should_apply_default`) | `Proofs/ParseModePolicy.lean` (1) | **PROVED** trivial boolean policy |
| `teloxide-core/src/adaptors/cache_me/policy.rs` | `Spec/CacheInvalidation.lean` | `Proofs/CacheInvalidation.lean` (2: `invalidates` **requires** `validDisposition`, `drop_disposition`) | **PROVED** truth table. Async adaptor/generation counter outside |
| `teloxide-core/src/serde_multipart/multipart_policy.rs` | inline (`empty_object_bytes = "{}"`) | `Proofs/MultipartPolicy.lean` (1) | **PROVED** constant only; multipart encoding outside |
| `teloxide/src/dispatching/dialogue/get_or_default.rs` | `Spec/GetOrDefault.lean` (canonical, generic α) + delegating `u64` wrapper in `lib.rs` | `Proofs/GetOrDefault.lean` — `model_fresh_policy_u64` (1) | **PROVED at `u64` instance only.** Generic-`D` persistence, well-behaved `Clone`, laziness/single-construction explicitly outside (`Spec/GetOrDefault.lean` header, `lib.rs` comment) |
| `teloxide/src/update_listeners/polling/subscription.rs` | `Spec/PollingSubscription.lean` | `Proofs/PollingSubscription.lean` (2: after-response, after-drop-attempt) + 8 spec theorems | **PROVED** local pending-state machine. Remote Telegram state, HTTP, async scheduling outside (spec header) |
| `teloxide/src/dispatching/workers_owner.rs` | `Spec/DispatcherWorker.lean` | `Proofs/DispatcherWorker.lean` (1) + 5 spec theorems | **PROVED** slot/abort-grant hand-off. Tokio scheduler and abort effect outside |
| `teloxide/src/utils/command/help_username.rs` | inline (`replace := from_me`) | `Proofs/HelpUsername.lean` (1) | **PROVED** trivial replacement |
| `teloxide/src/sugar/bot/star_transactions/offset.rs` | inline (`advance`, checked `u32` add) | `Proofs/StarOffset.lean` (1) | **PROVED** overflow behaviour |
| `teloxide-storage/src/cloudflare_sqlite_cas_policy.rs` | `Spec/DurableObjectCas.lean` (`admit` + SQL row model) | `Proofs/DurableObjectCas.lean` (1 admission refinement) + 6 spec theorems (`conditional_write_*`, `delete_recreate_*`) | **PROVED** admission predicate. SQL atomicity, unique-row, lossless `i64`-as-text, DO semantics are **ASSUMED** in spec header, exercised by workerd conformance — not proved. (`admit` here is a function name, not the tactic) |
| `teloxide-storage/src/inmem_lease_policy.rs` | inline (`admits := !(wasm ∧ unknown_os)`) | `Proofs/InMemLeaseAdmission.lean` (1) | **PROVED** cfg-boolean matrix only; lease expiry/concurrency outside |
| `teloxide-storage/src/sqlite_path_policy.rs` | inline (`classify`) | `Proofs/SqlitePath.lean` (1) | **PROVED** path classification; actual SQLite open semantics outside |
| `teloxide-renderer/src/render/tag_order.rs` | `Spec/RendererTagOrder.lean` | `Proofs/RendererTagOrder.lean` — obligation `model_renderer_shared_edge_precedes` (1) + spec theorems `outer_opens_first` etc. | **PROVED** ordering predicate; full renderer outside |
| `teloxide-renderer/src/render/literal_policy.rs` | `Spec/RendererLiteral.lean` (roundtrip theorems) + inline scalar classifiers | `Proofs/RendererLiteralPolicy.lean` (2 obligations) + spec roundtrip/non-ASCII theorems | **PROVED** per-scalar escape classification and abstract roundtrip over `List Char`. Full HTML/MarkdownV2 parsing outside; UTF-8 decoding of the scalar stream is a stated boundary. Also cross-checked by generated TSV fixture test `crates/teloxide/tests/renderer_literal_lean_oracle.rs` |
| `teloxide-renderer/src/render/markdown/pre_fence.rs` | inline (`close_token`) | `Proofs/MarkdownPreFence.lean` (1) | **PROVED** 3-byte constant equality — near-zero semantic content |
| `teloxide-renderer/src/render/markdown/custom_emoji_policy.rs` | inline (`open_token`) | `Proofs/CustomEmoji.lean` (1) | **PROVED** 2-byte constant equality — near-zero semantic content |
| `teloxide-renderer/src/markdown/link_destination_policy.rs` | `Spec/MarkdownLink.lean` (definition only, no theorems) | `Proofs/MarkdownLink.lean` (1) | **PROVED** escape-byte set `{')', '\\', '`'}` |
| `teloxide-renderer/src/markdown/separator_policy.rs` | `Spec/MarkdownSeparator.lean` | `Proofs/MarkdownSeparator.lean` (2 + loop spec) | **PROVED** delimiter-need predicates; parsing outside (spec header) |
| `teloxide-macros/src/command_name.rs` | inline (`registration_name := nm`) | `Proofs/CommandName.lean` (1) | **PROVED** trivial identity; parser-prefix behaviour outside |

Totals: 27 symlinked production files, 41 `#[lean_rust::model]` wrappers,
41 obligations all `proved`, 134 audited public theorems (spec + refinement),
13 domains whose spec is an inline block in `verification/utf16/src/lib.rs`
rather than a `Spec/*.lean` file.

### What is *not* proved (by design, stated in-tree)

Serde/JSON/CBOR visitors and payload parsing; `str::chars` boundary-table
construction; HTTP transport, multipart encoding, async/Tokio scheduling,
storage backends' atomicity, and all effectful adapters. `docs/testing.md`
"Proof and evidence boundary" states this correctly in structure (but with
stale counts, see B9-D09).

## CI analysis

All 10 workflows set `permissions: contents: read`, pin actions by full SHA,
and (19/19 checkouts) `persist-credentials: false`. **No workflow references
`secrets.*`, and none uses `pull_request_target`** — untrusted PR code never
receives a token beyond the read-only GITHUB_TOKEN. Residual trust surface:
every workflow *file* is PR-controlled (standard GitHub model; a PR can weaken
its own checks — mitigated only by maintainer review + branch protection,
which is not visible in-repo).

| Workflow | Triggers | Gates / jobs | Formal? | Blocking? |
|---|---|---|---|---|
| `ci.yml` | push+PR (`master`,`next`), `merge_group`, dispatch | `fmt` (fmt check, Bot-API audits, clippy `--features "full nightly"` under `-Dwarnings` RUSTFLAGS, rustdoc), `test` matrix stable/beta/nightly-2026-04-01/MSRV-1.94 × `--features full[/nightly]` with Postgres service + 3 Redis ports, `check-examples` (examples, no-default check, storage feature-graph script, 3 downstream fixtures); aggregate `ci-pass` | No | `ci-pass` needs only fmt+test+check-examples (`ci.yml:49-52`) |
| `utf16-verification.yml` | PR (`master`,`next`), push `next`, weekly schedule, dispatch | Pinned Nix flake (rev `f916ea9…`) + `lean-rust 0.5.0` + nightly-2025-06-12; extract→check→normalize→obligations→source-link→`LEAN_RUST_REQUIRE=proved` build→axiom audit; clean-tree assertion; oracle build + differential test (ignored, 1 seed); package preflight; gate-restore test; negative-gate script; exhaustive scalar + 3-seed deep differential **schedule/dispatch only** | **Yes — the formal gate** | Separate job, NOT in `ci-pass` needs |
| `deep-testing.yml` | PR (`master`,`next`), push `next`, weekly, dispatch | nextest property/integration; cargo-hack `--each-feature` (teloxide-core only, check-only); llvm-cov artifact (no threshold); 3× cargo-mutants jobs **skipped on PRs to `next`** (`deep-testing.yml:88,127,160`); cargo-fuzz 5 targets, 20–60 s budgets | No | Mutants/coverage effectively advisory on `next` |
| `async-audit.yml` | PR+push (`master`,`next`), dispatch | Script inventory + clippy async lints as `-W` (warnings, not `-D`) | No | Advisory by construction (`async-audit.yml:37`) |
| `entity-tdlib-oracle.yml` | PR+push, **path-filtered** | Builds pinned TDLib (rev+sha256 verified) and telegram-bot-api probe; differential renderer/entity tests; NetSim loopback sidecar | No | Path-filtered (see B9-D03) |
| `experimental-cloudflare-tokio.yml` | PR to `next` only, **path-filtered** (`:5-6`) | Native Tokio run; `wasm32-unknown-unknown` checks for storage/auth + Node execution; Emscripten→workerd runtime, SQLite DO, durable-storage probes; artifacts `if-no-files-found: error` | No (runtime evidence for assumed DO/SQL model) | Not on `master` PRs / pushes / schedule |
| `statistics-ci.yml` | PR+push, path-filtered to the crate | 7-leg feature matrix (minimal/sentiment/engagement/render/reputation/default/all) on nightly-2026-04-01, fmt+test+clippy `-D warnings`; unpinned `pip install numpy scikit-learn` | No | Path-filtered |
| `downstream-compat.yml` | PR, dispatch, weekly | Compiles `teloxide-ui` (matrix of 1) against this checkout | No | `continue-on-error: true` — explicitly advisory (`:22`) |
| `release-package-preflight.yml` | PR to `master` only (path-filtered), dispatch | Hard-coded version greps for 4 crates + `cargo package --list` | No | Release path only; omits auth/moderation/renderer/statistics packages |
| `mutation-gamma.yml` | dispatch; PR to `next` **only when the workflow file itself changes** | cargo-gamma pilot on `utf16_offset.rs` | No | Dead in normal PR flow (see B9-D03) |

Caching: `Swatinem/rust-cache` (SHA-pinned) everywhere; the formal workflow's
Lake cache is exemplary — exact-hash key over workflow+toolchain+manifest,
restore failure ⇒ delete + clean build, and **save only on green push to
`next`** (`utf16-verification.yml:219-223` comment+condition), so PR code
cannot seed the shared cache. No `secrets`-dependent cache paths found.

Formal-gate skip logic: for PRs, an `continue-on-error` identification step
(`utf16-verification.yml:38`) verifies the exact merge commit and both parents,
then skips all heavy steps **only** if the diff is exclusively `M`-mode edits
to `AGENTS.md` / `.github/copilot-instructions.md` (`:66,83`). Any doubt ⇒
full run. Sound, but see B9-D12.

### Tests inventory

- Integration files: 67 `*.rs` under `crates/*/tests` (teloxide-core ≈21 +
  support modules; teloxide 44 incl. submodules/fixtures) + root
  `tests/downstream/` 3 standalone fixture crates (get-or-default,
  botcommands-renamed, storage-v2-consumer), built in `ci.yml:check-examples`
  with **committed lockfiles** (MSRV-pinned) — good hermeticity.
- Unit tests live in `src/**`: grep counts of `#[test]`/`#[tokio::test]` —
  core 764 src (+128 integration), teloxide 209 src (+190 integration),
  storage 52, auth 48, renderer 45, statistics 36, moderation 23, macros 8.
  No `tests/` dir for auth/moderation/renderer/statistics/macros/storage.
- Property tests: 8 `proptest!` blocks — `message_entity.rs` (×2, deep profile
  10 000 cases under `TELOXIDE_DEEP_TESTING`, else 2 048), `update.rs`,
  `serde_multipart`, `bot_api_10_5_properties`, `message_links`,
  `nedobot_unblock`, and standalone `fuzz/entity-proptest` (grammar + TDLib/
  TBA/NetSim oracles, own lockfile, not in the main workspace).
- Fuzz: 5 libFuzzer targets (`updates`, `bot_info_and_rich`,
  `message_entity_utf16`, `telegram_context`, `renderer_blockquote`
  [feature-gated]) with tracked corpus (284 files; 274 for entity-UTF16) +
  43 seed files. CI budgets are 20–60 s per target per run
  (`deep-testing.yml:209-232`); the weekly schedule re-runs the *same* budgets
  — no long campaign distinct from PR runs. Corpus is copied to `target/`
  before fuzzing so tracked seeds aren't mutated.
- Benches: 3 `harness=false` benches (core `utf16_entity_parse` +
  `utf16_entity_allocations` custom paired samplers; storage `v2_ops`
  Criterion). No bench job in CI. `benchmarks/utf16-entity-parse/2026-11-29-ab-final/`
  is a one-off snapshot whose `metadata.txt` records `worktree_dirty=true`
  and a non-HEAD commit — historical evidence only.
- Ignored tests (8 explicit): 2 scheduler stress tests, exhaustive Unicode
  scalar space (schedule/dispatch only), Lean-oracle differential (requires
  `TELOXIDE_UTF16_LEAN_ORACLE`), `handler_description` (needs `macros`
  feature), `command_split_missing` corpus printer, 2 entity micro-benchmarks.
  Plus 12 service tests silently `#[ignore]`d unless `CI_REDIS`/`CI_POSTGRES`
  cfg is set (only `ci.yml` sets them via RUSTFLAGS).
- Network/keys: **no live-Telegram tests in CI and no secret usage anywhere**
  (grep `secrets\.` over workflows: 0 hits). Tests use loopback
  `TcpListener::bind("127.0.0.1:0")` fake APIs; the only external-service
  tests are Postgres (hard-coded `rewrite_it_in_rust` password, port 5432)
  and Redis (ports 7777–7779) in the `ci.yml` test job. `TELOXIDE_TOKEN` is
  read only by examples/library constructors, never by CI. TDLib/NetSim jobs
  download pinned external sources at build time (rev-pinned; TDLib tarball
  sha256-checked).

## Feature/target matrix

Workspace root: virtual manifest, `members = ["crates/*"]`, MSRV 1.94
(`Cargo.toml`). "CI-tested" below = where a workflow actually compiles/runs
that combination (feature *existence* alone is not coverage).

| Crate | Features (`[features]`) | cfg/target evidence in code | CI coverage |
|---|---|---|---|
| `teloxide` 0.21.0-rc.2 | `default`=`native-tls,ctrlc_handler,core/default`; `full` (webhooks, axum, sqlite-nativetls, redis, postgres-nativetls, cbor/bincode, macros, ctrlc, core/full, **both** `native-tls`+`rustls`, tracing, drafter, rich-text); `workers`, `cloudflare-sqlite-storage` → storage; `sqlx` legacy alias; per-driver `sqlite/postgres-storage-{nativetls,rustls}`, `redis-storage`, `turso-storage`, `atomic-dialogue-storage`, `cbor/bincode-serializer`; opts: `outbound` (empty compat), `typed-reply-filter`, `drafter`, `star-transaction-stream`, `update-queue-limit`, `rich-text`/`time-rendering`, `webhooks{,-axum}`, `macros`, `command-cleanup`, `ctrlc_handler`, `tracing`, `nightly`, `throttle`, `cache-me`, `trace-adaptor`, `erased` (28 names) | `[target.'cfg(target_os="emscripten")'.dependencies]` in `Cargo.toml`; `cfg(all(target_os="emscripten", feature="workers"))` in `dispatching/dispatcher.rs:989+` | Workspace matrix tests `default`+`full` (+`nightly`) on 4 toolchains; `full,update-queue-limit` stable-only clippy+test; `typed-reply-filter` stable; `atomic-dialogue-storage` stable; `star-transaction-stream`+`command-cleanup` MSRV-only; storage-driver *isolation* asserted by `tools/check-storage-feature-graph.sh` (cargo-tree only, no compile/run of rustls variants); `workers`/`cloudflare-sqlite-storage` only in experimental workerd job; `sqlx`,`turso-storage`,`vecrem`-style legacy single-feature legs: graph-check only |
| `teloxide-core` 0.17.0-rc.3 | `default`=`native-tls`; `workers`=`tokio/rt`; `rustls`, `rustls-native-roots` (alias), `native-tls`; `nightly`; `throttle`, `vecrem` (legacy), `trace_adaptor`, `erased`, `cache_me`; `full`=`throttle,trace_adaptor,erased,cache_me` | `cfg(all(target_os="emscripten",feature="workers"))` selects net/download/multipart variants (`net.rs:57`, `net/download.rs:23`, `types/input_file.rs`); `cfg(all(target_arch="wasm32",target_os="unknown"))` in multipart/input_file | `cargo hack --each-feature --exclude-features nightly --no-dev-deps` (**check-only**) in deep-testing; `full`/`full nightly` test matrix; formal extraction compiles core helpers only. `workers` code path only via experimental Emscripten job |
| `teloxide-storage` 0.1.0 | `default`=`[]`; `cloudflare-sqlite-storage`=`dep:worker`; `sqlx` (legacy dual-driver); `sqlite/postgres-storage-{nativetls,rustls}` (weak `sqlx?/` forwards); `redis-storage`; `dialogue`, `atomic-dialogue-storage`; `turso-storage`; `cbor/bincode-serializer`; `full` | `[target.'cfg(target_os="emscripten")']` dep `worker`; `cfg(all(feature="cloudflare-sqlite-storage",target_os="emscripten"))` gates module (`lib.rs:14-19`); inmem-lease admission uses `cfg!(target_family="wasm"),cfg!(target_os="unknown")` (`v2.rs:605`) | Stable-only V2 conformance leg (`--no-default-features --features full,turso-storage`); `wasm32-unknown-unknown` + Emscripten checks in experimental job (incl. native-backend exclusion grep on dep graph); legacy drivers exercised via teloxide tests with CI services |
| `teloxide-auth` 0.1.0 | `default`=`[]`; `storage`; `wasm-js`=`dep:getrandom` (only under `cfg(all(wasm32,unknown))`); `oidc`=`dep:rsa`; `axum-adapter`; `rmcp-adapter` | target-gated `getrandom` dep in `Cargo.toml` | **No dedicated workflow/matrix.** Exercised: experimental wasm32 check `--features storage,wasm-js` + plain-WASM Node fixture; OAuth flow in `tests/downstream/storage-v2-consumer` fixture. `oidc`/`axum-adapter`/`rmcp-adapter` have unit tests (48 in-src) but no CI leg enables those features explicitly |
| `teloxide-statistics` 0.2.0 | `default`=`render`; `sentiment`, `engagement`, `render`, `reputation`, `storage` | — | Dedicated 7-leg matrix (`statistics-ci.yml`), nightly-2026-04-01 only, path-filtered; Python reputation tests with unpinned pip deps |
| `teloxide-renderer` 0.1.0 | *(none)* | — | Only via teloxide tests (in-src 45 tests) + tdlib oracle (path-filtered, renderer not in its path list) |
| `teloxide-moderation` 0.1.0 | *(none)* | — | Only via workspace test run (23 in-src tests); no workflow mentions the crate |
| `teloxide-macros` 0.11.2-rc.1 | *(none, proc-macro)* | host target implicit | Via teloxide `macros` feature in `full`; `command_name` helper formally verified |

Target summary: native Linux x86_64 is the only target in `ci.yml`/`deep-testing.yml`
(all runners `ubuntu-*`). `wasm32-unknown-unknown`: storage+auth only, experimental
job, Node-executed. `wasm32-unknown-emscripten` + workerd: teloxide/core `workers`
path + storage Durable Objects, experimental job (PR→`next`, path-filtered) only.
No `wasm32-wasip*`, Windows, or macOS target anywhere in workflows (grep:
`runs-on` only `ubuntu-latest|ubuntu-24.04|ubuntu-slim`).

## Defects

Severity: **High** = can merge incorrect/unproved code while green; **Medium** =
real coverage/reproducibility gap; **Low** = hygiene/doc drift.

### B9-D01 — High — Formal gate proves existing obligations, not proof completeness
- Evidence: `docs/development/verification.md:47` admits the commands "do not
  cover future domains"; `.github/workflows/utf16-verification.yml` only
  re-runs extraction/check against the committed `lean-rust.lock` manifest. A
  production semantic change in an unmodelled area (or a new invariant with no
  obligation added) passes the formal gate unchanged, while root `AGENTS.md`
  requires Lean evidence for *every* agent production change. The gate detects
  *drift of modelled* helpers (hash-locked), never *absence* of a model.
- Recommendation: keep the gate, but close the completeness gap procedurally
  in CI terms that are mechanically checkable: e.g. require an explicit
  proof-impact declaration file/PR label reviewed against the changed paths,
  and/or a manifest check that production files changed vs. base intersect the
  27 symlinked files or carry a recorded "no new invariant" disposition.
  Until then, do not describe this workflow as enforcing the AGENTS.md rule.

### B9-D02 — Medium — `ci-pass` aggregate excludes the formal gate and most deep jobs
- Evidence: `.github/workflows/ci.yml:49-52` — `ci-pass` needs only
  `fmt`, `test`, `check-examples`. `utf16-verification`, `deep-testing`,
  `async-audit`, `entity-tdlib-oracle`, `statistics-ci`,
  `experimental-cloudflare-tokio`, `release-package-preflight` are separate
  checks. If branch protection requires only "CI succeeded", a formal failure
  does not block merge.
- Recommendation: document the required-check set in-repo and/or fold the
  formal job into the aggregate `needs`. (Branch-protection settings are not
  visible from the repo — see Open questions.)

### B9-D03 — Medium — Path filters silently skip relevant jobs
- Evidence: `entity-tdlib-oracle.yml` path list omits `crates/teloxide-renderer/**`
  (the renderer it differentially tests) and most of `crates/teloxide/**`;
  `experimental-cloudflare-tokio.yml:5-6` runs only on PRs to `next` with a
  hand-maintained path list (no push/schedule/`master`); `statistics-ci.yml`
  paths omit `teloxide-storage` changes its `storage` feature builds against;
  `mutation-gamma.yml` triggers on PRs only when its own workflow file changes.
- Recommendation: widen path lists to the crates actually compiled/tested by
  each job (or drop filters for PRs — budgets are modest except mutants), and
  add a schedule/push leg for the Cloudflare job.

### B9-D04 — Medium — Floating tool/toolchain versions undermine reproducibility
- Evidence: `cargo install --locked` **without `--version`** for nextest,
  cargo-hack, llvm-cov, cargo-mutants, cargo-fuzz (`deep-testing.yml:37-38,71,109,146,181,207`);
  `toolchain: nightly` (floating) for fuzz (`:203`); floating `stable` in
  mutation-gamma/async/downstream legs; `image: postgres` untagged (latest)
  (`ci.yml:133`); unpinned `apt-get install redis-server/postgresql-client`
  (`ci.yml:214,220`); unpinned `pip install numpy scikit-learn`
  (`statistics-ci.yml`). Four different nightlies in play (2025-06-12,
  2026-04-01, floating, plus Nix-flake rustc) and a `beta-2026-12-05` leg.
- Recommendation: pin `--version` for every `cargo install`, pin the Postgres
  image digest/tag, and consolidate nightly pins (keep the documented
  rustfmt-byte-reproducibility pin where genuinely required).

### B9-D05 — Medium — Only Linux is ever tested; WASM support rests on one experimental job
- Evidence: every `runs-on` is `ubuntu-*`; no Windows/macOS/wasip1 leg exists.
  The sole `wasm32-unknown-unknown`/`emscripten`/workerd coverage is
  `experimental-cloudflare-tokio.yml` (PR→`next`, path-filtered, beta toolchain).
- Recommendation: state supported targets explicitly in docs, and either
  promote a minimal wasm32/emscripten *check* into `ci.yml` or record the
  experimental job's non-blocking status as an accepted risk.

### B9-D06 — Medium — Mutation/coverage/fuzz depth is advisory on the integration branch
- Evidence: all three cargo-mutants jobs skip PRs to `next`
  (`deep-testing.yml:88,127,160` — the default integration target per AGENTS.md);
  coverage uploads an artifact with no threshold; fuzz budgets are 20–60 s
  (`deep-testing.yml:209-232`) and the weekly schedule repeats the same
  budgets instead of a longer campaign.
- Recommendation: run at least the offset-helpers mutant job (already
  separately budgeted) on `next` PRs touching the mutated files, and add a
  distinct long-budget scheduled fuzz config if nightly findings are wanted.

### B9-D07 — Low — MSRV "downgrade deps" step is a no-op
- Evidence: `.github/workflows/ci.yml:202-205` — step body is literally
  `exit 0` under a comment describing per-crate `cargo update --precise`
  downgrades that never happen. The MSRV leg therefore tests 1.94 against
  newest-semver locked deps (by design for other legs), risking spurious
  MSRV failures or masking.
- Recommendation: implement the downgrades or delete the step and correct the comment.

### B9-D08 — Medium — Axiom-audit module list is hard-coded; negative gate mutates only 5 files
- Evidence: `crates/teloxide-core/lean/Proofs/AxiomAudit.lean:31-45` —
  `utf16AuditSourceModules` is a hand-written array; a future `Spec/`/`Proofs/`
  module not added there (and not imported by the audit/manifest path) would
  escape the untagged-theorem environment scan, and `lake build Proofs`
  alone doesn't query its axioms. Separately,
  `scripts/check_utf16_formal_gate.sh` (the otherwise excellent negative
  suite: sorry/untagged/missing/transitive-axiom/stale-link/termination
  scenarios with byte-exact restore) mutates only `utf16_offset.rs`,
  `message_policy.rs`, `update_policy.rs`, `get_or_default.rs`,
  `cache_policy.rs` + 3 spec files — the other 22 production helpers rely
  solely on generic hash-staleness, with no semantic-drift scenario.
- Recommendation: derive the audited module set from the on-disk
  `Spec/`+`Proofs/` files (fail if lists diverge), and extend semantic-drift
  scenarios to at least one helper per crate (storage/renderer/macros).

### B9-D09 — Low — Operational testing doc has stale verification counts
- Evidence: `docs/testing.md:171` claims "six reviewed refinements";
  `:286-291` claims 58 audited public theorems / 34 UTF-16 subset / "all six
  Aeneas refinement theorem dependencies". Actuals: 41 obligations, 134
  audited theorems. (File is outside B9's declared scope but is the guide
  `docs/development/verification.md:21` points to.)
- Recommendation: regenerate those numbers from `lean-rust.lock` /
  `expected-lean-axioms.toml` and add a CI grep-check, or replace with
  pointers to the manifests.

### B9-D10 — Low — `just ci` overclaims; several scripts have no CI caller
- Evidence: `Justfile:23` comment "Run all checks we do in CI" but recipes
  (`:10-20`) are only fmt+clippy, test, docs (via `.cargo/config.toml` alias) —
  no `--locked`, no examples/feature-graph/downstream fixtures, no formal gate,
  no doc-test distinction. Scripts with no workflow caller:
  `scripts/benchmark_utf16_lookup.rs` (0 references; the benchmark runner uses
  Cargo benches instead), `scripts/modular-baseline.py` and
  `scripts/check-mentioned-user-schema.py` (+ its test) are manual one-off
  audit harnesses documented only in prose docs; `generate_utf16_*.py` are
  manual generators. None are broken, but "dead in CI" ≠ "dead" is undocumented.
- Recommendation: fix the Justfile comment (or add the missing legs), and mark
  manual-only scripts with a header line stating their invocation context.

### B9-D11 — Low — Service tests silently ignore locally; fixed ports/DB names
- Evidence: `#[cfg_attr(not(CI_POSTGRES), ignore)]` /
  `CI_REDIS` in `crates/teloxide/tests/{postgres,redis}.rs` and storage V2
  tests — a plain local `cargo test` reports success while skipping them;
  tests share fixed databases (`test_postgres_{json,bincode,cbor}`) and Redis
  ports 7777–7779, and Postgres setup needs a lock against catalog races
  (`crates/teloxide/tests/postgres.rs:25-31` comment).
- Recommendation: print a visible notice when service tests are compiled out,
  and prefer per-test ephemeral databases/ports in CI.

### B9-D12 — Low — Formal-gate skip for guidance-only PRs succeeds with no proof run
- Evidence: `utf16-verification.yml:66,83` — exact-merge-commit, parent-verified,
  `M`-mode-only edits to `AGENTS.md`/copilot instructions set `skip=true`;
  all subsequent steps (including clean-tree check excepted) are skipped and
  the job is green. The verification is well-guarded (any anomaly ⇒ full run),
  but `AGENTS.md` *is* the proof-policy input: a change weakening it would
  merge with a green "formal" check.
- Recommendation: acceptable if paired with mandatory maintainer review of
  guidance files; consider making such PRs run the cheap manifest/source-link
  checks anyway, or naming the check to reflect the skip in branch protection.

### B9-D13 — Low — Trivial constant-equality "proofs" inflate coverage counts
- Evidence: obligations for `pre_close` (3-byte token), `custom_emoji_open`
  (2-byte token), `empty_json_object` (`"{}"`) prove literal equality of
  constants (`Proofs/MarkdownPreFence.lean`, `Proofs/CustomEmoji.lean`,
  `Proofs/MultipartPolicy.lean` are each ~15 lines ending in `rfl`); 13 of 27
  domains use inline spec blocks in `lib.rs` rather than independent
  `Spec/*.lean` files.
- Recommendation: label constant-only obligations as such in the manifest/docs
  so "41 proved" is not read as 41 substantive behavioural proofs; prefer
  standalone spec files for new non-trivial domains.

## Open questions

1. Which checks are actually *required* in branch protection on
   `next`/`master`? (Determines whether B9-D02 is blocking in practice;
   not observable from the repo.)
2. Was `utf16-verification.yml` green at this exact HEAD in CI? This audit
   did not run the gate (NOT RUN); the committed lockfile claims 41/41 proved.
3. Is a long-budget fuzz campaign run anywhere outside CI (e.g. OSS-Fuzz or
   local)? No in-repo evidence found.
4. Are Windows/macOS/wasip1 intended supported targets, or is Linux-only +
   experimental wasm the deliberate support statement?
5. Why do `oidc`, `axum-adapter`, `rmcp-adapter` (teloxide-auth) have no CI
   feature leg — intentional reliance on in-src unit tests under default
   workspace features (which don't enable them)?
6. The Nix flake `github:conao3/lean-leanfran/f916ea9…` supplies the formal
   toolchain — has that third-party input been audited/vendored, given it is
   the root of trust for the formal gate?
7. Does `Swatinem/rust-cache` saving from PR runs pose a cache-poisoning path
   into base-branch restores under this repo's fork settings? (The Lake cache
   is explicitly guarded; the Rust cache relies on GitHub's scoping rules.)
