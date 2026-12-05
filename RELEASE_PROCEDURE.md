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
4. Run formatting, the complete workspace test/lint matrix, documentation
   builds and `cargo package --list` for every publishable crate. Run
   `cargo publish --dry-run` for packages whose candidate dependencies are
   already available on crates.io. A downstream RC cannot resolve unpublished
   candidate dependencies from the registry; validate it with workspace checks
   and package-list inspection, then dry-run it after publishing its dependencies.
5. Open a versioned release pull request against `master` with the target
   versions, Bot API version, package impact and exact tag plan. Wait for every
   required status check before merging.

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

## Bot API 10.5: core-only third release candidate (completed)

The `v0.21.0-rc.2` GitHub prerelease and `core-v0.17.0-rc.2` tag contained the
Bot API 10.5 candidate before the core follow-up. The core-only
`teloxide-core 0.17.0-rc.3` release is now tagged and available as a GitHub
prerelease. It added checked UTF-16 entity-offset mapping and strict entity
parsing while preserving the existing best-effort parser. No facade or macros
tag was created as part of that core release.

## Bot API 10.5: facade follow-up third release candidate

The core-only `teloxide-core 0.17.0-rc.3` release is already tagged and
available as a GitHub prerelease. The follow-up candidate releases the facade
as `teloxide 0.21.0-rc.3`, depending on that exact core version. It exposes the
checked UTF-16 entity-offset API through the facade's existing core re-exports.
`teloxide-macros 0.11.2-rc.1` remains unchanged.

After the versioned facade release PR has merged into `master` and all checks
have passed, create only this new annotated tag on the exact merge commit:

```sh
git tag -a v0.21.0-rc.3 <release-merge-sha> -m "Release teloxide 0.21.0-rc.3"
git push origin v0.21.0-rc.3
```

Publish the GitHub prerelease from that tag. Do not create a new core or macros
tag for this facade-only release. Crates.io publication remains separate and
requires verified publisher rights and available registry dependencies.

## Publishing

If crates.io publication is authorized, publish only affected packages from
their tagged release commits and in dependency order. Confirm publisher rights
and dependency availability first; `cargo publish --dry-run` validates package
contents but does not upload them. A facade-only release does not require a new
core or macros publication. Do not attempt registry publication without
confirmed access; distribute from the immutable Git tag instead.

Publish the GitHub release as a prerelease with the changelog entry for each
package in that release and links to matching crates.io versions when
published. Keep the previous stable release available for rollback; enabling
`Bot::outbound` in an application remains an explicit rollout decision.
