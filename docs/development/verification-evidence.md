# Selecting verification evidence by invariant

**Status: proposal.** This guide helps select evidence. It does not change [repository rules](../../AGENTS.md), the [verification runbook](verification.md), or applicable required checks on the exact candidate. Keep existing obligations and assumptions unchanged. A scoped maintainer decision applies only to its named invariant and candidate; it is not precedent. Any change to acceptance rules requires separately reviewed governance.

| Invariant | Primary evidence | Boundary to record |
| --- | --- | --- |
| Pure rules, classifiers, and state transitions | Independent Lean specification; source-linked refinement from production Rust; run the applicable proof and axiom checks | Does not establish runtime adapters or effects outside the proven interface |
| Ownership, resource lifetime, and drop order | Inspect compiler MIR for actual completion and cancellation paths; instrument ordered drops and callbacks through public entry points | State the compiler, feature set and covered future states; do not infer other schedules |
| Concurrent behavior and cancellation | Deterministic production-path tests; model checking of bounded interleavings with Loom, Shuttle, or existing tools when appropriate | Report bounds and how model events correspond to implementation events |
| Parser grammar and wire behavior | Independent grammar or specification; connect it to real entry points; generate positive, negative and metamorphic cases, and use a pinned independent oracle when available | Finite conformance is not parser equivalence; self-round-trips can hide shared mistakes |
| Compatibility | Compare public observations with the immutable applicable release and PR base; add pinned upstream where relevant | Agreement is not a correctness oracle; classify intentional fixes and divergences |
| Schema and code generation | Compare semantic inventories with independent frozen sources; test coverage, constraints, preservation and deterministic output | An oracle built from the same generator's pipeline is not independent; report extraction limits |
| Atomic persistence | Specify legal transitions; check bounded histories for linearizability; exercise public calls on supported real backends | Do not infer arbitrary histories, network outcomes, or multi-step transaction guarantees |

Use several methods when the change crosses boundaries. This proposal introduces no tools, dependencies, or CI jobs. See the [testing roadmap](testing-roadmap.md) for infrastructure work and [#267](https://github.com/Mar2ianen/teloxide-fork/pull/267) for the separate defect-class regression proposal.

For every changed invariant record:

1. The claim, public observation, contract reference, and exact tested base, head, and integrated tree.
2. The method, repeatable command or job, toolchain, features, and immutable reference inputs.
3. The covered paths, bounds, assumptions, production linkage, and unverified effects.
4. A negative control where meaningful, including which assertion failed and why.
5. The result: pass, fail, blocked, skipped, or not run. Explain any maintainer disposition separately.

Revalidate affected evidence when the candidate, base, feature graph or toolchain changes. Do not present an unrelated green proof, a copied model, or a successful test run as broader evidence than it is.
