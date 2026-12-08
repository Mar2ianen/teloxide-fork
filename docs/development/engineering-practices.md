# Engineering practices: external precedents and local decisions

These are Teloxide-specific requirements supplementing the root and local AGENTS.md files, not a claim that the referenced projects use Lean or that their policies apply verbatim here. Use existing infrastructure; proposed new tools require explicit approval. The links are rationale, not dependencies or authorities over Telegram's specification. Reviewed 2026-12-01.

## Contract-first changes and public API

- An externally observable invariant must have a test through its public entry point, including facade reexports where relevant. Internal helper tests and Lean proofs complement but cannot substitute for end-to-end evidence. Public examples should compile as doctests or existing example targets; do not make real network calls in ordinary doctests.
- When a change introduces a public contract, review its future extensibility before stabilizing it: constructibility, exhaustive matches, trait bounds/auto-traits, reexports, names and feature gates. Prefer appropriate private fields, constructors or `#[non_exhaustive]` on genuinely new evolving types; do not retrofit these onto published types without reviewing the resulting source incompatibility. Seal traits only if downstream implementations are intentionally unsupported. Do not blanket-seal or over-abstract APIs.
- Separate official Bot API evolution from framework changes. Keep compatibility aliases and deprecation/migration documentation where feasible, with a specific removal policy approved by the maintainer. Never claim that a Telegram-side break automatically authorizes a Rust-side break. See [historical compatibility](compatibility.md) and [public stability policy](../../STABILITY.md).
- Document feature-gated behavior, error conditions, cancellation, ordering and side effects when part of an exposed contract. Avoid new promises for behavior the implementation cannot guarantee.

## Cargo feature isolation and shipping artifacts

- Existing behavior must not silently change when an unrelated consumer unifies an additional Cargo feature into the same crate. New optional features should normally expose capabilities without automatically activating new runtime policy; preserve explicitly documented existing feature semantics. Any deliberate exception requires contract review. For example, test a downstream fixture where a separate dependency enables `serde_json/arbitrary_precision` or `preserve_order`; do not test only the convenient feature selection. Feature additions must not silently change request formats, delivery semantics, logging of secrets, TLS policy or default resource consumption.
- Test supported configurations, not blindly `--all-features` if the combination is invalid. Check default/no-default, affected feature combinations, documented mutually exclusive features and forwarding across crates, with existing MSRV policy. Inspect `cargo tree -e features` to explain surprising unification. Distinguish a known upstream limitation from a candidate regression using both release and original base where necessary.
- A workspace/path-dependency build is not sufficient release evidence. Inspect `cargo package --list -p <crate>` and perform the existing package preflight/verification with the actual publishable dependency graph; validate the extracted artifact and normalized manifest, or document exactly why an unreleased sibling prevents the full build. Do not publish, add temporary replacement crates or disable verification to obtain green status. Verify installable examples and absence of local-only generated data, sensitive fixtures or accidental proof/toolchain runtime dependencies. Respect independently versioned crates and existing release procedure.

## Integration tests and fault injection

Reuse existing local HTTP/request fixtures, fake transports, test clocks, database integration and downstream harnesses. Prefer scripted, minimal stateful scenarios over a new full Telegram emulator. A reusable simulated server or public testing toolkit is a separate architecture task; propose it only with a demonstrated gap. Never use another Bot API library as the sole oracle; versions, defaults and malformed-input contracts differ.

- A test should assert both the outward action and its state consequence, not only that a handler ran: correct method and arguments, accepted/rejected response, message/draft/offset/storage effect, error category and absence of unexpected additional requests.
- Distinguish a test setup error or unsupported simulated behavior from a modeled Telegram rejection. Do not let a catch-all successful fake response or `None` default silently satisfy an unimplemented case. Define the fake's supported scope explicitly.
- Inject response delay, timeout, lost response after a possible committed side effect, malformed response, 429 with `retry_after`, transport failure and cancellation at relevant boundaries. Do not demand identical handling for known rejection and ambiguous delivery. Reuse existing classifiers; do not add a competing retry layer.
- For stateful code use a controllable clock where already supported (Tokio test-util paused time for Tokio timers), explicit synchronization and bounded timeouts. Avoid real sleeps as correctness evidence or merely raising test timeouts to hide races. Tokio virtual time does not control every OS thread or external clock.
- For concurrency-sensitive changes, model interleavings with existing tools; consider bounded Loom tests or Miri in a separately authorized dev-tool task where they can exercise the affected path. A Loom model covers only instrumented operations and bounds; Miri checks exercised code, not all possible behavior. Neither substitutes for Lean or real integration tests.

## Test-oracle integrity and reviewability

- For fixes, demonstrate the regression against the applicable released contract and/or original PR base, then the intended result on candidate. Protect historical fixtures and proof specifications; do not let normalization erase a meaningful difference. In snapshot/UI tests review the actual changed diagnostic/observable contract before accepting a new expectation; never blindly bless all outputs.
- Keep functional changes distinct from mechanical formatting, generated output, dependency updates and governance changes when reviewable. Preserve atomicity and buildability of commits where practical. Do not split a coupled invariant across incomplete PRs without an approved migration plan. Use draft PRs for incomplete work only when authorized; a draft is not proof-complete or merge-ready.
- A human submitting a contribution must be able to explain material changes, trade-offs and limitations, including agent-assisted work. Agents supply precise source paths, minimized evidence and actionable findings; do not paste unreviewed lengthy transcripts or claim that an automated review is maintainer approval. Translation and ordinary human assistance remain welcome.

## CI and release trust boundaries

- Privileged workflows must not execute untrusted PR code with repository write tokens, secrets, release credentials or inherited privileged artifacts. Use least privilege, read-only untrusted validation, and separate trusted release/approval steps. Treat PR titles, comments, filenames, artifacts and workflow outputs as untrusted data; avoid interpolating them as shell code. Pin third-party actions to reviewed immutable SHAs when adding or modifying them, following the repository's workflow policy. Do not introduce broad workflow changes under an unrelated task.
- A proposed governance or compatibility gate must be controlled by trusted policy, not solely by the candidate under evaluation. Protect gate definitions, baseline selection, proof assumptions and exception dispositions; validate exact candidate SHAs and fail visibly on missing evidence. No automatic self-approval, auto-merge or publishing from an agent task.

## Sources and adaptations

| Source | Practice adapted here |
|---|---|
| [aiogram agent instructions](https://github.com/aiogram/aiogram/blob/dev-3.x/AGENTS.md) | Recurring review findings as rules; codegen provenance, scoped validation |
| [aiogram testing](https://docs.aiogram.dev/en/v3.34.0/dispatcher/testing.html) | Stateful fake Telegram, test setup errors distinct from modeled rejections |
| [python-telegram-bot stability policy](https://docs.python-telegram-bot.org/en/stable/stability_policy.html) | Separate upstream API evolution, deprecation, release compatibility |
| [grammY runner](https://grammy.dev/plugins/runner) and [reliability](https://grammy.dev/advanced/reliability) | Ordering by conflicting keys; explicit delivery boundaries |
| [grammY auto-retry options](https://grammy.dev/ref/auto-retry/autoretryoptions) | Explicit retry policy; Teloxide retains its stricter ambiguous-delivery rule |
| [Telegraf types](https://github.com/telegraf/types) | Explicit type-layer boundary; no proposal to create a new crate |
| [Tokio contributing tests](https://github.com/tokio-rs/tokio/blob/master/docs/contributing/pull-requests.md), [paused time](https://docs.rs/tokio/latest/tokio/time/fn.pause.html) | Public API tests, model-based concurrency checks, deterministic timing |
| [rustls contributing](https://github.com/rustls/rustls/blob/main/CONTRIBUTING.md) | Additive feature behavior, public API-level tests and contributor accountability |
| [Rust UI tests](https://rustc-dev-guide.rust-lang.org/tests/ui.html), [trybuild](https://docs.rs/trybuild/) | Positive/negative compilation tests and deliberate diagnostic snapshot review |
| [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/future-proofing.html), [Cargo SemVer](https://doc.rust-lang.org/cargo/reference/semver.html) | Future-proof API design and source-compatibility review |
| [Cargo package](https://doc.rust-lang.org/cargo/commands/cargo-package.html) | Validate distributed artifact rather than workspace only |
| [GitHub Actions secure use](https://docs.github.com/en/actions/reference/security/secure-use) | Trust separation, least privilege and immutable actions |

These policies do not install tools, implement a simulator, change existing Cargo features, or enable new CI checks by themselves. Such changes require a separate approved task. Existing gates remain in force.
