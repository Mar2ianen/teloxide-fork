# Security policy

**English** · [Русский](SECURITY.ru.md)

## Reporting a vulnerability

Use [private vulnerability reporting](https://github.com/Mar2ianen/teloxide-fork/security/advisories/new) if enabled. If it is unavailable, open an issue asking for a private reporting channel, without exposing vulnerability details, credentials, personal chat contents, or exploitable payloads. Do not post secrets in public issues or PRs. Rotate accidentally exposed credentials immediately.

Include the affected crate and exact release tag or SHA, feature configuration, minimal reproducer, expected/observed behavior, impact and suggested mitigation if known. Use sanitized synthetic inputs where possible. Do not test against third-party bots or production systems without permission.

## Versions

The supported release line is `master`; identify distributed versions by immutable package tags and [release notes](https://github.com/Mar2ianen/teloxide-fork/releases), not a mutable branch head. The development line is `next`. The affected versions and backport scope are evaluated per report. This document does not promise a support period, response deadline or support for every historical release.

For upstream-only vulnerabilities, coordinate with the [upstream repository](https://github.com/teloxide/teloxide). If uncertain whether the fork is affected, report privately.
