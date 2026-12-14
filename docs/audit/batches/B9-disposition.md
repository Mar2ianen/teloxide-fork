# Batch G (B9 formal/CI) disposition — 2026-12-14

Scope: maintainer triage Batch G. Items split into (a) mechanical
fixes applied in this commit series, and (b) architecture/policy
items recorded here for maintainer decision — CI gate structure and
proof-policy mechanics are governance-adjacent and were not changed
unilaterally (root AGENTS.md: do not modify CI gates to authorize
one's own work; the items below change gate *coverage* only where
the fix is widening/identifying, never weakening).

## Fixed in this series

- **B9-D07** — MSRV "Downgrade deps for MSRV" step was a literal
  `exit 0` under a comment describing downgrades that never happen.
  Step removed; comment now states no downgrades are currently
  required and how to add one if the MSRV leg ever fails on a
  dependency version. Behavior-preserving.
- **B9-D09** — `docs/testing.md` restated counts (six refinements,
  58+14 declarations, 34-theorem subset) that drifted from the
  manifests. Replaced with pointers to the checked manifests
  (`lean-rust.lock`, `expected-obligations.toml`,
  `expected-lean-axioms.toml`); axiom set statement kept (verified
  against the gate output).
- **B9-D13** — same docs pass now labels constant-equality
  obligations (e.g. `pre_close`, `custom_emoji_open`) as proved by
  definition unfolding, so total proved counts are not read as
  substantive-proof counts.
- **B9-D10** (comment part) — `Justfile` `ci` comment no longer
  claims "all checks we do in CI"; it states the local subset
  (no formal gate, no `--locked` matrix legs, no service tests).
  Manual-only scripts remain as-is (invocation headers are a
  follow-up nicety, not correctness).
- **B9-D03** (tdlib part) — `entity-tdlib-oracle.yml` path filters
  now include `crates/teloxide-renderer/**` on both PR and push
  triggers: the job differentially tests Renderer output, and a
  renderer-only change previously skipped it silently. The
  statistics-ci sub-item was already satisfied on current `next`
  (`crates/teloxide-storage/**` is in its path list). The
  cloudflare/mutation-gamma trigger shapes are intentional cost
  controls (experimental job; PR-only mutation on workflow change)
  and are left as documented in B9-D05/D06 below.

## Recorded for maintainer decision (no unilateral CI changes)

- **B9-D01 (proof-impact gate)** — the formal gate checks committed
  manifests against themselves; a new semantic invariant without an
  obligation stays green. Triage narrows the acceptable formulation:
  enforce declarations/coverage/correspondence/negative controls,
  not mathematical completeness. Recommended shape: a CI check that
  changed production files intersect the extracted-source set from
  `lean-rust.lock`/`expected-obligations.toml` items, or the change
  carries an explicit recorded disposition (e.g. a
  `proof-impact: none — <reason>` marker in the PR body/commit
  trailer). Needs maintainer choice of marker channel and
  false-positive budget before implementation.
- **B9-D02 (`ci-pass` aggregate)** — formal/deep/async jobs are
  separate check runs; whether branch protection requires them is
  not observable from the repo. Recommendation: document the
  required-check set in-repo (e.g. in `docs/testing.md` or
  `docs/development/verification.md`) and/or fold the formal job
  into the aggregate `needs`. Either is a one-line CI/branch-settings
  decision owned by the maintainer.
- **B9-D04 (pinning)** — floating installs remain in deep-testing
  (cargo install without `--version`, floating nightly leg,
  untagged postgres image, unpinned apt/pip). The async-audit leg
  is already pinned (reviewer correction). Pinning versions/digests
  is mechanical once versions are chosen; consolidation of the
  several nightlies affects runtimes/support policy — maintainer
  call.
- **B9-D05 (platforms)** — supported-targets statement already
  exists in substance (no Windows/macOS/wasip promise; Workers
  disclaimed in README). Optional: promote a minimal wasm check
  into ci.yml from the experimental job. Maintainer call.
- **B9-D06 (mutation/fuzz depth)** — mutants skip PRs to `next`;
  fuzz budgets are short and repeated weekly. Promoting the
  offset-helpers mutant job to PRs touching mutated files and a
  distinct long-budget scheduled fuzz are CI-cost decisions for
  the maintainer.
- **B9-D08 (AxiomAudit hand list)** — `AxiomAudit.lean` hard-codes
  the audited module list and the gate script mutates only 5 of 27
  helpers in negative scenarios. Deriving the audited set from
  on-disk files (failing on divergence) and extending drift
  scenarios is a contained scripts change; left for a dedicated
  formal-gate unit with the negative-scenario suite re-run, rather
  than bundled with doc fixes.
- **B9-D11 (silent service-test skips)** — postgres/redis tests use
  `#[cfg_attr(not(CI_POSTGRES), ignore)]`-style gating, so plain
  local runs report success while skipping. A visible notice when
  compiled out (e.g. a summary test that prints the skip reason)
  and ephemeral ports in CI are reasonable; changing ignore
  attributes touches service-test behavior and was not done here.
- **B9-D12 (guidance-only skip path)** — PRs touching only
  `AGENTS.md`/copilot instructions skip the formal gate entirely
  (well-guarded by exact-merge verification). Running the cheap
  manifest/source-link checks on the skip path, or renaming the
  check to reflect the skip, is a small workflow change — left to
  the maintainer as gate-policy.

## Batch H (performance + API)

Per triage: measured optimizations and agreed contract changes
only. No performance changes are made in this series: the PERF
candidates (B1-D12/D13/D20, B3-D14, B5-D09/D15, B8-D18/D35/D39/D42)
require baseline-vs-candidate measurements on the reconciled tree
before any claim (root AGENTS.md measurement rule), and API items
require explicit agreement. The two contract changes already made
in earlier batches (B5-D10 readback semantics, `FileMeta.size`
Option) carry `[**BC**]` changelog entries. Remaining H items stay
open as measured follow-ups.
