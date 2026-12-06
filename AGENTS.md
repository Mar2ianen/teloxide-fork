# AGENTS.md

Mandatory repository-wide rules for coding agents. Nested instructions may strengthen, but never weaken, these rules. Read the applicable runbooks before editing. The maintainer authorizes scope; passing tests do not confer authority.

## Authority and scope

- Implement only the authorized task. Make ordinary local engineering decisions independently; obtain prior approval for new subsystems, architectural rewrites, dependency changes, or contract changes beyond that task.
- Permission to investigate, edit, commit, push, open a PR, merge, close, delete, force-push, tag, publish, or deploy is action-specific. Never infer one from another. Never merge, close, delete, force-push, tag, publish, or deploy without explicit permission.
- Continue the existing branch, worktree and PR when instructed. Do not disturb unrelated work or rewrite others' history. Do not modify governance, CI gates, historical baselines or proof assumptions to authorize or green your own work.
- If requirements conflict, stop the affected part, preserve authorized work, and present a minimal reproducer, existing alternatives and the trade-offs. Do not expand scope silently. A subsequent report is not prior approval.

## Engineering and ownership

- Inspect actual production sources, call sites, contracts and dependency APIs before implementing. Prefer the smallest correct change.
- Reuse the standard library, existing repository code and supported dependency APIs. Do not reinvent general-purpose parsers, tokenizers, serializers, cryptographic primitives, protocol stacks, caches, runtimes, schedulers or equivalent infrastructure without explicit approval. Calling a replacement a helper does not exempt it.
- One canonical owner per implementation and invariant. Fix shared primitives in their owning library; do not copy, vendor or fork them into downstream projects without approval. Genericness alone does not justify a separate crate.
- Avoid speculative abstraction, extra caching, unnecessary layers and redundant representations. Preserve low-level capabilities while providing ergonomic interfaces.
- An upstream defect does not authorize replacing a dependency. Reproduce against the original baseline; use a narrow public-API workaround if authorized, otherwise document inherited defects and defer them. Never treat private dependency internals as a stable interface.
- Changes to dependency identities, versions, features or lock resolution beyond the task require prior approval. Explain unavoidable lockfile changes. No hidden dependency substitutions.

## Performance, safety and correctness

- Avoid needless allocations, copies, buffering, locking and repeated work. Enforce resource limits before materialization; bound queues, retries, recursion and concurrency.
- Preserve ordering, cancellation, delivery and shutdown semantics. Do not retry externally visible operations after ambiguous outcomes without safe idempotency.
- Measure performance-sensitive changes against an immutable baseline; report latency, throughput and resource costs. Do not claim optimization without measurements.
- Keep private payloads, credentials and secrets out of logs, fixtures and CI artifacts. Never expose production credentials to untrusted PR code.
- Official Telegram documentation for the exact target version is authoritative. Local schemas and generated output are not independent coverage evidence.
- Preserve public contracts, supported wire semantics, unknown data where promised, and numeric ranges. Handle malformed/ambiguous inputs explicitly. Trace multipart attachment ownership end to end.
- Change generators or their source schemas, not generated output alone. Follow [CODE_STYLE.md](CODE_STYLE.md).

## Repository workflow

- Before edits, inspect git status, worktree, branch, remote refs, existing PR, applicable instructions and immutable release tags. Never assume a SHA or version from a prior conversation is current.
- `next` integrates ordinary changes; `master` is the release line. Normal PRs target `next`; release, explicitly authorized hotfix and governance PRs target `master`.
- Before new feature work, verify release and governance reconciliation. Follow the [release runbook](docs/development/release.md); package versions are independent and published tags immutable.
- Do not switch branches or start a new branch just because a task begins. Open draft PRs by default if PR creation is authorized.
- Read-only review does not authorize source edits or GitHub mutations.

## Validation and historical compatibility

- Add a reproducer for defects before fixing them when practical. Test semantics, boundary cases, negative cases and integration invariants, not merely compilation or absence of panics.
- Use existing property, fuzz, mutation, integration and differential tools as appropriate. Independent references must not be changed by the implementation under test.
- Compare public API and observable behavior with the latest applicable published release of each affected crate, resolved to an immutable SHA. Use the PR base additionally to attribute regressions and inherited failures, not as a substitute for the release baseline.
- Every material divergence requires analysis: regression, intended fix, authorized API change, new API, or harness limitation. The old release is evidence, not absolute truth. Unexplained or unauthorized contract changes block readiness.
- Do not weaken assertions, disable tests, add broad lint allowances, hide failures, regenerate expectations or move baselines to get green CI. Preserve separately recorded upstream failures without masking new ones.
- Follow [compatibility](docs/development/compatibility.md) and [validation](docs/development/testing.md) runbooks. Use existing infrastructure and pinned tools.
- Test changed public contracts through public entry points. Additional Cargo features must not silently change existing behavior through feature unification; review deliberate exceptions. See [engineering practices](docs/development/engineering-practices.md).

## Mandatory Lean verification

- Agents must provide Lean formal-verification evidence for every production-code change before declaring it ready. Formalize changed semantic invariants or prove preservation of existing ones; use source-linked Aeneas extraction where supported. No self-granted exemption.
- Every agent code PR must run the applicable formal gate on the exact candidate. Non-semantic changes must identify the unchanged proof boundary; unsupported extraction, unavailable tools or an unmodelled semantic change are blockers, not proof.
- Do not invent infrastructure to satisfy a proof requirement. If existing formal tooling cannot express the necessary guarantee, report the smallest unsupported boundary and request a maintainer decision. Separate pure policy from external effects only within approved scope.
- Never use `sorry`, `admit`, unapproved axioms, copied production models, weakened specifications or stale generated artifacts as evidence.
- Human contributors may submit ordinary code without writing Lean. The maintainer owns the missing proof work and final formal gate before merge; the verification requirement is not waived. Disclose material agent-generated production changes; they follow the agent rule.
- Follow [formal verification](docs/development/verification.md). A green Rust test suite is not a Lean proof.

## Evidence and completion

- Review the final diff, changed contracts, dependencies, generated files and exact-head CI before claiming readiness.
- Report branch, base SHA, head SHA, PR state, scope, changed public behavior, historical divergences and verification boundary. Record commands and outcomes as PASS / FAIL / BLOCKED / SKIPPED / NOT RUN; distinguish local, CI and unverified evidence.
- A failure is not inherited until demonstrated on the original baseline with comparable configuration. A pending check is not a pass. A proof of a model is not a proof of code outside its stated refinement boundary.
- Do not claim completion with unresolved required checks, regressions or unauthorized scope. Record follow-ups separately. Do not merge on green CI alone.

## Required runbooks and local ownership

- Before changing any path, read root, all applicable ancestor `AGENTS.md` files, and instructions for affected subsystem owners/callers even when no file there is edited. Do not assume a client discovers nested instructions automatically. Local instructions add constraints; they cannot waive root requirements or grant extra authority. See the [ownership map](docs/development/repository-map.md#local-instructions-and-ownership).

- [Release and governance](docs/development/release.md): branch operations, release, versioning and governance.
- [Bot API and codegen](docs/development/bot-api.md): API audit, schemas, generation, request signatures.
- [Wire correctness](docs/development/wire.md): serialization, transport, rich content.
- [Validation](docs/development/testing.md): commands, feature matrix, evidence.
- [Historical compatibility](docs/development/compatibility.md): API diff, differential fuzzing and divergence review.
- [Formal verification](docs/development/verification.md): Lean, Aeneas, human/agent obligations.
- [Repository map](docs/development/repository-map.md): canonical paths and existing tooling.
- [Engineering practices](docs/development/engineering-practices.md): public contracts, additive features, integration/fault tests, packaging and CI trust.

These policies govern agent work even when a legacy document suggests a different workflow.
