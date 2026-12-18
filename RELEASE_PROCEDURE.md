# Release procedure

This fork releases the reviewed workspace from `next` into `master`. Published
crate versions and immutable tags are the release authority. Do not publish
from a feature branch or directly from an untagged worktree.

## Release preparation

1. Fetch `origin` and create a clean `release/<release-id>` branch from the
   exact reviewed `origin/next` commit.
2. Choose an independent semver for every changed crate. For Bot API 10.4, the
   first release candidate is `teloxide 0.21.0-rc.1`,
   `teloxide-core 0.17.0-rc.1` and `teloxide-macros 0.11.2-rc.1`. The first
   two crates take a minor bump for the breaking/public additions in the 0.x
   line; the macro bug fix takes a patch bump.
3. Update each affected manifest, path dependency version, lockfile, changelog,
   `MIGRATION_GUIDE.md`, README install examples and release notes.
   After updating the root README and changelog, run
   `cp README.md CHANGELOG.md crates/teloxide/`. These checked-in copies
   ship in the teloxide package; CI compares them with the root files.
4. Run formatting, the complete workspace test/lint matrix, documentation
   builds and `cargo package --list` for every publishable crate. Run
   `cargo publish --dry-run` for packages whose candidate dependencies are
   already available on crates.io. A downstream RC cannot resolve unpublished
   candidate dependencies from the registry; validate it with workspace checks
   and package-list inspection, then dry-run it after publishing its dependencies.
5. Open a versioned release pull request against `master` with the target
   versions, Bot API version, package impact and exact tag plan. Wait for every
   required status check before merging.

## Release admission before tags or publication

Follow the [required release platform checks](docs/development/release.md#required-release-platform-checks).
Check the release PR before merging, then require a fresh pass for the exact
approved merge commit at `master`. Run the following in a clean checkout of
that commit before creating tags or publishing:

```sh
python3 scripts/release-tier2-admission.py VERSION APPROVED_COMMIT RUN_ID
```

Use the facade package version, full commit SHA, and successful release
platform run ID. A synthetic PR merge, smoke run or run for another commit is
not admissible. Preserve separate semantic-reference, Formal and package
checks. A successful verifier only satisfies the platform gate; explicit tag
and publication authorization remain separate.

## Release candidate tags

After the release pull request has merged, create immutable annotated tags on
the exact merge commit. For RC1, the tag plan is:

```bash
GIT_EDITOR=true git tag -a v0.21.0-rc.1 <release-commit> -m "Release teloxide 0.21.0-rc.1"
GIT_EDITOR=true git tag -a core-v0.17.0-rc.1 <release-commit> -m "Release teloxide-core 0.17.0-rc.1"
GIT_EDITOR=true git tag -a macros-v0.11.2-rc.1 <release-commit> -m "Release teloxide-macros 0.11.2-rc.1"
git push origin v0.21.0-rc.1 core-v0.17.0-rc.1 macros-v0.11.2-rc.1
```

Never move or reuse a published tag. Each later RC increments the prerelease
number and points to its own reviewed release merge commit.

## Bot API 10.5: second release candidate

The `v0.21.0-rc.1` and `core-v0.17.0-rc.1` tags belong to the Bot API 10.4
candidate. The breaking Bot API 10.5 changes are prepared separately as
`teloxide 0.21.0-rc.2` and `teloxide-core 0.17.0-rc.2`.
`teloxide-macros 0.11.2-rc.1` is unchanged and is **not retagged**.

After the RC2 release PR has merged into `master` and all gates listed in
`docs/releases/0.21.0-rc.2.md` have passed, create exactly two *new*
annotated tags at that merge SHA (never reuse rc.1):

```sh
git tag -a v0.21.0-rc.2 <release-merge-sha> -m "Release teloxide 0.21.0-rc.2"
git tag -a core-v0.17.0-rc.2 <release-merge-sha> -m "Release teloxide-core 0.17.0-rc.2"
git push origin v0.21.0-rc.2 core-v0.17.0-rc.2
```

A GitHub release does **not** imply a crates.io publication. Check ownership
of the crate names and availability of the macro/core dependencies before
attempting registry publishing; otherwise distribute this RC as tagged Git
source and document the exact rev.

## Bot API 10.5: core-only third release candidate

The `v0.21.0-rc.2` GitHub prerelease and `core-v0.17.0-rc.2` tag contain the
Bot API 10.5 release candidate. The next candidate is limited to
`teloxide-core 0.17.0-rc.3`; neither `teloxide` nor `teloxide-macros` receives a
new version or tag. It adds checked UTF-16 entity-offset mapping and strict
entity parsing while preserving the existing best-effort parser.

After the versioned release PR has merged into `master` and all release checks
have passed, create only this new annotated tag on the exact merge commit:

```sh
git tag -a core-v0.17.0-rc.3 <release-merge-sha> -m "Release teloxide-core 0.17.0-rc.3"
git push origin core-v0.17.0-rc.3
```

Publish the GitHub prerelease from that tag. Crates.io publication is separate:
verify publisher rights and dependency availability first; otherwise distribute
the candidate from the immutable Git tag and document its exact revision.

## Teloxide builds pinned to the dptree fork

A GitHub source distribution can pin
[dptree 0.6.0](https://github.com/Telorite/dptree/releases/tag/v0.6.0)
by the full commit ID of its stable tag, `62de4ec39a14eb919355474d2f5ff0550579ceb1`. The fork is Git-only (`publish = false`) and
there is no matching registry package. A versionless Git dependency
blocks creation of a registry-publishable Teloxide crate; a successful
`cargo package --list` is only a file-list check. Do not add a dummy
registry version: Cargo would substitute another dependency source.
Before a crates.io release, choose a distinct available package name for
the fork and publish the verified dependency under that name. Keep the
Rust import name with Cargo's `package = "…"` rename, then re-run package
verification and downstream checks on that exact registry source.

## Publishing

Publish only from the tagged release commit, in dependency order. The
`cargo publish --dry-run` checks validate packages without uploading them.
Once the release tags are in place, publish `teloxide-core`, then
`teloxide-macros`, then `teloxide-storage`, waiting for each dependency to
become available on crates.io.
Then dry-run and publish `teloxide`. Its manifest must contain versioned
dependencies for the candidate core, macros and storage packages.

Publish the GitHub release as a prerelease with the changelog entry for each
package in that release and links to matching crates.io versions when
published. Keep the previous stable release available for rollback; enabling
`Bot::outbound` in an application remains an explicit rollout decision.
