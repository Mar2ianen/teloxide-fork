# Repository map

| Path | Responsibility |
|---|---|
| `crates/teloxide-core/schema.ron` | Handwritten method schema, codegen source |
| `crates/teloxide-core/custom_v2.json` | Independent local consistency mirror, not external API oracle |
| `crates/teloxide-core/src/codegen/` | Schema parsing, patching, checks and generators |
| `crates/teloxide-core/src/payloads/` | Generated payloads and generation integration |
| `crates/teloxide-core/src/requests/` | Requester traits, request types, adaptor fan-out |
| `crates/teloxide-core/src/types/` | Telegram objects, enums, IDs, Serde and media traversal |
| `crates/teloxide-core/src/serde_multipart/` | Multipart construction and wire tests |
| `crates/teloxide-renderer/src/render/` | HTML and MarkdownV2 rendering |
| `crates/teloxide-core/lean/` | Generated Aeneas model, specifications and proofs |
| `verification/utf16/` | Isolated source-linked extraction workspace and Lean oracle |
| `fuzz/`, `benchmarks/`, `scripts/` | Existing fuzz/benchmark/check infrastructure |
| `.github/workflows/` | Authoritative CI; includes ci.yml, utf16-verification.yml and experimental-cloudflare-tokio.yml |
| `experiments/cloudflare-tokio/`, `workers-starter/` | Cloudflare Workers experiment probes and production-shaped starter (isolated workspaces, patched Tokio) |
| `downstream.toml` | Existing downstream compatibility configuration |
| `Justfile`, `rust-toolchain.toml` | Local recipes and pinned default toolchain |
| `docs/testing.md` | Detailed operational quality and verification instructions |
| `CODE_STYLE.md` | Rust style |
| `CONTRIBUTING.md`, `RELEASE_PROCEDURE.md` | Contributor and release guidance |

Confirm paths, versions and applicability on the actual task revision. Do not move ownership or duplicate these implementations without approval.

## Local instructions and ownership

The root rules are mandatory for all paths. Read ancestor instructions and the owning subsystem policy whenever changing a cross-boundary contract, even if only a caller changes. All links below point to canonical local policies; their rules supplement the global runbooks. No policy in this tree authorizes otherwise prohibited work.

| Owner | Local instructions |
|---|---|
| Bot API and transport | [`crates/teloxide-core/AGENTS.md`](../../crates/teloxide-core/AGENTS.md) |
| Application framework | [`crates/teloxide/AGENTS.md`](../../crates/teloxide/AGENTS.md) |
| Procedural macros | [`crates/teloxide-macros/AGENTS.md`](../../crates/teloxide-macros/AGENTS.md) |
| Types and wire decoding | [`crates/teloxide-core/src/types/AGENTS.md`](../../crates/teloxide-core/src/types/AGENTS.md) |
| HTTP transport | [`crates/teloxide-core/src/net/AGENTS.md`](../../crates/teloxide-core/src/net/AGENTS.md) |
| Outbound delivery | [`crates/teloxide-core/src/outbound/AGENTS.md`](../../crates/teloxide-core/src/outbound/AGENTS.md) |
| Bot API codegen | [`crates/teloxide-core/src/codegen/AGENTS.md`](../../crates/teloxide-core/src/codegen/AGENTS.md) |
| Multipart encoding | [`crates/teloxide-core/src/serde_multipart/AGENTS.md`](../../crates/teloxide-core/src/serde_multipart/AGENTS.md) |
| Update listeners | [`crates/teloxide/src/update_listeners/AGENTS.md`](../../crates/teloxide/src/update_listeners/AGENTS.md) |
| Dispatcher and filters | [`crates/teloxide/src/dispatching/AGENTS.md`](../../crates/teloxide/src/dispatching/AGENTS.md) |
| Dialogue storage | [`crates/teloxide/src/dispatching/dialogue/AGENTS.md`](../../crates/teloxide/src/dispatching/dialogue/AGENTS.md) |
| Drafter | [`crates/teloxide/src/drafter/AGENTS.md`](../../crates/teloxide/src/drafter/AGENTS.md) |
| Rich-text rendering | [`crates/teloxide-renderer/src/render/AGENTS.md`](../../crates/teloxide-renderer/src/render/AGENTS.md) |
| Lean specs and proofs | [`crates/teloxide-core/lean/AGENTS.md`](../../crates/teloxide-core/lean/AGENTS.md) |
| Verification infrastructure | [`verification/AGENTS.md`](../../verification/AGENTS.md) |
| Fuzzing and historical regression | [`fuzz/AGENTS.md`](../../fuzz/AGENTS.md) |

There are three published workspace crates plus `teloxide-renderer`, newly extracted and not yet published. Verification and fuzzing are auxiliary workspaces/tools, not additional production crates. The dependency direction is `teloxide -> teloxide-renderer -> teloxide-core`, `teloxide -> teloxide-core`, and optionally `teloxide -> teloxide-macros`; core, macros and renderer must not acquire a reverse runtime dependency on the framework. Macro expansion may refer to the public framework API, which is tested downstream. Application-specific behavior remains in downstream applications.

Keep leaf policy files small. Add a new local file only when a distinct ownership boundary justifies different rules; otherwise extend the owning crate policy or shared runbook. Do not duplicate universal rules. When moving a subsystem, review its policy and cross-references in the same authorized change.
