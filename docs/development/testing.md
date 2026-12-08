# Validation and evidence

[Existing quality documentation](../testing.md) and `.github/workflows/` are the operational source for actual commands, pinned tools, full feature matrix and quality schedules. Do not weaken or replace them. This runbook adds review policy.

## Fast local loop

```sh
just fmt
just lint
just test
just ci
```

`just ci` approximates local checks, not all GitHub CI. Use `rust-toolchain.toml` and existing pinned verification tooling; do not update a toolchain opportunistically.

## Required substantial-change checks

```sh
cargo fmt --all -- --check
cargo test -p teloxide-core --features "full nightly" codegen -- --nocapture
cargo test --workspace --features "full nightly"
cargo clippy --workspace --all-targets --features "full nightly" -- -D warnings
cargo check --workspace --examples --features full
cargo check --workspace --no-default-features
cargo docs
git diff --check
```

Use `--locked` when the documented pinned invocation requires it. Verify the actual exact-head CI: stable, beta, pinned nightly, MSRV, unit/integration/doc tests, examples, no-default-features, rustdoc, clippy with warnings denied and format checks. Preserve all existing downstream, deep-quality and formal gates. Run relevant feature combinations, including downstream feature unification for wire changes (`serde_json/arbitrary_precision`, `preserve_order` and combination when applicable). Do not globally disable a feature or change dependency resolution to hide a failure.

## Test design

- Minimized reproducer on the original base; then focused regression on the candidate. Verify the old failure and intended new behavior. Assert observable invariants, not implementation details or just absence of crashes.
- Exercise malformed inputs, ordering, numeric boundaries, resource limits, cancellation, concurrent paths, retries, multipart transport and downstream consumers as appropriate.
- Use existing `cargo-nextest`, `cargo-hack`, `cargo-llvm-cov`, `cargo-mutants`, `cargo-fuzz`, property tests and historical replay. Follow existing scheduled/full mutation and fuzz workflows; do not shorten budgets or remove mutants to get green CI. Coverage is evidence, not a substitute for semantics.
- Use independent oracles. A previous release detects divergence but is not absolute correctness authority. See [compatibility](compatibility.md).
- Reuse tracked sanitized fixtures; preserve failing seeds and minimized reproducers, do not overwrite tracked corpora during fuzz runs. Never upload secrets, bot tokens, personal chat contents or unsanitized payloads. Do not misrepresent synthetic fixtures as production observations. Live Telegram tests require explicit authorized credentials and environment, never exposed to untrusted PRs.
- Benchmark changed hot paths using existing harnesses with comparable compiler, flags, features and input. Record p50/p95 when meaningful, throughput, allocations, allocated bytes, environment, baseline/candidate SHA, raw evidence and uncertainty. No invented measurements or automatic fixed threshold without agreed variance/budget.

## Class-level regression evidence

For agent-assisted bug fixes, a regression test must establish the violated invariant over a meaningful domain, not merely pin the triggering input. Keep the minimized reproducer as a named case. A unit test is sufficient if it exhaustively or meaningfully exercises the relevant class; the test's location or framework does not determine its strength.

| Defect class | Preferred evidence |
| --- | --- |
| Small finite domains, literals, numeric boundaries | Exhaustive enumeration when feasible; otherwise deterministic boundary partitions and generated values. Derive expected results from the contract, not the implementation. |
| Wire types, optional fields, variant selection | Generated valid fixtures and explicit wire-shape assertions; distinguish omission, null, default and explicit values where relevant. Check the relevant formats and feature configurations. |
| Parsers, rendering, Unicode | Property-based and metamorphic tests, plus a pinned independent oracle where applicable. Compare semantic results, not just absence of panics or self-round-trip. |
| Macros and public type interfaces | Parameterized compile-pass/fail and public downstream behavior fixtures. Verify the intended diagnostic for negative cases. |
| Stateful behavior | Bounded deterministic state/operation sequences with an independent expectation for each observable result. Use existing mock transports, clocks and synchronization where appropriate. |
| Code generation | Independent specification fixtures and targeted mutation controls; retain historical defects as acceptance cases for replacement tooling. Do not add a competing generator or extend retiring tooling merely to satisfy this rule. |
| Performance regressions | Comparable measurements across meaningful input sizes and shapes, reporting uncertainty and relevant resource costs. |

Extend a canonical existing harness before introducing a new one. Use the existing fuzz and mutation infrastructure where appropriate; keep deterministic regression cases replayable independently of long-running campaigns. Do not prescribe a universal iteration count, treat coverage or mutation score as proof, or require new dependencies without approval.

For each fix, record:
- the invariant, defect class, domain and why the test addresses that class;
- minimized original reproducer and named class-level checks;
- oracle/expected behavior and relevant feature or configuration coverage;
- immutable original base, candidate and applicable release, exact commands and observed results;
- negative control where useful to establish sensitivity to a meaningful violation;
- uncovered partitions, oracle limitations, and the formal-verification boundary.

A self-round-trip can conceal mutually incorrect serialization and deserialization. A green run against a mock or previous release alone does not establish specification correctness. A negative control should fail for the intended invariant rather than an unrelated compilation or setup failure.

If the broader class cannot reasonably be exercised, record the attempted alternatives and obtain explicit maintainer disposition before readiness. Reuse existing CI schedules and measured budgets; no self-granted exemption or change to Lean requirements, historical baselines or existing gates.

## Evidence and PR status

Record every relevant command, configuration and exact SHA: PASS (completed successfully), FAIL (completed with failures), BLOCKED (cannot execute or finish due to named blocker), SKIPPED (explicitly approved reason), NOT RUN (not executed). Pending/running is not PASS. Distinguish locally executed, CI-reported and independently reviewed results. Report failed check names and exact reproducer; compare identical configurations on the original base before calling a failure inherited. Do not weaken tests or hide inherited failures with `ignore`. A justified inherited limitation needs documented maintainer disposition.

For code PRs, the [Lean verification policy](verification.md) is mandatory, including maintainer-owned work for human contributors. If the necessary tools are unavailable locally, use existing pinned CI; if still unavailable, report BLOCKED. Review the final diff and exact-head check results before declaring readiness.

## Public entry points, deterministic faults and CI trust

Apply [engineering practices](engineering-practices.md): test the facade and actual public API, use existing deterministic fake transports and clocks, distinguish fake setup errors from API rejections, and exercise ambiguous delivery. Model concurrency only with appropriate existing/approved tooling; do not weaken Lean requirements. For release/package-impact changes, validate the distributed crate as described there. Review changes to CI, snapshots and test expectations as semantic changes when they affect evidence; keep untrusted validation separate from privileged publication.
