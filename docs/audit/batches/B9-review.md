# B9 review — adversarial re-verification of `B9-formal-ci-tests.md`

Scope: worktree `/home/chechulin/Projects/teloxide-audit-wt`. Actual worktree `HEAD`
is `2cca708f7e85743e595896cf512ab52a133feb05`; `git diff --stat
00e24f9368979b7c1a6fbe8ef62916ee4bb45b58 HEAD` touches only `docs/audit/**` and
`scripts/audit_gen_inventory.py` (16 files, insertions only), so every code/CI/Lean
fact below is verified at the audited commit `00e24f93` as well. Method: own
`grep`/`wc`/`ls`/`read` on the cited files (counts independently re-run);
no Lean gate and no CI run was executed. This file is the only file written.

## Verdict per defect

### B9-D01 — confirmed (High stands)

- The gate's own docs admit the limit: `docs/development/verification.md:47`
  ("Do not claim these commands cover future domains merely because they
  currently cover UTF-16, actor selection or message classification").
- Mechanically, the job only re-checks committed manifests against themselves:
  `.github/workflows/utf16-verification.yml:141-150` runs extract →
  `check_utf16_obligations.py` → `check_utf16_source_link.py` →
  `LEAN_RUST_REQUIRE=proved cargo build --locked` → `check_utf16_lean_axioms.py`.
- `scripts/check_utf16_obligations.py:45-55` compares the lock's model set to
  `verification/utf16/expected-obligations.toml`; `:103-104` requires
  `status == "proved"`; nowhere does any step diff changed production files
  against a base or require a new obligation. A semantic edit in a file outside
  the 27 symlinks therefore leaves every checked set byte-identical.
- The requirement it fails to enforce is real: `AGENTS.md:53-54` (Lean evidence
  for every agent production-code change; unmodelled semantic change is a
  blocker) and `docs/development/verification.md:53` ("No production change is
  merged without the required final formal evidence").
- Soundness of existing proofs is not impugned: per-item hashes in the lock make
  modelled-helper drift fail (see coverage spot-check). The gap is completeness
  only, exactly as B9 states. High is justified under B9's own definition
  (unproved code can merge while the formal check is green).

### B9-D02 — confirmed (Medium stands)

- `.github/workflows/ci.yml:44-52`: the `ci-pass` job ("CI succeeded") needs
  only `fmt`, `test`, `check-examples`.
- The formal gate is a different workflow file/job with no cross-workflow
  `needs` possible: `.github/workflows/utf16-verification.yml:3-10,23`.
  Same pattern for `deep-testing.yml:3-10`, `async-audit.yml:3-8`,
  `entity-tdlib-oracle.yml:3-26`, `statistics-ci.yml:9-23`,
  `experimental-cloudflare-tokio.yml:3-23`,
  `release-package-preflight.yml:3-12` — none is in any `needs` (the only
  `needs:` in `.github/workflows/*.yml` is `ci.yml:49`).
- B9's conditional framing is correct: whether this blocks merge depends on
  branch-protection required-check settings, which are not present in the repo
  (no settings file under `.github/`; directory contains only
  `copilot-instructions.md`, `dependabot.yml`, `ISSUE_TEMPLATE/`,
  `pull_request_template.md`, `review-ci-trigger`, `workflows/`).

### B9-D03 — confirmed (Medium stands)

- `entity-tdlib-oracle.yml:6-14` (PR paths) and `:17-25` (push paths) list only
  `fuzz/entity-proptest/**`, `crates/teloxide/src/utils/**`, two `Cargo.toml`s,
  `crates/teloxide-core/src/types/**`, root manifests — no
  `crates/teloxide-renderer/**`. Yet the job's step at `:83-86` is named
  "Compare Renderer output with the TDLib parser". The renderer is reached
  indirectly (`fuzz/entity-proptest/Cargo.toml`: `tdlib-oracle` feature enables
  `dep:teloxide`, and `crates/teloxide/Cargo.toml:129` depends on
  `teloxide-renderer`), so a renderer-only change skips its own differential.
- `experimental-cloudflare-tokio.yml:4-6`: PRs to `next` only, hand-listed
  paths at `:7-23`; no push/schedule/`master` trigger exists in the file.
- `statistics-ci.yml:12-16,19-23`: paths cover only
  `crates/teloxide-statistics/**`, while its `storage` feature builds against
  `teloxide-storage` (`crates/teloxide-statistics/Cargo.toml:19-21` feature,
  `:29` path dependency).
- `mutation-gamma.yml:5-8`: PR trigger paths contain only the workflow file
  itself.

### B9-D04 — corrected (core confirmed; one sub-claim refuted, one omission found)

- Confirmed: tool installs without `--version` — `deep-testing.yml:37-38`
  (nextest, cargo-hack), `:71` (llvm-cov), `:109,146,181` (cargo-mutants),
  `:207` (cargo-fuzz), all `--locked` only (tool version floats, its dep graph
  is locked). Floating `toolchain: nightly` at `deep-testing.yml:203`.
  `image: postgres` untagged at `ci.yml:133`; unpinned
  `apt-get install redis-server` at `ci.yml:214` and `postgresql-client` at
  `ci.yml:220`; `pip install numpy scikit-learn` at `statistics-ci.yml:52`.
- Refuted sub-claim: B9 lists "floating `stable` in mutation-gamma/async/
  downstream legs". `async-audit.yml:31` pins `nightly-2025-06-12` — there is
  no floating-stable leg in that workflow. (Mutation-gamma `stable` at
  `mutation-gamma.yml:29` and downstream `stable` at
  `downstream-compat.yml:33` are correct; gamma itself is version-pinned at
  `mutation-gamma.yml:32`.)
- Omission strengthening the defect: the main matrix also floats —
  `ci.yml:154` `toolchain: stable`, `:157` `toolchain: beta` (only the
  `nightly` leg is pinned, `:160`).
- Severity Medium stands on the remaining evidence.

### B9-D05 — corrected (facts confirmed; severity Medium → Low)

- Facts confirmed: every `runs-on` is `ubuntu-*` (`ci.yml:46,62,125,268`;
  `deep-testing.yml:21,53,89,128,161,195`; `utf16-verification.yml:24`;
  `entity-tdlib-oracle.yml:37,94`; all other workflows likewise — own grep over
  `.github/workflows/*.yml`). The only wasm coverage is
  `experimental-cloudflare-tokio.yml`: `wasm32-unknown-unknown` checks at
  `:56-59`, Emscripten check at `:98-99`, on `beta-2026-12-05` (`:34`),
  PR-to-`next` only (`:4-6`).
- Severity correction: no in-repo text promises Windows/macOS/wasip1 targets.
  The only Windows mentions found are environment-variable examples
  (`README.md:219-222`). Workers support is explicitly disclaimed:
  `README.md:52` calls it "experimental", `:60` states it "does not change
  native defaults or claim production Workers support". Absent a support
  promise, this is a documentation/clarity gap (Low), not a Medium coverage
  gap against a stated contract.

### B9-D06 — confirmed (Medium stands)

- Mutant jobs skip PRs to `next`: `deep-testing.yml:88,127,160`
  (`if: github.event_name != 'pull_request' || github.base_ref == 'master'`).
  They do run on master PRs and non-PR events, as B9 states.
- Coverage has no threshold: `deep-testing.yml:72-82` produces `lcov` and
  uploads it (`if-no-files-found: warn`); no fail-under/threshold step exists
  in the job.
- Fuzz budgets are `-max_total_time=20/60/60/40/30`
  (`deep-testing.yml:209,211,220,226,232`), and the weekly schedule trigger
  (`deep-testing.yml:9-10`) reaches the same unguarded steps — no distinct
  long-campaign configuration exists in the file.

### B9-D07 — confirmed (Low stands; rationale nuance)

- `.github/workflows/ci.yml:202-205` is verbatim: step "Downgrade deps for
  MSRV", `if: matrix.rust == 'msrv'`, body `exit 0`, under the comment block
  at `:190-201` describing `cargo update -p … --precise` downgrades that never
  run.
- Nuance B9 understates: the MSRV leg compiles/tests with `--locked`
  (`ci.yml:210,230,241,247`), so it tests MSRV 1.94 against the *committed
  lockfile set*, not against freshly resolved newest-semver dependencies.
  The no-op is real and the comment is misleading; the failure mode is
  "lockfile may contain releases MSRV cannot build, discovered without the
  intended downgrade path", which keeps this Low, not higher.

### B9-D08 — confirmed (Medium stands; no current unaudited theorem found)

- Hard-coded list: `crates/teloxide-core/lean/Proofs/AxiomAudit.lean:31-43`
  (`utf16AuditSourceModules`). Imports at `:2-29` cover all `Proofs/*` files,
  but the environment scan keys on the hand-written array (`:52`).
- The list already diverges from disk today, benignly:
  `Spec/EphemeralAddress.lean` and `Spec/MarkdownLink.lean` are absent from
  `:31-43`, and both contain zero `theorem` declarations (definition-only),
  while their `Proofs/EphemeralAddress` / `Proofs/MarkdownLink` modules are
  imported (`AxiomAudit.lean:5,9`) and listed. So no theorem currently escapes;
  a *future* tagged Spec theorem in an unlisted module, not transitively used
  by an audited refinement, would escape the scan at `:52-67`. The Python
  cross-check (`scripts/check_utf16_lean_axioms.py:56,126-147`) compares only
  what the scan emits against the manifest — it cannot see an unscanned module.
- Negative-gate breadth: `scripts/check_utf16_formal_gate.sh:12-21` backs up
  exactly 5 production files (`utf16_offset.rs`, `message_policy.rs`,
  `update_policy.rs`, `get_or_default.rs`, `cache_policy.rs`) + 3 spec files +
  `Proofs/Utf16.lean` + lock; semantic-drift scenarios exist only for
  get-or-default (`:672`) and cache-invalidation (`:734`) plus the UTF-16 core
  scenarios. No storage/renderer/macros helper has a semantic-drift scenario.

### B9-D09 — confirmed (Low stands)

- `docs/testing.md:171`: "Its six reviewed refinements cover…".
- `docs/testing.md:286-291`: "58 public UTF-16, actor-wire, and message-policy
  declarations plus 14 private helpers… 34 public theorems… all six Aeneas
  refinement theorem dependencies".
- Actuals by own grep: 41 `status = "proved"` in
  `verification/utf16/lean-rust.lock`; 134 `#print axioms` in
  `crates/teloxide-core/lean/Proofs/AxiomAudit.lean`; 134 `[[theorem]]` in
  `verification/utf16/expected-lean-axioms.toml`.

### B9-D10 — confirmed (Low stands)

- `Justfile:22` comment: "Run all checks we do in CI (lint + test + docs)";
  recipes at `:10-20` are fmt `--check` + clippy (`:11-12`), plain
  `cargo test --features "full nightly"` (`:16`, no `--locked`), and
  `cargo docs` (`:20`, the `.cargo/config.toml` alias). No examples,
  feature-graph script, downstream fixtures, formal gate, or doc-test leg.
- `scripts/benchmark_utf16_lookup.rs`: zero references in the repo outside
  batch B9 itself (own grep, excluding `.git` and the B9 report). No workflow
  calls it.
- `scripts/modular-baseline.py` (`docs/development/modular-decomposition.md:7,113,213`)
  and `scripts/check-mentioned-user-schema.py`
  (`docs/development/closed-state-review.md:23,31`) are documented only in
  prose; no `.github/workflows/*.yml` invokes either (own grep).

### B9-D11 — confirmed (Low stands)

- `#[cfg_attr(not(CI_POSTGRES), ignore)]` at `crates/teloxide/tests/postgres.rs:32,40,54,122`;
  `CI_REDIS` at `crates/teloxide/tests/redis.rs:15,27,39,52`;
  `crates/teloxide-storage/src/postgres_v2.rs:794,815`;
  `crates/teloxide-storage/src/redis_storage.rs:188`;
  `crates/teloxide-storage/src/redis_v2.rs:419` — 12 sites total, matching B9.
  Only `ci.yml:19` sets the cfgs (`RUSTFLAGS`).
- Fixed databases `test_postgres_json/bincode/cbor`
  (`crates/teloxide/tests/postgres.rs:17,43,57`; created in `ci.yml:223-225`)
  and Redis ports 7777–7779 (`redis.rs:18,30,42,57`; started in `ci.yml:215-217`).
- Catalog-race lock: `crates/teloxide/tests/postgres.rs:25` (`JSON_OPEN_LOCK`).

### B9-D12 — confirmed (Low stands)

- Guard quality confirmed: `utf16-verification.yml:55-60` requires 40-hex
  SHAs, `refs/pull/N/merge` ref, `HEAD == GITHUB_SHA`, parents exactly
  `[base, head]`; `:66` allowed set is exactly `{AGENTS.md,
  .github/copilot-instructions.md}`; `:74-77` requires mode `100644 100644`
  with `M` only; `:80-83` sets `skip=true`.
- Effect confirmed: every heavy step is gated on
  `steps.formal-inputs.outputs.skip != 'true'` (e.g. `:88,100,111,117,128-129,160,168`),
  while the final clean-tree step `:213-214` has no `if:` and still runs.
  The identification step itself is `continue-on-error: true` (`:38`); on
  error its outputs are empty, so downstream steps run (fail-safe direction).
- The residual point stands: `AGENTS.md` is the proof-policy input
  (`AGENTS.md:53-54`), and a guidance-only PR merges with the "formal"
  check green without any proof run.

### B9-D13 — confirmed (Low stands)

- `crates/teloxide-core/lean/Proofs/MarkdownPreFence.lean` (14 lines),
  `theorem model_pre_close…` at `:9`, proof ends `rfl` at `:12`.
- `crates/teloxide-core/lean/Proofs/CustomEmoji.lean` (16 lines),
  `theorem model_custom_emoji_open…` at `:9`, `rfl` at `:14`.
- `crates/teloxide-core/lean/Proofs/MultipartPolicy.lean` (17 lines),
  `theorem model_empty_json_object…` at `:10`, `rfl` at `:15`.
- Inline-spec count: 13 of the 27 coverage-table rows use inline spec blocks
  in `verification/utf16/src/lib.rs` rather than a `Spec/*.lean` file
  (counted from the table and cross-checked against the 16 files in
  `crates/teloxide-core/lean/Spec/`).

## Missed findings

### B9R-01 — Medium — downstream-compat is non-reproducible, compile-only, and its failures are invisible

- Mutable consumer ref: `downstream.toml:6` sets `ref = "main"` (a branch,
  not a SHA). `scripts/check_downstream.py:67-72` clones
  `git clone --depth=1 --branch <ref>` from that moving head; unlike the
  entity oracle (rev + sha256, `entity-tdlib-oracle.yml:40-41,65-69`), no rev
  is pinned or verified after clone.
- Compile-only: `scripts/check_downstream.py:83-88` runs `cargo check
  --workspace --lib` only, with `--locked` deliberately omitted (comment at
  `:83`). No tests, no run, no doc build of the consumer.
- Patch coverage is narrow: `scripts/check_downstream.py:19-24,32-34` rewrites
  only inline-table dependencies naming `https://github.com/Mar2ianen/teloxide-fork`;
  a consumer using a version dependency or workspace dependency would be
  checked against the published crate, not this checkout.
- Invisibility: `downstream-compat.yml:22` sets job-level
  `continue-on-error: true`, and `:26` defines a single-project matrix
  (`[teloxide-ui]`). The weekly scheduled run (`:7-8`) therefore concludes
  successfully even when the compile step fails — the advisory signal is not
  surfaced as a failing check anywhere. B9's table notes "continue-on-error —
  explicitly advisory" but raises no defect for reproducibility or signal loss.

### B9R-02 — Medium — release-package-preflight lists files for 4 of 8 crates and never builds a package

- `.github/workflows/release-package-preflight.yml:32-35` greps versions for
  exactly four crates (teloxide, teloxide-core, teloxide-macros,
  teloxide-storage); `:37-40` runs `cargo package --list` for the same four;
  `:41-44` asserts only that the lists are non-empty. No `cargo package`
  archive is built or inspected, and no required-file assertions exist —
  a crate whose package list omitted `src/lib.rs` would still pass.
- The other four workspace crates are never preflighted:
  `crates/teloxide-auth/Cargo.toml:3` (0.1.0), `crates/teloxide-renderer/Cargo.toml:3`
  (0.1.0), `crates/teloxide-moderation/Cargo.toml:3` (0.1.0),
  `crates/teloxide-statistics/Cargo.toml:3` (0.2.0) — 8 crate manifests under
  `crates/` (own `ls`), 4 covered.
- Trigger scope: PRs to `master` only, path-filtered (`:4-12`); changes land on
  `next` (per `AGENTS.md` branch model) without ever running this check.
- Contrast inside the same repo: `scripts/check_utf16_package_preflight.sh:47`
  builds the `teloxide-core` archive and verifies its contents (`:49-80`),
  proving the stronger pattern exists but is applied to one crate in a
  different workflow (`.github/workflows/utf16-verification.yml:196-198`).
  B9's table notes the 4-crate omission in passing; no defect was raised.

### B9R-03 — Low — Rust cache saves on every PR run; only the Lake cache has a save guard

- `Swatinem/rust-cache` is used with no save restriction in
  `ci.yml:107,184,282,299,317,330`, `deep-testing.yml:34,67,105,142,177,205`,
  `downstream-compat.yml:34-36`, `statistics-ci.yml:48`, `async-audit.yml:34-36`
  (custom `key: async-audit`). Default behaviour saves cache on job completion,
  including on `pull_request` events.
- The formal workflow guards its other cache asymmetrically:
  `utf16-verification.yml:217-218` saves the Lake cache only on
  `push` to `refs/heads/next` (comment at `:215-216`), restore is deleted on
  miss (`:124-126`), keyed on workflow+toolchain+manifest hashes (`:123`).
  No equivalent restriction exists for the Rust cache anywhere, and both Lake
  restore (`:120`) and save (`:220`) are `continue-on-error: true` (silent).
- Whether GitHub's cache scoping makes fork-PR seeding harmless depends on
  repository settings not visible in-repo (B9 lists this only as open question
  7). The in-repo defect is the inconsistent policy: one cache is explicitly
  treated as untrusted-input-sensitive, the other (used by every job that
  compiles PR code) is not.

### B9R-04 — Low — No CODEOWNERS protection for the gate itself; gate scripts execute PR-controlled code

- `.github/` contains no `CODEOWNERS` file (own `ls .github/`:
  `copilot-instructions.md`, `dependabot.yml`, `ISSUE_TEMPLATE/`,
  `pull_request_template.md`, `review-ci-trigger`, `workflows/`). Nothing
  in-repo designates `.github/workflows/**`, `scripts/check_utf16_*.py/sh`,
  or `verification/utf16/**` as requiring owner review.
- The formal job executes scripts from the checked-out (PR) tree:
  `utf16-verification.yml:145-150` (obligations, source-link, package
  preflight inputs), `:198` (`check_utf16_package_preflight.sh`), `:201`
  (`test_utf16_gate_restore.sh`), `:211` (`check_utf16_formal_gate.sh`).
  A same-repo PR that weakens those scripts runs the weakened gate as its own
  evidence; the only mitigations are reviewer diligence and branch-protection
  settings, neither visible in-repo. B9 mentions PR-controlled workflow files
  in prose (`B9-formal-ci-tests.md` CI analysis) but assigns no defect and
  does not note the missing CODEOWNERS.
- Related hygiene: `.github/dependabot.yml:17` configures only the `cargo`
  ecosystem (weekly, lockfile-only); there is no `github-actions` update
  entry, so the 19 SHA-pinned action usages (own grep: 19 `actions/checkout`
  occurrences, all SHA-pinned, all `persist-credentials: false`) receive no
  automated bump proposals.

### B9R-05 — Low — `timeout-minutes` missing on the main CI jobs and one experimental job

- No `timeout-minutes` in `ci.yml` jobs at `:44` (ci-pass), `:60` (fmt),
  `:122` (test — the 4-toolchain matrix job), `:267` (check-examples);
  GitHub's default applies (360 minutes).
- `experimental-cloudflare-tokio.yml:38` (`native-and-plain`) also lacks one,
  while its sibling `workerd-emscripten` sets `timeout-minutes: 30` (`:86`).
- Every other workflow job sets one (e.g. `deep-testing.yml:22,54,90,129,164,196`;
  `utf16-verification.yml:25`; `entity-tdlib-oracle.yml:38,95`;
  `statistics-ci.yml:35`; `downstream-compat.yml:17`;
  `release-package-preflight.yml:20`; `mutation-gamma.yml:21`;
  `async-audit.yml:20`; own grep). A hung test in the longest job can burn a
  runner for the default ceiling; on fork PRs this is unbudgeted maintainer
  infrastructure. B9 does not mention timeouts.

### B9R-06 — Low — Fuzz corpus discoveries are never persisted; only crash artifacts on failure are uploaded

- `deep-testing.yml:233-239` uploads `fuzz/artifacts/` only `if: failure()`.
  No step uploads, commits, or otherwise preserves updated `fuzz/corpus/`
  entries found by successful runs; each run starts again from the tracked
  corpus (284 files by own count: 274 `message_entity_utf16`, 9 `updates`,
  1 `bot_info_and_rich`).
- B9's inventory statement that "corpus is copied to target/ before fuzzing"
  overgeneralises: seed/corpus copy steps exist only for three targets
  (`deep-testing.yml:212-220` message_entity_utf16, `:221-226`
  telegram_context, `:227-232` renderer_blockquote). The `updates` (`:209`)
  and `bot_info_and_rich` (`:211`) runs pass no corpus argument at all, so
  their in-runner corpus growth is discarded with the runner.

### B9R-07 — Low — Merge-queue and master-push triggers are absent outside `ci.yml`

- `merge_group` appears exactly once across all workflows: `ci.yml:6`. If the
  merge queue is enabled, only fmt/test/check-examples run for queued merges;
  the formal gate (`utf16-verification.yml:3-10`) and deep jobs never run
  in-queue.
- `utf16-verification.yml:6-7` triggers `push` only for `next` (PRs to
  `master`/`next` at `:4-5`, weekly schedule at `:8-9`); `deep-testing.yml:6-7`
  likewise pushes only `next`. A direct/release push to `master` therefore
  re-runs neither the formal gate nor deep testing on the actual merged tree
  (the PR run tested GitHub's synthetic merge commit). B9's trigger table
  records these facts but raises no defect for the asymmetry.

### B9R-08 — Low — Per-feature compilation depth stops at `teloxide-core` check-only

- `deep-testing.yml:48-50`: the only feature-matrix job is
  `cargo hack check -p teloxide-core --each-feature --exclude-features nightly --no-dev-deps`
  — check-only (no tests compiled/run), dev-dependencies excluded, one crate.
- No equivalent exists for the `teloxide` facade (35 feature keys,
  `crates/teloxide/Cargo.toml:21-102`), `teloxide-storage`, or `teloxide-auth`;
  those are exercised only through default/full legs and the statistics
  matrix (`statistics-ci.yml:39,63-64`, itself a single-crate test matrix).
  Feature-unification breakage in non-default combinations of the facade and
  storage/auth crates has no CI leg. B9's feature matrix documents fragments
  of this but raises no defect.

## Coverage table spot-check

Independent counts (own grep/`ls`/`wc`):

- `grep -c 'status = "proved"' verification/utf16/lean-rust.lock` → **41**;
  total `status =` lines → **41**; `[[model]]` → **41**;
  `[[model.obligation]]` → **41**. B9's "41 models = 41 proved = 41 obligations"
  is exact.
- `grep -c '#print axioms' crates/teloxide-core/lean/Proofs/AxiomAudit.lean`
  → **134**; `grep -c '^\[\[theorem\]\]'
  verification/utf16/expected-lean-axioms.toml` → **134**. The B9 claim
  "134 = 134" is exact.
- `sorry` in committed Lean sources: 0 hits (own grep over
  `crates/teloxide-core/lean` + oracle); `admit` hits are only
  `Teloxide.DurableObjectCas.admit` (`Spec/DurableObjectCas.lean:20`).
  `sorry` strings exist only in `scripts/check_utf16_formal_gate.sh:347,766`
  (mutation strings), as B9 states.
- `^axiom ` declarations: exactly 2 —
  `crates/teloxide-core/lean/External.lean:29,37`, matching B9.
- Spec files: **16** `crates/teloxide-core/lean/Spec/*.lean`; Proofs files:
  **27** (26 proof modules + `AxiomAudit.lean`), matching B9's "26 + AxiomAudit".
- Symlinks: **27** in `verification/utf16/src/` (own `ls -l | grep -c '^l'`);
  `EXPECTED_LINKS` at `scripts/check_utf16_source_link.py:11`; `lib.rs` is the
  only regular file besides the links. `#[lean_rust::model]` count in
  `verification/utf16/src/lib.rs` → **41**.
- Minor wording error in B9 (not a defect): "13 obligations theorems have
  `axioms = []`" — the 13 `axioms = []` entries in
  `verification/utf16/expected-lean-axioms.toml` are *spec* theorems
  (`Teloxide.GetOrDefault.freshPolicy_stored_equals_returned`,
  `Teloxide.PollingSubscription.drop_*`, `Teloxide.DispatcherWorker.*`,
  `Teloxide.RendererLiteral.markdown_non_ascii`,
  `Teloxide.DurableObjectCas.admit_preserves_exact_revision`), none of them
  `model_*.proof.refines` obligations. The count (13) is right; the noun is wrong.
- Private helpers: the transitively-audited list at
  `verification/utf16/expected-lean-axioms.toml:17-41` contains **25** names,
  matching B9.

Row spot-checks (7 rows, spec/proof/boundary vs files):

| B9 row | Verdict | Evidence |
|---|---|---|
| `utf16_offset.rs` (PROVED under precondition; table construction unverified) | Match | Boundary stated verbatim at `crates/teloxide-core/lean/Spec/AeneasLookup.lean:5-11` (`str::chars` construction "remains a separately tested trust boundary"); `strictlyIncreasing` def at `:19-21`; proofs `crates/teloxide-core/lean/Proofs/Utf16.lean:285` (`model_byte_offset_in`), `:308` (`model_byte_range_in`). |
| `wire_policy.rs` via `Spec/NedoBotUnblock.lean` (Serde outside) | Match | Header `Spec/NedoBotUnblock.lean:4-7` ("this specification does not model Serde"); proofs at `Proofs/Utf16.lean:368` (`model_select_actor_shape`), `:378` (`model_actor_wire_key`) — B9 cites 367/377 (attribute lines), off by one, immaterial. |
| `message_policy.rs` (580-line spec; 5 obligations incl. discriminator slot) | Match | `wc -l` → 580 for `Spec/MessagePolicy.lean`; proofs `Proofs/MessagePolicy.lean:242,285,294,337` + discriminator slot at `Proofs/UpdatePolicy.lean:10`; lock entries at `verification/utf16/lean-rust.lock:100,119,137,155`. |
| `cloudflare_sqlite_cas_policy.rs` (SQL/DO semantics ASSUMED, not proved) | Match | Assumption list at `Spec/DurableObjectCas.lean:9-14` ("exercised by workerd conformance and are not proved"); `admit` def at `:20-21`; 6 spec theorems total at `:24,33,60,71,79,84` (B9's parenthetical names only conditional_write/delete_recreate — the count 6 includes the two `admit_*` theorems; wording imprecise, count correct). |
| `get_or_default.rs` (PROVED at `u64` only; Clone/laziness outside) | Match | `Spec/GetOrDefault.lean:21-27` ("assumes a well-behaved `Clone`… extraction pins the `u64` instance only", laziness "outside this pure model" at `:13-15`); proof `Proofs/GetOrDefault.lean:30` (`model_fresh_policy_u64`), wrapper `verification/utf16/src/lib.rs:143`. |
| `renderer_literal_policy.rs` (abstract roundtrip; scalar stream boundary) | Match | `Spec/RendererLiteral.lean:3-4` ("stream of Unicode scalars… not of all Telegram HTML or MarkdownV2"), roundtrip at `:38`; obligations `Proofs/RendererLiteralPolicy.lean:9,19`; fixture test file exists at `crates/teloxide/tests/renderer_literal_lean_oracle.rs`. |
| `link_destination_policy.rs` (spec definition-only; escape set {')','\\','`'}) | Match | `Spec/MarkdownLink.lean` is 13 lines, definition only, zero `theorem` (own grep); escape list `[41#u8, 92#u8, 96#u8]` at `:11` (= `)`, `\`, `` ` ``). |

Two further rows verified in passing: `cache_me/policy.rs`
(`Proofs/CacheInvalidation.lean:10,30` two obligations; spec header states
truth-table scope) and `polling/subscription.rs`
(`Spec/PollingSubscription.lean` contains exactly 8 theorems, header states
remote/HTTP/scheduling outside the model).

### Feature/target matrix vs `Cargo.toml`

- **Wrong count**: B9 states teloxide has "(28 names)". Own count of feature
  keys in `crates/teloxide/Cargo.toml:21-102` is **35** (default, workers,
  cloudflare-sqlite-storage, outbound, typed-reply-filter, drafter,
  star-transaction-stream, update-queue-limit, rich-text, time-rendering,
  webhooks, webhooks-axum, sqlx, sqlite/postgres-storage-{nativetls,rustls},
  redis-storage, turso-storage, atomic-dialogue-storage, cbor/bincode-serializer,
  macros, command-cleanup, ctrlc_handler, tracing, native-tls, rustls,
  rustls-native-roots, throttle, cache-me, trace-adaptor, erased, nightly,
  full). B9's enumeration also omits `rustls-native-roots`
  (`crates/teloxide/Cargo.toml:90`) and conflates crates by listing
  "`vecrem`-style legacy" legs for teloxide — `vecrem` is a `teloxide-core`
  feature only (`crates/teloxide-core/Cargo.toml:43`), not a teloxide key.
- Correct as stated: `full` includes both `native-tls` and `rustls`
  (`crates/teloxide/Cargo.toml:102-124`); `workers` forwards to core
  (`:24`); `cloudflare-sqlite-storage` forwards to storage (`:25`); core
  feature list and `full = [throttle, trace_adaptor, erased, cache_me]`
  (`crates/teloxide-core/Cargo.toml:21-55`); storage feature list
  (`crates/teloxide-storage/Cargo.toml:29-94`) — noting storage `full`
  (`:86-94`) does **not** include `turso-storage`, which is why CI adds it
  explicitly (`ci.yml:235-236`), as B9's CI column correctly shows.
- Correct as stated: auth features (`crates/teloxide-auth/Cargo.toml:19-30`)
  with `oidc`/`axum-adapter`/`rmcp-adapter` having no CI leg (own grep over
  workflows: only `storage,wasm-js` at `experimental-cloudflare-tokio.yml:59`
  and fixture `features = ["storage"]` at
  `tests/downstream/storage-v2-consumer/Cargo.toml:15-16` appear); statistics
  features (`crates/teloxide-statistics/Cargo.toml:13-21`) — with the nuance
  B9 omits: there is no `storage` leg in the 7-leg matrix
  (`statistics-ci.yml:39`); `storage` is reached only via the `all` leg
  (`--all-features`, `:59,63`) and the downstream fixture above.
- Correct as stated: renderer/moderation/macros have no `[features]` table
  (own grep: no match in their three `Cargo.toml`s); all eight crate versions
  in B9's matrix match `Cargo.toml:3` of each crate.
- Correct as stated: storage-driver isolation is cargo-tree only
  (`tools/check-storage-feature-graph.sh:9,23-26` asserts graph inclusion/exclusion
  for the four driver features; no compile of rustls variants there);
  emscripten cfgs at `crates/teloxide/Cargo.toml:157,160`,
  `crates/teloxide/src/dispatching/dispatcher.rs:989+`,
  `crates/teloxide-core/src/net.rs:57`,
  `crates/teloxide-storage/src/lib.rs:14-19`. Target summary (Linux-only
  `runs-on`; wasm only in the experimental job) matches own grep.

## Overall assessment

- B9 is substantially accurate. Of its 13 defects, the evidentiary core of
  every one survived independent re-checking, including the three flagged for
  special attention: D01 (the gate compares manifests to themselves —
  `utf16-verification.yml:141-150`, `scripts/check_utf16_obligations.py:45-55,103-104`;
  no changed-file/proof-completeness check exists), D02 (`ci.yml:49-52` needs,
  with every other workflow outside the aggregate), and D07 (`ci.yml:202-205`
  is a literal `exit 0`).
- Two defects needed correction, neither refuted: **D04** (the "floating
  stable in async-audit" sub-claim is false — `async-audit.yml:31` pins
  `nightly-2025-06-12`; B9 simultaneously missed the floating stable/beta legs
  at `ci.yml:154,157`) and **D05** (facts exact, but Medium overstates a target
  set the repo never promises — `README.md:52,60` explicitly disclaims
  production Workers support; Low is the right grade).
- Counts verified exactly: 41/41 proved obligations, 134 `#print axioms` =
  134 manifest theorems, 25 private helpers, 27 symlinks, 16 Spec files,
  27 Proofs files, 284 tracked fuzz-corpus files (274 entity-UTF16),
  67 integration test files under `crates/*/tests`, 12 cfg-gated service
  tests. Small report errors found outside the defects: teloxide feature
  count "28" (actual 35, `rustls-native-roots` omitted); the 13
  `axioms = []` entries called "obligations theorems" (they are spec
  theorems); the ignored-test inventory omits the three ignored tests under
  `tools/bot-api-dom/` (one of which CI runs with `--ignored`,
  `ci.yml:85-88`), while its "8 explicit" count coincidentally matches
  crates (6) + fuzz entity-proptest microbenchmarks (2); the oracle imports
  `Lean` as well as `Spec.Utf16` (`verification/utf16/oracle/Utf16Oracle.lean:1-2`),
  so "imports only `Spec.Utf16`" is imprecise (substance unaffected).
- Eight missed findings raised (B9R-01…B9R-08): downstream-compat
  reproducibility/signal loss, release-preflight list-only coverage of 4/8
  crates, unguarded Rust-cache saves vs the guarded Lake cache, missing
  CODEOWNERS/gate-script trust boundary, missing job timeouts in `ci.yml`,
  non-persisted fuzz corpus, merge-queue/master-push trigger gaps, and
  check-only single-crate feature-matrix depth. The first two are Medium;
  the rest Low. None undermines a B9 defect; B9R-01/B9R-03/B9R-04 overlap
  areas B9 mentioned only in tables/prose/open questions without grading them.

**Tally: 11 confirmed, 2 corrected (B9-D04, B9-D05), 0 refuted.**
