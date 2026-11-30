# teloxide-core 0.17.0-rc.3 — Telegram Bot API 10.5

Release-candidate preparation. This is not a published release until the
versioned release PR has merged, the immutable tag has been created, and the
GitHub prerelease is published.

## Version and tag plan

| Crate | Version | Tag |
| --- | --- | --- |
| `teloxide-core` | `0.17.0-rc.3` | `core-v0.17.0-rc.3` |
| `teloxide` | `0.21.0-rc.2` (unchanged) | No new tag |
| `teloxide-macros` | `0.11.2-rc.1` (unchanged) | No new tag |

This core-only candidate promotes reviewed `next` commit
`edbd0d85611f591759478d5c32c21eaa61dbbc9c`. That state contains the RC2 release
tag commit and reconciles current `master` head
`c85f9fbb088d52ff1cb928296a75650e6538584f` through PR #77. Bot API 10.5's
method and model delta remains the one recorded in the
[frozen-source audit](../bot-api-10.5/README.md); this RC adds no new Telegram
schema delta.

## Scope and migration

- Add `Utf16OffsetMap` for checked conversion of Telegram UTF-16 code-unit
  offsets and lengths to Rust UTF-8 byte ranges.
- Add `MessageEntityRef::parse_checked`, returning the original entity index
  and an `EntityRangeError` for empty, overflowing, out-of-bounds, or
  surrogate-splitting ranges.
- Keep `MessageEntityRef::parse` best-effort and preserve its historical
  zero-length entity behavior. Strict rejection is opt-in.
- See `MIGRATION_GUIDE.md` for the checked parsing API.

## Release checks

- [ ] All required CI checks pass on the exact release-PR SHA, including the
      UTF-16 formal and executable oracle gate.
- [ ] Review the complete promotion diff from `master`, not only the version
      bump; the PR promotes the reviewed `next` range.
- [ ] `cargo metadata --locked --no-deps --format-version 1` succeeds.
- [ ] `cargo package --list --locked -p teloxide-core` succeeds; the
      release-package preflight checks the workspace crate package lists.
- [ ] `cargo publish --dry-run --locked -p teloxide-core` succeeds when
      registry dependencies are available. This is a dry-run and uploads
      nothing.
- [ ] Confirm crates.io ownership and publication rights separately. Do not
      attempt registry publication unless access is confirmed.
- [ ] Merge the release PR to `master`, then create the annotated
      `core-v0.17.0-rc.3` tag on that exact merge commit.
- [ ] Publish the GitHub prerelease from the tag. If crates.io rights are not
      confirmed, document Git installation at that exact tag; do not claim
      crates.io publication.

No `teloxide` or `teloxide-macros` release, tag, or publication is in scope.
