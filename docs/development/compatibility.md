# Historical compatibility — mandatory release-baseline review

The goal is to detect accidental changes to public Rust APIs and observable behavior, not to preserve every historical bug. The previous release is an independent regression reference; the official versioned Telegram contract and approved corrections determine correctness.

## Baseline selection

For each affected published crate (`teloxide`, `teloxide-core`, `teloxide-macros`), select its latest applicable actually released version from the fork's immutable release tags and release records. Respect the supported release channel (including a released RC when it is the applicable channel); do not substitute the upstream crate from crates.io for a Git-tag-distributed fork. Resolve the annotated tag to its commit SHA and record package, version, tag, SHA, channel, release evidence and feature configuration. A proposed release, a branch HEAD, a manifest version or an unpublished tag is not sufficient. If the correct baseline is ambiguous or unavailable, ask the maintainer; never silently select an easier one.

Use the release as the primary historical reference for public compatibility. Use the original PR base/merge-base only as an additional diagnostic reference for attribution (introduced versus inherited failures or divergences). Do not use a moving `next` or a modified working tree as the historical oracle. Keep baselines read-only and independently built. Never advance the release baseline merely to make a PR pass. A legitimately completed new release changes the baseline through the reviewed release process.

## Three complementary evidence layers

| Layer | Evidence |
|---|---|
| Public API surface | `cargo-public-api` diff using rustdoc JSON; changed public items, signatures, trait implementations, bounds, enum variants, struct fields, re-exports, feature-gated APIs |
| Source compatibility | `cargo-semver-checks` against the immutable release SHA; representative unchanged downstream consumers and examples built against both versions |
| Observable behavior | Differential corpus replay, property testing, differential fuzzing, cross-version persistence/serialization and transport tests |

Use established tooling rather than implementing a Rust API analyzer. Verify available tool versions, rustdoc schema and supported features; use pinned development/CI tools, not new production dependencies. A candidate may legitimately have a planned breaking change under the repository's pre-1.0 or major-release policy. SemVer tooling identifies a difference; it does not authorize or disallow an approved release plan on its own. Run API diff even when SemVer permits the planned version bump. Illustrative invocation (validate pinned CLI and package selection):

```sh
cargo semver-checks check-release -p teloxide-core --baseline-rev "$RELEASE_SHA"
```

References: [cargo-public-api](https://github.com/cargo-public-api/cargo-public-api), [cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks).

## Differential harness

Reuse existing fuzz/property/test infrastructure and the downstream compatibility harness. The proposed historical check extends these tools; do not build a new fuzzing framework. Use separate disposable worktrees/builds for release and candidate to avoid dependency feature unification across historical revisions. Do not copy production code into the oracle. Feed the same corpus, input bytes, deterministic seeds, configuration and simulated external responses to both. Preserve each version's authentic lockfile; record toolchain and dependency differences; where compatible, also use matched dependencies to isolate causation. If configurations differ, identify that limitation rather than attributing all differences to candidate code. Compare semantic observations through small harness adapters, not cross-crate Rust type identity.

Capture typed outcomes and error categories, variant selection, getters, normalized request JSON, attachment mapping, externally visible effects, ordering and public rendering. Normalize only irrelevant differences defined in advance (e.g. random multipart IDs with preserved relation graph, unstable diagnostic wording, JSON object key order when not contractual). Do not normalize away meaningful ordering, duplicates, precision, acceptance/rejection, persistence bytes, panic, cancellation, delivery or resource-limit behavior. Compare serialization byte-for-byte when exact bytes are promised; otherwise compare semantic values without hiding duplicate-key or raw-payload defects.

For Teloxide prioritize changed Update/Message/media decoders, unknown/malformed inputs, UTF-16 entities and checked offsets, request encoding, multipart, errors, persistence, rendering, dispatcher/scheduler behavior and feature-gated APIs. Compare release-to-candidate and candidate-to-release serialization within the advertised compatibility contract; versioned new formats may legitimately be unreadable by older releases. Generate valid shared-domain inputs and malformed/adversarial cases; separately classify candidate-only API inputs and behavior newly required by the target Bot API.

Run bounded fuzzing and existing corpus replay on relevant PRs; deeper campaigns on changed hot/high-risk subsystems and scheduled runs. Save seed, minimized reproducer, baseline SHA, candidate SHA, toolchain/features, both observations and spec reference. Never mutate the tracked historical oracle or its expected results to make the candidate pass. Keep failure artifacts sanitized. A lack of observed divergences is evidence, not proof of equivalence for all inputs.

## Divergence review

Every meaningful difference gets an explicit disposition. A fuzz mismatch is a finding to investigate, not an automatic assertion that the old version is correct. Keep findings individually traceable; do not allow broad ignored prefixes or blanket exceptions.

| Classification | Required outcome |
|---|---|
| Candidate regression | Fix; add minimized regression and rerun comparison. |
| Historical bug fixed | Show reproducer on released version and candidate; cite exact contract; maintainer reviews the changed behavior; add regression against the intended semantics. |
| Intended public contract change | Obtain explicit maintainer approval, explain downstream impact, record changelog/migration and versioning implications. |
| New API / target Bot API delta | Verify against official target-version evidence; show the difference is intentional and limited to the authorized work. |
| Inherited upstream limitation | Show the same defect on release or original PR base under comparable settings; document exact scope and defer with maintainer disposition. Do not claim a failed test passed. |
| Harness/toolchain limitation | Demonstrate why observations are incomparable; repair the harness where authorized or record a blocker; never count as a compatibility pass. |
| Unexplained | Investigate; blocks readiness until classified and resolved or explicitly accepted by the maintainer. |

A divergence record contains: stable ID or issue link; package and affected contract; immutable release SHA and candidate SHA; exact inputs or API diff; old/new outcomes; classification; evidence/spec; expected behavior; maintainer decision and scope; test/fixture; version/migration impact. Approval belongs to the maintainer, not the implementing agent. Discovery during investigation may lead to an approved fix; it does not itself authorize a rewrite. A specific reviewed disposition can allow a real historical bug fix or intentional contract change without treating it as a regression.

## CI and release gate

Proposed required check: `Historical compatibility`. Fast API diff, applicable downstream builds and corpus replay on each code PR; focused differential fuzzing for affected behavior; scheduled deep runs. Independently validate the immutable per-package release baseline, retain reports, and make unresolved material divergences visible. Use existing workflow infrastructure and an approved implementation task. The gate must be protected from candidate-controlled baseline/exception changes; maintainers review those changes separately. Do not expose production credentials or elevated tokens to untrusted PR code. For a release, aggregate all reviewed deviations since the applicable released baseline and verify the planned version/migration impact.

The policies here are mandatory once adopted. This document does not claim the new CI check is already implemented, configured or passing. Until the gate is implemented, record the equivalent checks and divergence dispositions explicitly on each affected PR; inability to execute required evidence is a blocker for readiness.

## Public stability and feature behavior

Follow the [public stability policy](../../STABILITY.md) and [engineering practices](engineering-practices.md). Check additive feature behavior in an independent downstream fixture, not only the candidate's selected features. Test actual macro invocations and public facade contracts; verify the distributed artifact for package-affecting changes. Deliberate compatibility exceptions remain individually reviewed; a new release is not an excuse to forget unexplained divergences.
