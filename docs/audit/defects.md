# Defect registry

Status flow: `open` → `triaged` → `fixed` (with reproducer + tests + Lean
evidence per root AGENTS.md) | `registered` (documented, deferred with
justification) | `wontfix` (documented rationale). Severity is assigned by
the discovering batch and confirmed by coordinator review. No defect is
recorded without `file:line` evidence. Aggregation from batch reports
B1–B9 is in progress.

| ID | Severity | Batch | Evidence | Summary | Status |
|---|---|---|---|---|---|
| B9-D01 | high | B9 | utf16-verification.yml; batch B9 | Formal gate proves only the existing 41 obligations; new unmodelled semantics pass green — AGENTS.md rule not mechanically enforced | open |
| B9-D02 | medium | B9 | .github/workflows/ci.yml:49-52 | `ci-pass` aggregate excludes formal/deep/async jobs; branch-protection dependence unknown | open |
| B9-D03 | medium | B9 | entity-tdlib-oracle.yml, experimental-cloudflare-tokio.yml:5-6, statistics-ci.yml | Path filters silently skip relevant jobs (renderer/storage changes) | open |
| B9-D04 | medium | B9 | deep-testing.yml:37-38,71,109,146,181,207 | Floating tool/toolchain/image versions undermine reproducibility | open |
| B9-D05 | medium | B9 | all workflows (`runs-on: ubuntu-*`) | Linux-only testing; wasm/emscripten/workerd rest on one experimental job | open |
| B9-D06 | medium | B9 | deep-testing.yml:88,127,160,209-232 | Mutation/fuzz depth advisory on `next` PRs; fuzz budgets 20–60s only | open |
| B9-D07 | low | B9 | .github/workflows/ci.yml:202-205 | MSRV downgrade step is a no-op (`exit 0`) under a comment promising downgrades | open |
| B9-D08 | medium | B9 | AxiomAudit.lean:31-45; check_utf16_formal_gate.sh | Hard-coded audited-module list; semantic-drift scenarios cover only 5 of 27 helpers | open |
| B9-D09 | low | B9 | docs/testing.md:171,286-291 | Stale verification counts ("six refinements", 58 theorems vs actual 41/134) | open |
| B9-D10 | low | B9 | Justfile:23; scripts/ | `just ci` overclaims coverage; several scripts have no CI caller, undocumented | open |
| B9-D11 | low | B9 | crates/teloxide/tests/postgres.rs:25-31 | Service tests silently ignored locally; fixed ports/DB names | open |
| B9-D12 | low | B9 | utf16-verification.yml:66,83 | Guidance-only PRs skip formal gate entirely (policy file itself unproven) | open |
| B9-D13 | low | B9 | Proofs/MarkdownPreFence.lean etc. | Trivial constant-equality "proofs" inflate "41 proved" count | open |
| DOC-01 | low | coord | crates/teloxide-core/src/lib.rs:80 | `missing_docs` deny commented out in teloxide-core | open |
| B6-D01 | medium | B6 | crates/teloxide/src/update_listeners/webhooks/axum.rs:325-328 | `axum_no_setup` without `secret_token` accepts any POST (both `None` → pass); doc example itself uses `None` | open |
| B6-D02 | low | B6 | axum.rs (FIXME in source) | Secret comparison is not constant-time | open |
| B6-D03 | low | B6 | axum webhook path | Body-size limit only implicit axum default (2 MiB), undocumented/untested | open |
| B6-D04 | low | B6 | axum() setup | Detached spawned server panics on serve error; delete-on-stop may be lost | open |
| B6-D05 | low | B6 | PollingBuilder::limit | Validation bypassable via public fields | open |
| B6-D06 | low | B6 | webhooks::Options | Public fields bypass secret/range/path validation | open |
| B6-D07 | low | B6 | polling vs webhooks | `hint_allowed_updates`: polling silently overwrites, webhooks ignore entirely | open |
| B6-D08 | low | B6 | crates/teloxide/src/utils/shutdown_token.rs:138-163 | Cancelling dispatch future leaves token non-Idle; re-dispatch panics | open |
| B6-D09 | low | B6 | drafter terminal machine | commit/finish logic near-duplicated (~375 lines each) | open |
| B6-D10 | low | B6 | drafter | Mutex-poison cascade on user-callback panic; contracts undocumented | open |
| B6-D11 | low | B6 | drafter preview | Snapshot taken/cloned twice per attempt; user `snapshot()` may run twice inconsistently | open |
| B6-D12 | low | B6 | InProcessRateLimiter | Unbounded waiters, O(n) rescans, yield-spin, silent permit fallback | open |
| B6-D13 | info | B6 | utils/time, sugar, webhooks feature | Duplicated helpers (`has_uri_scheme`, `escape_html`); dead `webhooks` feature surface w/o axum | open |
| B3-D01 | **high** | B3 | crates/teloxide-core/src/outbound/scheduler.rs:1362-1366,41; actor.rs:1269 | Parked (reserved) jobs can stall indefinitely: `promote_reservations` promotes one head per tick, re-armed `until == now` ignored by `next_deadline`, actor sleeps ~365 days | open |
| B3-D02 | medium | B3 | scheduler reservation succession (test pins `[0,1,3,2]`) | FIFO within effective priority violated by reservation succession | open |
| B3-D03 | medium | B3 | outbound actor | Actor panics swallowed silently; extreme durations can overflow `Instant` | open |
| B3-D04 | medium | B3 | net/request.rs response read | HTTP responses materialized unbounded into memory | open |
| B3-D05 | medium | B3 | net/request.rs:20,135-140 | Any 5xx sleeps 10 s before body read; HTTP status/`error_code` otherwise discarded | open |
| B3-D06 | medium | B3 | net.rs:83-88; timeout_hint plumbing | 17 s default total timeout governs downloads/uploads/long-polls; per-payload `timeout_hint` plumbed then discarded | open |
| B3-D07 | medium | B3 | OutboundRequestError (errors.rs) | Loses error source chain and `is_api_error` safety classification | open |
| B3-D08 | low | B3 | outbound actor backpressure | Bound weaker than documented: unbounded lifecycle channel, up to 2× capacity pending | open |
| B3-D09 | low | B3 | InMemoryOutboxStore | Retains every record forever; scans/sorts all records per claim | open |
| B3-D10 | low | B3 | outbox worker | Scheduler-unavailable reschedules have no attempt budget (indefinite loop) | open |
| B3-D11 | low | B3 | token redaction paths | Redaction gaps outside `From<reqwest::Error>` path | open |
| B3-D12 | low | B3 | outbox worker boundary | Error-source loss at boundary | open |
| B3-D13 | low | B3 | bot/download.rs vs net/download.rs | Local download inconsistent between paths; network path never flushes destination | open |
| B3-D14 | low | B3 | adaptor/scheduler/envelope | Hot-path clones and allocations | open |
| B3-D15 | low | B3 | outbound types | Workers-target assumptions enforced nowhere in types | open |
| B3-D16 | low | B3 | Bot constructors | Public constructors panic on env/TLS/proxy failures; no fallible alternative | open |
| B3-D17 | low | B3 | RetryAfter penalties | Penalties always follow request scope (documented temporary policy) | open |

## Coordinator-confirmed facts (spot checks, 2026-12-14)

- `crates/teloxide-core/src/lib.rs:79` and `crates/teloxide/src/lib.rs:129`:
  `#![forbid(unsafe_code)]` in both main crates — any `unsafe` elsewhere in
  the workspace is outside this guarantee and must be audited per crate (B8).
- `crates/teloxide-core/src/lib.rs:80`: `missing_docs` deny is commented out
  (`//#![deny(missing_docs)]`) — public API documentation completeness is not
  compiler-enforced in core. Candidate defect (low/documentation).
- Main checkout `~/Projects/teloxide-fork` has 47 uncommitted modified files
  (2,301 insertions) unrelated to this audit — preserved untouched; audit
  runs from clean worktree at `00e24f93`.
