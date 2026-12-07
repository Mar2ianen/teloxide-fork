# Contributing to this Teloxide fork

**English** · [Русский](CONTRIBUTING.ru.md)

This is the maintained fork at [Mar2ianen/teloxide-fork](https://github.com/Mar2ianen/teloxide-fork). Contributions in English and Russian are welcome. Use the fork's [issues](https://github.com/Mar2ianen/teloxide-fork/issues) and pull requests for fork-specific work; upstream has its own [repository](https://github.com/teloxide/teloxide). For questions and vulnerability reporting see [Support](SUPPORT.md) and [Security](SECURITY.md).

## Before working

For a bug, provide a minimal reproducible example, expected and actual behavior, the exact crate/version or Git SHA, features and toolchain. Remove bot tokens, personal chat contents, credentials and other sensitive values. Discuss a substantial feature or architectural change before implementing it. Reuse existing infrastructure rather than implementing replacements.

Read [AGENTS.md](AGENTS.md) for the repository's engineering and acceptance policies and [CODE_STYLE.md](CODE_STYLE.md) for style. The authority restrictions apply specifically to automated agents; the technical correctness, compatibility and final verification requirements apply to all merged code. The runbooks under [docs/development](docs/development/) contain task-specific instructions.

## Branches and PRs

Develop ordinary fixes and features from the current `next` branch, target `next`, and keep changes focused. `master` is the release line and accepts only release/hotfix and authorized governance PRs; see [release policy](docs/development/release.md). Do not rewrite others' history or change unrelated PRs. Record the base and head SHA, test outcomes, affected public behavior, new dependencies or costs, and changelog/migration implications. Use the [PR template](.github/pull_request_template.md). Update a pre-existing PR rather than opening duplicates.

## Formal verification: human versus agent contributions

You do **not** need to know Lean to submit a human-authored contribution. Provide normal Rust code, a clear contract, reproducible tests and disclose known limitations. If the change requires formal work and you do not supply it, a maintainer will handle the missing Lean obligations and final verification before merging. This may require additional review or follow-up work. Submitting without a proof is allowed; merging without required verification is not.

If a coding agent implements or substantially generates production code, the agent must supply the Lean formal-verification evidence as part of its task: source-linked proof obligations, extraction/checks and applicable tests. A passing Rust suite is not a substitute. Disclose material agent-generated implementation; do not conceal agent authorship to bypass this rule. Editorial assistance alone does not count as generated production code. Documentation-only changes record their verification impact; do not fabricate irrelevant proofs.

See the [formal-verification runbook](docs/development/verification.md) and [operational testing documentation](docs/testing.md). The scope of a proof must be explicit, including boundaries not covered by Lean.

## Testing and public compatibility

Run the relevant checks in [validation](docs/development/testing.md) using the pinned toolchain; do not weaken tests or skip failures to obtain green CI. Every substantial change is compared with the applicable previous published release of each affected crate. Investigate API and behavioral differences individually. A historical bug fix is allowed once justified against the intended contract and reviewed; an unexplained difference is not. See [historical compatibility](docs/development/compatibility.md).

For Bot API changes, freeze the exact official documentation, update source schemas and codegen, audit multipart and test actual wire behavior. Follow [Bot API runbook](docs/development/bot-api.md) and [wire rules](docs/development/wire.md). Existing source generation and proof infrastructure should be reused.

## Additional resources

- [Release procedure](RELEASE_PROCEDURE.md) and [release governance](docs/development/release.md).
- [Existing quality guide](docs/testing.md).
- [Historical upstream contributor guide as retained in this fork](https://github.com/Mar2ianen/teloxide-fork/blob/1c83f30fbb6df90c0349f20b1745dae2d5f35418/CONTRIBUTING.md) — useful examples for payload generation and maintainer tools; its upstream branch/PR workflow is superseded by this fork's current policy.

Be respectful and constructive; see [Code of Conduct](CODE_OF_CONDUCT.md).

## Additional review guidance

Please read the [stability policy](STABILITY.md) and [engineering practices](docs/development/engineering-practices.md) for public API changes. You should be able to explain the purpose and limitations of your contribution, including material agent-assisted code. Ordinary human contributors are not required to write Lean; maintainers complete the necessary proof work before merge. Tests should use public entry points and reproduce observable behavior. Incomplete human contributions may be submitted for review as drafts; proof or CI work still pending must be disclosed.
