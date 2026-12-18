# Validation and evidence

[Existing quality documentation](../testing.md) and `.github/workflows/` are the operational source for actual commands, pinned tools, full feature matrix and quality schedules. Do not weaken or replace them. This runbook adds review policy.

## Platform support and testing

These are Telorite support and testing priorities, not Rust target tiers.
Coverage below describes the checked-in workflows; this policy does not change
CI or imply that unlisted CPU architectures are exercised.

| Platform | Tier | Regular CI coverage |
| --- | --- | --- |
| Linux | 1 | Primary release validation. Native tests and examples execute on x86_64 Ubuntu. |
| macOS | 2 | No regular native CI runner. |
| Windows | 2 | No regular native CI runner. |
| FreeBSD | 2 | No regular native CI runner. |
| WASM | 2 | Emscripten fixtures execute in real Workerd. For plain `wasm32-unknown-unknown`, regular CI checks portable Storage/Auth builds and runs selected Storage/Auth controls under Node; this is not full facade or Bot API HTTP runtime coverage. |

[Native CI](../../.github/workflows/ci.yml) and the
[WASM workflow](../../.github/workflows/experimental-cloudflare-tokio.yml)
cover different paths. Workerd remains a required check for relevant changes;
it does not replace primary native release validation.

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
cargo test -p telorite-core --features "full nightly" codegen -- --nocapture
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
- Use existing `cargo-nextest`, `cargo-hack`, `cargo-llvm-cov`, `cargo-mutants`, `cargo-fuzz`, property tests and historical replay. Follow existing scheduled/full mutation and fuzz workflows; do not shorten budgets or remove mutants to get green CI. Coverage is evidence, not a substitute for semantics. Semantic (hand-written, historical-defect) mutants are cataloged in [mutation-catalog.md](mutation-catalog.md); compile-rejected mutants are not evidence of test strength.
- Use independent oracles. A previous release detects divergence but is not absolute correctness authority. See [compatibility](compatibility.md).
- Reuse tracked sanitized fixtures; preserve failing seeds and minimized reproducers, do not overwrite tracked corpora during fuzz runs. Never upload secrets, bot tokens, personal chat contents or unsanitized payloads. Do not misrepresent synthetic fixtures as production observations. Live Telegram tests require explicit authorized credentials and environment, never exposed to untrusted PRs.
- Benchmark changed hot paths using existing harnesses with comparable compiler, flags, features and input. Record p50/p95 when meaningful, throughput, allocations, allocated bytes, environment, baseline/candidate SHA, raw evidence and uncertainty. No invented measurements or automatic fixed threshold without agreed variance/budget.

## Evidence and PR status

Record every relevant command, configuration and exact SHA: PASS (completed successfully), FAIL (completed with failures), BLOCKED (cannot execute or finish due to named blocker), SKIPPED (explicitly approved reason), NOT RUN (not executed). Pending/running is not PASS. Distinguish locally executed, CI-reported and independently reviewed results. Report failed check names and exact reproducer; compare identical configurations on the original base before calling a failure inherited. Do not weaken tests or hide inherited failures with `ignore`. A justified inherited limitation needs documented maintainer disposition.

For code PRs, the [Lean verification policy](verification.md) is mandatory, including maintainer-owned work for human contributors. If the necessary tools are unavailable locally, use existing pinned CI; if still unavailable, report BLOCKED. Review the final diff and exact-head check results before declaring readiness.

## Public entry points, deterministic faults and CI trust

Apply [engineering practices](engineering-practices.md): test the facade and actual public API, use existing deterministic fake transports and clocks, distinguish fake setup errors from API rejections, and exercise ambiguous delivery. Model concurrency only with appropriate existing/approved tooling; do not weaken Lean requirements. For release/package-impact changes, validate the distributed crate as described there. Review changes to CI, snapshots and test expectations as semantic changes when they affect evidence; keep untrusted validation separate from privileged publication.
