# Branches, releases and governance

[Agent policy](../../AGENTS.md) applies to all operations. This runbook preserves the fork's existing release model. [RELEASE_PROCEDURE.md](../../RELEASE_PROCEDURE.md) supplies package-specific release details; its historical examples are not current release authority. All state-changing operations require the appropriate explicit authorization. A checked box is not permission to merge.

## Start or resume work

Inspect `git status --short --branch`, `git branch --show-current`, `git worktree list`, the existing PR, and authorized remote refs/tags (`git fetch --all --prune`, `git fetch --tags origin` as applicable). Inspect `git log --oneline --decorate -20`, `just --list`, `cargo metadata --no-deps --format-version 1`. Read nested instructions. Never reset, stash, switch, overwrite, or delete someone else's work to make the tree clean. A review is read-only.

For an existing task, retain its branch and PR; reconcile stale bases without rewriting history or disturbing unrelated work. If a new branch is authorized, ordinary work starts from reviewed, reconciled `next` (fast-forward only), e.g. `<type>/<short-task-name>`. A release starts from the reviewed `next` SHA. A hotfix starts from the exact package tag commit, never untagged `master` HEAD. Record exact base and head. Do not copy stale technical branches into new work.

## Branch roles

- `next`: ordinary feature work, fixes, upstream synchronization and high-risk changes; focused PRs target `next`.
- `master`: supported release line; only reviewed versioned release/hotfix PRs or explicitly authorized governance PRs. No direct pushes or scratch work. An urgent release blocker belongs to the existing release/hotfix PR, or to `next` for the next release.
- Governance is an administrative exception, not a package release. No version bump or package tag for governance-only changes. Ordinary feature work cannot silently absorb governance changes.
- Do not mix upstream synchronization into a release unless the release description explicitly lists and validates it.

## Governance propagation

Before starting new feature work, verify `next` contains the latest applicable tagged release from `master` AND the current governance state corresponding to every governance commit since that release. Check both content and traceability, not ancestry alone. If either is missing, stop new feature work until reconciliation is explicitly authorized and completed.

1. Record each approved governance merge SHA on `master`.
2. From `next`, create `integration/governance-<short-id>` and apply the same governance diff; open a separate PR targeting `next` and record the source master SHA(s).
3. After explicit approval, merge it. Do not discard unrelated `next` work or substitute a full master merge unless release synchronization is intended.
4. Check the resulting state before resuming feature work. Existing open PRs must be reconciled with applicable policy before readiness; never close or merge them merely to synchronize.

## Versioning and promotion

`teloxide`, `teloxide-core` and `teloxide-macros` are independently versioned. At 1.0 or above: patch for compatible fixes/refactors, minor for compatible additions, major for breaking changes. Under the existing fork policy for 0.y.z: patch for compatible fixes/refactors, minor for public additions or breaking changes; 1.0 is a deliberate milestone. Pre-release numbering and package dependency requirements follow the approved release plan. Telegram Bot API version is a separate axis. An authorized change on `next` need not bump a published version until promotion.

1. Create `release/<release-id>` for a multi-package train, `release/<package>-vX.Y.Z` for a single package, or `hotfix/<package>-vX.Y.Z` for a package-specific hotfix. Package keys: `teloxide`, `core`, `macros`.
2. Record base/tag provenance, target package versions, Telegram API version, changelog, affected dependency graph, generated changes, compatibility divergence decisions and exact tag plan. Update each affected crate's own manifest.
3. Run complete release validation, review API/behavioral diffs, proofs, package contents, generated output, lockfile and downstream effects. Green CI alone is insufficient.
4. Only with explicit merge authorization, promote the reviewed release PR to `master`; its merge commit is the release source. No further ordinary development there.
5. Only with explicit tag authorization, create immutable annotated tags on that exact commit for affected packages: `vX.Y.Z`, `core-vX.Y.Z`, `macros-vX.Y.Z`. Never move or reuse published tags. Do not retag unaffected packages.
6. Only with explicit publication authorization and confirmed registry rights, publish crates from their tagged source; publish GitHub releases according to the approved plan. If rights are unavailable, record the blocker and distinguish Git-tag distribution from crates.io publication. A successful dry-run is not authorization.
7. Reconcile `next` with the release commit and governance state before the next cycle, using a reviewed integration PR.

Only an applicable immutable release tag and release evidence establish a released version. `HEAD` of master, an RC version string, green CI, or a proposed tag does not establish publication or deployment.

## Required release platform checks

[Platform tiers](testing.md#platform-support-and-testing) describe support
priority. The release-only matrix does not run on ordinary PRs to `next`.
Linux (Tier 1) must pass first; Tier 2 does not replace primary release
validation.

| Tier | Release evidence required |
| --- | --- |
| 1 | Primary native x86_64 CI on `ubuntu-26.04`, plus the release-only native ARM64 row on `ubuntu-26.04-arm`. |
| 2 | Native macOS ARM64, Windows x86_64 and ARM64 (ARM64 on `windows-11-arm`), and FreeBSD x86_64; WASM runs the Emscripten Workerd fixtures and the plain WASM runtime controls. |

A missing, failed, cancelled or skipped required row is not a pass. If a
runner is unavailable, the managed release waits for evidence; do not silently
replace a native ARM64 row with cross-compilation, or a runtime check with
`cargo check`. Preserve the existing semantic-reference, package and Formal
checks as separate evidence.

Use the release PR's checks before merging into `master`. A PR check on a
synthetic merge is not a pass for the final commit. After merging, run the
release platform matrix on the exact approved release commit now at
`master`, then use the verifier before tagging or publishing:

```sh
python3 scripts/release-tier2-admission.py VERSION APPROVED_COMMIT RUN_ID
```

Use the facade version from `crates/teloxide/Cargo.toml`, the full commit SHA,
and the ID from the passing platform workflow run. Run in a clean checkout
of that commit, with Python 3.11+ and authenticated `gh`. The command only
checks evidence; it does not tag or publish. A run for a different commit,
a smoke run, or a prior PR check cannot substitute.

For a first smoke run, use an explicitly authorized
`release-validation/platforms-*` branch; do not push an ordinary PR branch
to trigger the matrix. Manual dispatch is available only after the workflow
is registered on the default branch. Then dispatch the release-only workflow
against `master` using the already verified version and SHA:

```sh
gh workflow run release-tier2-platforms.yml --repo Telorite/telorite --ref master \
  -f version="$VERSION" -f candidate_sha="$APPROVED_COMMIT"
```

Record the resulting run ID for admission. Smoke is a setup check, not release
approval.

This is a fail-closed admission check for the documented release process.
Workflow jobs and this command do not technically prevent a maintainer from
creating tags or publishing manually outside that process. They do not
change repository rules, permissions or publication authorization.

## Distributed artifact verification

Use the existing release/package preflight and inspect `cargo package --list` for every affected package. Test the publishable normalized manifest and extracted package with the intended published dependency versions; workspace path dependencies and local patches can mask release defects. Review package content, metadata, generated output and feature behavior. If a not-yet-published sibling blocks actual package verification, record that blocker and follow the authorized release order; do not fabricate a published artifact. See [engineering practices](engineering-practices.md).
