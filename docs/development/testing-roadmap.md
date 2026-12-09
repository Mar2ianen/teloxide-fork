# Testing infrastructure roadmap

Status: maintainer-requested proposal; implementation, new dependencies, CI gate changes and release scope require separate review. This is a delivery plan for existing [testing](testing.md), [compatibility](compatibility.md), [engineering practices](engineering-practices.md) and [verification](verification.md) requirements, not a replacement for them.

Inventory reference: next at `764f7cdca786f6834c81c9d196705ae3b8973c22`. Existing workflows include deep-testing, downstream-compat, entity-tdlib-oracle, mutation-gamma and utf16-verification. Existing fuzz targets cover updates, message entity UTF-16 and bot info/rich content; the compatibility runbook already specifies historical differential testing. The inventory is static, not evidence that these jobs passed or that all proposed scenarios are absent. Check the latest tree and open work before implementation.

## P0: historical differential wire corpus

- [ ] Extend existing fuzz/property and downstream infrastructure with small version-specific public API adapters, independently built in disposable worktrees. Select immutable published per-crate release SHAs per the compatibility runbook. Do not copy production decoders or invent another fuzz framework.
- [ ] Begin with shared-domain Update/Message wire fixtures, optional fields, variant selection, integer precision, unknown fields and malformed input policy. Extend to normalized request JSON and multipart attachment relationship checks.
- [ ] Feed identical corpus bytes/seeds to release and candidate; capture acceptance/rejection, typed outcomes, relevant public getters, error class and promised serialization/preservation. Preserve absent versus null, significant order, duplicate-key policy, numeric precision and raw payload where contractual.
- [ ] For each material mismatch, retain minimized sanitized fixture, release/candidate SHAs, toolchain/features, observations and official contract evidence; distinguish historical fixes, candidate regressions, intended breaks, new API and harness limits. Never treat release behavior as the correctness oracle.
- [ ] Demonstrate the harness against at least one independently established historical regression and one deliberately altered test fixture that it rejects. Run bounded corpus replay on relevant PRs and propose deeper scheduled runs with measured budgets; do not make a new required gate without approval.

## P0: systematic deterministic lifecycle fault injection

- [ ] Inventory existing fake HTTP/transport, Tokio paused-clock, synchronization and stateful integration tests before introducing helpers. Use a small table of stage/outcome cases per subsystem, not a new general emulator.
- [ ] Outbound and drafter: cancellation before admission, after grant and during request; shutdown with queued/in-flight work; response loss with ambiguous delivery; retry-after and terminal cleanup. Check permit/lane accounting, delivery certainty, bounded pending work and absence of unintended duplicate external effects. Coordinate with #261, #262 and #263.
- [ ] Dispatcher and update listeners: cancellation and shutdown with admitted/running work; handler or observer failure according to the existing public contract; listener restart; acknowledgement and backpressure. Do not assume restart, redelivery or exactly-once behavior unless the contract guarantees it.
- [ ] Use deterministic synchronization and clocks where supported; no real sleeps as correctness evidence. Assert outward requests/events and resulting state, not just termination. Preserve failing schedule/seed and use bounded timeouts.
- [ ] For changed pure production policies use existing source-linked Lean obligations; explicitly separate runtime integration evidence from proof. No alternate proof implementation or self-granted waiver.

## P0: adversarial feature unification

- [ ] Extend the existing downstream fixture approach with two consumers in one dependency graph: consumer A exercises existing public behavior with the baseline feature selection; consumer B independently opts into additional supported features. Build and execute A in isolated and unified configurations; verify the actual feature graph with cargo tree -e features.
- [ ] Start with serde_json arbitrary_precision, preserve_order and their supported combination; then facade rich-text, drafter and optional outbound/adaptor features where applicable. Outbound is already built into core; its empty compatibility feature is not a separate scheduler toggle.
- [ ] Compare meaningful public observations (wire output, selected variants, errors, request/transport behavior and default activation). Allow explicitly documented feature effects; do not require intentionally different configurations to behave identically.
- [ ] Keep baseline/candidate builds separate from the intentional unification experiment. Test supported feature combinations and MSRV where applicable. Record actual resolved graphs and exact fixture commands; do not disable transitive features to mask failures.

## P1: mutation coverage by semantic risk

- [ ] Extend existing cargo-mutants and cargo-gamma work rather than replacing it. Select small high-value targets: requester forwarding, scheduler admission/accounting, drafter terminal cleanup, and cancellation-sensitive ownership.
- [ ] Classify killed, surviving, equivalent, unviable and timed-out mutants; report exact commands, target scope and runtime. Investigate survivors against observable contracts; do not increase the score by deleting meaningful mutants or weakening checks.
- [ ] Use measured CI budgets and existing scheduled/release infrastructure. A mutation score is not a formal proof or a guarantee of runtime behavior.

## P1: narrowly scoped live contract checks

- [ ] Keep offline fake tests authoritative only for their declared modeled scope. Evaluate a manually triggered, separately trusted job using explicitly authorized isolated test credentials and resources; no secrets on untrusted PRs, no production chats, no unsanitized artifacts.
- [ ] Start with read-only public contract observations; add stateful draft/widget scenarios only after explicit approval and with cleanup and bounded requests. Record server environment, observation date, applicable documented API version and known feature availability; do not claim a public endpoint is pinned to a server version merely because the fixture is pinned.
- [ ] Distinguish environment failure/unsupported capability from actual contract drift. Live observations complement the official documentation and frozen schema evidence, not replace reproducible offline regression tests.

## P0: issue and finding classification

The inventory found only GitHub's nine default labels; many recent issues had no labels. Introduce a compact multi-axis taxonomy instead of interpreting open issue count as defect count. Preserve existing labels and distinguish a proposal/test gap from a confirmed defect.

| Axis | Proposed labels | Rule |
| --- | --- | --- |
| Provenance | `origin: upstream`, `origin: fork`, `origin: api-change`, `origin: unknown` | One per classified finding; upstream requires evidence on an identified upstream revision, not merely an old file or a maintainer assertion. |
| Work type | existing `bug`, `enhancement`, `documentation`, plus `type: test-gap`, `type: refactor`, `type: tracking` | Primary work type; a missing test alone is not a confirmed bug. |
| Subsystem | `area: wire`, `area: codegen`, `area: types`, `area: macros`, `area: render`, `area: outbound`, `area: drafter`, `area: dispatching`, `area: listeners`, `area: storage`, `area: formal`, `area: ci` | One or more affected owners; extend only when useful. |
| Evidence | `evidence: confirmed`, `evidence: unconfirmed` | One per alleged defect once triaged. Confirm with a reproducible test or conclusive source comparison, and record the exact revision and evidence link. |
| Disposition | `finding: historical`, `finding: regression`, `finding: intended-change` | Optional, based on immutable release/candidate observations; independent of origin and evidence. |
| Priority | `priority: P0`, `priority: P1`, `priority: P2`, `priority: P3` | Optional maintainer-approved urgency; not inferred from issue count or origin. |

Provenance and regression are orthogonal: an upstream-origin bug can be historical, and a fork-origin bug can be historical relative to the current candidate. A newly discovered old bug is not a new regression. An API delta is not automatically a bug. For work with no meaningful defect provenance (e.g. a feature proposal), omit origin rather than invent one.

- [ ] Create reviewed repository labels with consistent colors by axis and concise descriptions; retain existing community labels.
- [ ] Backfill in small reviewed batches, beginning with open issues. Use issue body, reproduction, linked PRs and exact upstream/release/base SHAs. If evidence is insufficient, assign unknown/unconfirmed rather than guessing. Preserve existing labels; never mass-close or reassign work.
- [ ] Record linked reproduction or source evidence when setting upstream or regression provenance. Classify issues independently of the PR which implements their fix. Apply area/work labels to PRs where useful.
- [ ] Example pilot: #261 is a drafter deadline-correctness finding (static evidence; runtime reproduction pending); #262 and #263 are drafter refactors, not three separate confirmed bugs. #250 is a codegen test-gap task. Verify each origin against evidence before assigning it.
- [ ] Add a short triage guide with saved GitHub filter examples: confirmed inherited defects (`is:issue is:open label:bug label:"origin: upstream" label:"evidence: confirmed"`), fork regressions, test gaps, and tracking proposals. Include an explicit unknown/unclassified bucket in reports; count issues once per category, not once per overlapping area label.
- [ ] Use existing labels/search and artifacts for a per-release findings summary. Record immutable baseline and candidate, classification, disposition, evidence and linked fix. Do not equate discovered defects with introduced defects or closure with demonstrated correctness.

No label automation, privileged workflow or mass reclassification is authorized by this planning document alone. Review the taxonomy first, then apply labels and backfill with maintainer approval.

## Coordination and evidence

- Existing formal extraction covers more than UTF-16; extend proof domains only where a specific invariant and supported source-linked boundary are identified. Do not present the entire parser, scheduler or dispatcher as proved.
- Reuse the new codegen effort and existing frozen-source audit; do not start a parallel schema pipeline. Coordinate schema mutation/regression fixtures with #238 and #250.
- Optional lightweight findings summary: count individually classified regressions, historical bugs and intended changes by subsystem and baseline. Prefer existing issue metadata and test artifacts over a new service; raw issue count is not a quality metric.
- Each implementation PR should record exact base/head, evidence for the claimed gap, commands/outcomes, proof boundary, reproducible regression fixtures and cost. Preserve all existing checks, historical baselines and proof assumptions. Review proposed CI costs before adoption; do not lower existing budgets to make room.
