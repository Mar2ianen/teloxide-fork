# Modular decomposition: dependency graph and build baseline

Status: investigation baseline, 2026-12-12. Base: `next` @ `c1bb2d19`.

The measurements below are historical, not estimates for current `next`.
For a new baseline, use a clean checkout and fetch the locked graph first.
`scripts/modular-baseline.py --out DIR` creates a separate run directory
with its own source SHA, feature graphs, job count, toolchain and timing
artifacts. A warm-only invocation records a seed separately. The renderer
probe resolves its leaf after extraction; the Drafter probe explicitly
enables `drafter`. Do not directly compare these corrected probes against
an older result that did not build the same graph.

Integration belongs to Dot; Storage/Auth is owned by another agent.
This document records facts measured on the base above — extraction
order in §7 is a proposal for maintainer approval, not merged policy.

## 1. Crate DAG today (factual)

Workspace members (`crates/*`): `teloxide`, `teloxide-core`,
`teloxide-macros`. (`teloxide-moderation` exists only on the prepared
transfer branch #617; `teloxide-storage`/`teloxide-auth` only on
#601/#603 — see §8.)

| Crate | Version | Internal deps | Resolved deps |
| --- | --- | --- | --- |
| `teloxide` | 0.21.0-rc.2 | `teloxide-core` (path, `default-features=false`); `teloxide-macros` (optional) | manifest deps 23 normal / 8 dev |
| `teloxide-core` | 0.17.0-rc.3 | — | manifest deps 24 normal / 12 dev |
| `teloxide-macros` | 0.11.2-rc.1 | — | manifest deps 5 normal / 0 dev |

Resolve graph total: 262 packages (`cargo metadata`).

```mermaid
flowchart LR
  teloxide --> teloxide-core
  teloxide -. optional .-> teloxide-macros
```

Facades: `teloxide` re-exports `teloxide_core::*`
(`crates/teloxide/src/lib.rs:157`); `teloxide-core` re-exports
`Bot`, `ApiError`/`DownloadError`/`RequestError` and request traits
(`crates/teloxide-core/src/lib.rs:110-134`).

## 2. Module map of candidate subsystems

| Candidate | Location today | Size | Depends on (prod code) | Feature gate |
| --- | --- | --- | --- | --- |
| Renderer | `teloxide/src/utils/render.rs` + `render/` (8 files) + `utils/html.rs`, `utils/markdown.rs`; time/rich: `utils/time/` (8 files) | ~1.1k + 4.4k lines | only `teloxide_core::types::{MessageEntity, MessageEntityKind, Message, User, UserId, CustomEmojiId}` (+ `InputRichMessage`, `RichText*`, jiff/url for time) | ungated (render); `rich-text`, `time-rendering` (time) |
| Drafter | `teloxide/src/drafter/` (11 files) | 9 319 lines | `teloxide_core::{Bot, Requester, payload setters, errors}` in `telegram.rs`, `outbound::*` in `outbound.rs`; rest: `types::{ChatId, MessageId}` plus cfg-gated tracing/message-generation types in `machine.rs` | `drafter` (tokio only) |
| Dispatcher | `teloxide/src/dispatching/` (18 files; dialogue/storage ~9 files — other agent's zone) | 7 717 lines | `error_handlers`, `stop`, `update_listeners` (`polling_default` call), `utils::command::BotCommands`, `utils::shutdown_token` re-export | `typed-reply-filter`, `update-queue-limit`, `tracing`, `ctrlc_handler` |
| Outbound | `teloxide-core/src/outbound/` (9 files) | 14 179 lines | `requests::{HasPayload, Output, Payload, Request, Requester}`, `types::*`, `errors` | none (unconditional module) |
| Types | `teloxide-core/src/types/` (237 files) | 37 749 lines | prod leaf w.r.t. net/payloads (all `crate::net`/`crate::payloads` mentions are `#[cfg(test)]`/doc); depends on `crate::util`, and `input_file` on reqwest multipart types | propagated serde attrs only |
| Payloads | `teloxide-core/src/payloads/` (207 files, generated) | 10 140 lines | `requests` traits via `impl_payload!`, `outbound` traits (206 files) | — |
| Requests/Transport | `requests/` (8), `net/` (3), `bot.rs`+`bot/` (2), `serde_multipart/` | ~10.7k lines | SCC-1 below; `JsonRequest<bot: Bot>` concrete coupling | TLS features forward to reqwest |
| Codegen | `teloxide-core/src/codegen/` + generators in `payloads/codegen.rs`, `payloads.rs`, `requester.rs`, `local_macros.rs` | 6 683 + 1 727 lines | test-only (`#[cfg(test)] mod codegen`); dev-deps xshell/ron/schemars | — |

## 3. SCCs (module-level, production code)

- **SCC-1 payloads ↔ requests ↔ bot** (principal core cycle):
  `impl_payload!` (`local_macros.rs`) generates `Payload` impls and
  setters bound to `requests::validation`; `Requester` enumerates all
  payloads as associated types; `JsonRequest` holds concrete `Bot`
  while `Bot::execute_*` calls back into `net::request_*`.
  Breaking it requires the `Payload/HasPayload/Request` traits to move
  to a lower crate (decision D1, §11).
- **SCC-2 payloads ↔ outbound:** 206 payload files implement
  `crate::outbound::OutboundPayload` and call `pub(crate)` classify
  helpers; outbound points back at payloads in exactly two places
  (`outbound/types.rs` sealed impls for `EditMessageWidgetData{,Inline}`).
  A split is possible only if payloads depend on outbound and the two
  sealed impls move to payloads (needs the sealed trait made usable).
- **SCC-3 requests ↔ adaptors:** `RequesterExt` is re-exported through
  `requests`; `Request::erase` (feature `erased`) calls adaptors.
- Non-cycles: types is a prod leaf w.r.t. net/payloads (one mini-cycle
  types ↔ `crate::util` exists: util uses types, several types modules
  use util); dispatcher → update_listeners is
  one-way in code (reverse mentions are doc-only); renderer and
  drafter have no edges to dispatcher/utils/sugar.

## 4. Orphan-rule / placement constraints

- `impl OutboundPayload for Payload` ×206: trait owner determines
  dependency direction at extraction.
- `impl MultipartPayload for …` ×8 manual + macro-generated: same.
- `impl VisitParseModes for …` ×37 (27 macro-generated + 10 manual): private trait lives with
  `DefaultParseMode` adaptor; cannot move separately.
- `impl RenderMessageTextHelper for Message`: local trait × foreign
  type — correct shape for a renderer crate depending on types.
- `impl From<ReplyToMessage> for Message`, `GetChatId for …` ×6,
  `UpdateHandlerTracingExt for dptree::UpdateHandler`: dispatcher-crate
  impls, must stay with their trait definitions.
- Codegen templates hardcode `$crate::` paths
  (`payloads/codegen.rs` emits `crate::outbound::…`, `local_macros.rs`
  emits `$crate::requests::Payload`, `$crate::net::Download`): every
  extraction must update templates and regenerate, not just move files.

## 5. Feature coupling

- TLS (`native-tls/rustls/rustls-native-roots`) = reqwest features,
  forwarded 1:1 core → teloxide.
- Core adaptor features (`throttle`, `erased`, `cache_me`,
  `trace_adaptor`) gate adaptor modules plus one prod point in
  requests (`Request::erase` under `erased`; a second mention is a
  doc example) and one `pub(crate)` enqueue hook in the outbound
  actor under `throttle|test`. The outbound scheduler itself is not
  feature-gated.
- `drafter` is isolated (tokio sync/time/macros only).
- `rich-text = ["dep:jiff"]`, `time-rendering = ["rich-text"]`; base
  time modules compile under either, jiff rides transitively.

## 6. Pinned build baseline (measured)

Harness: `scripts/modular-baseline.py` (fresh `CARGO_TARGET_DIR` per
graph = cold; same toolchain `nightly-2026-04-01` per
`rust-toolchain.toml`; `--offline`; 16 jobs; `--timings` saved per run).
Raw outputs kept outside the repo. SHA `c1bb2d19`.

| Graph | Mode | Wall s | CPU s | Checked crates | Notes |
| --- | --- | --- | --- | --- | --- |
| core-default | cold | 42.46 | 90.86 | 135 | largest single child (cargo driver) RSS ≈1.66 GB, cumulative-max semantics |
| core-default | warm | 0.12 | 0.12 | 0 | no-op (clean re-run without probes) |
| core-default | incr types leaf | 4.22 | 4.06 | 1 | whole core crate rechecked |
| core-default | incr outbound leaf | 4.08 | 4.01 | 1 | whole core crate rechecked |
| core-minimal (`--no-default-features`) | cold | 48.19 | 90.05 | 122 | default ≈ native-tls only |
| teloxide-default | cold | 49.05 | 99.66 | 141 | core unit dominates critical path |
| teloxide-default | warm | 0.11 | 0.11 | 0 | |
| teloxide-default | incr render leaf | 0.26 | 0.26 | 1 | |
| teloxide-default | incr drafter leaf | 0.13 | 0.12 | 0 | feature off in default graph — probe caveat |
| teloxide-default | incr dispatcher leaf | 0.29 | 0.29 | 1 | |
| teloxide-minimal | cold | 45.97 | 88.33 | 126 | |
| teloxide-macros graph | cold | 45.68 | 97.40 | 136 | |

Repeatability note: across three independent harness runs on this
machine, cold wall times for the same graphs ranged 42.3–49.1 s
(crate counts identical) — i.e. roughly ±10% noise. Comparisons after
extraction must use the same harness and treat <10% cold deltas as
noise. RSS is recorded with cumulative-max semantics (see harness
docstring); the ≈1.66 GB figure is the largest single child observed
in the cold process, not a summed parallel peak.

Interpretation (facts, not yet benefits):

1. Cold critical path is the `teloxide-core` unit itself: in the
   teloxide-default cold run (49.05 s wall, saved `--timings` HTML) the
   core unit took 40.10 s (82% of wall) while the `teloxide` unit took
   0.9 s; the next-largest units are `syn` 2.7 s and `tokio` 2.4 s.
   The dependency cone (122–141 crates) parallelizes across jobs; the
   single core crate does not.
2. Any leaf touch inside `teloxide-core` rechecks the entire core
   crate (~4 s at `check`); this is the measurable cost extraction
   must reduce — re-run identical probes after each extraction (§7).
3. `cargo check` only; `build` timings and per-file critical path from
   the saved `--timings` HTML are follow-up harness runs.

## 7. Proposed extraction order (for Dot approval)

1. **teloxide-renderer** — types-only dependency, no cycles; facade
   re-export at `teloxide::utils::render`. Mechanical move + template
   path updates. Gate: renderer PR series (#371/#446/#463/#465/#490)
   landed or rebased.
2. **teloxide-drafter** on the core rump (needs `Bot`/`Requester`/
   outbound adaptor) — isolated inside teloxide today. Gate: drafter
   PRs #474/#488/#497 rebased (currently DIRTY vs next).
3. **teloxide-types + request traits** (decision D1): types is a prod
   leaf, but `tagged_wire!`/wire-decode macros and codegen path
   templates must move/regenerate with it. Gate: types boxing series
   #593/#612–#614/#618/#620–#623 landed or rebased over the move.
4. **teloxide-outbound (scheduler only)** — adaptor stays in the core
   rump until SCC-1 breaks; classify helpers become `pub`.
   Gate: scheduler PR queue resolved (see §8).
5. **teloxide-dispatcher** with `update_listeners`/`stop`/
   `shutdown_token`/`BotCommands` seams; dialogue stays behind facade
   from #601. Gate: #611 xor #616 chosen; #480/#500/#501 rebased.
6. **teloxide-transport** last, as the residual core (net + bot +
   requests impls), after SCC-1 is broken. A net-only crate is not
   meaningful (HTTP entry points are `pub(crate)`).
7. **teloxide-codegen** as dev-tooling crate at any point; must never
   become a runtime dependency.

Facade rules for every step: `teloxide`/`teloxide-core` keep old
paths, macros, features and type identity via re-exports; each
extraction is a separate mechanical PR (history preserved), followed
by separate optimization PRs; baseline probes (§6) re-run per step and
a regression blocks the step.

## 8. Coordination gates (open PR inventory, 2026-12-12)

126 open PRs on the fork. Decomposition-relevant:

- **Storage/Auth (other agent):** #601 storage crate (currently
  UNSTABLE, Test stable FAILURE), #603 stacked on #601's branch,
  #600 design docs. Dispatcher extraction must not pre-empt #601's
  facade (`dispatching/dialogue/storage.rs`).
- **Prepared:** #617 moderation transfer (independent; formal check
  pending at inventory time), #611 cleanup — but #616 duplicates
  #611; choose one before dispatcher work.
- **Types:** boxing series #593/#612–#614/#618/#620–#623 (+ #615 is
  outbound, not types) touch `types/*` with overlaps
  (#614/#622/#623 on inline-query-result files). #618 currently fails
  `Compile teloxide-ui`.
- **Outbound:** 12 PRs touch `outbound/scheduler.rs` (#475–#487,
  #525/#528 duplicates, #545, #563, #615 actor). Extraction before
  this queue resolves = mass conflict.
- **Renderer/Drafter/Dispatcher:** render series on one file;
  drafter trio DIRTY; dispatcher #480/#500/#501 DIRTY (#500 crosses
  into `types/update.rs`).
- **Transport/Codegen:** #493 (wire-method identity) touches
  `net/request.rs`, `payloads/codegen.rs` and generated files — land
  or rebase before any transport/codegen split.

## 9. Verification plan per extraction

- Baseline rerun with `scripts/modular-baseline.py` (same probes).
- `cargo hack` feature-matrix checks and `cargo nextest` (both
  available locally; neither is in current CI — adding them is a
  separate maintainer decision, not assumed here).
- Downstream compile fixture: minimal consumer using only the new
  crate (e.g. renderer without dispatcher/storage) — pattern exists
  in #609 downstream-contract tests.
- API compatibility vs release tags present in `next`:
  `v0.21.0-rc.2`, `core-v0.17.0-rc.3`, `macros-v0.11.2-rc.1`.
- Mechanical moves are non-semantic: existing Lean gates
  (formal-and-executable-oracle, utf16-verification) must still pass
  on the exact head; no new proof obligations from moves alone, and
  no proof claim beyond existing boundaries.

## 10. Release/governance reconciliation (precondition)

`master` contains governance/release commits not present in `next`
(e.g. WASM policy #122, release `teloxide-v0.21.0-rc.3` #80,
governance docs #83). Per `docs/development/release.md`, extraction
PRs are not merge-ready until Dot reconciles governance state into
`next`. This investigation/docs work does not depend on it.

## 11. Decisions needed from Dot

- **D1:** request traits (`Payload/HasPayload/Request/Validate`) go to
  teloxide-types or a separate trait crate? (Determines SCC-1 break.)
- **D2:** teloxide-outbound as scheduler-only crate with adaptor left
  in core rump — accepted shape?
- **D3:** renderer crate scope: render-only first, time/rich second
  (existing feature split), or both at once?

## 12. Extraction result: teloxide-renderer (measured)

Mechanical extraction on branch `refactor/teloxide-renderer-crate`
(base `c1bb2d19`): `utils/render`, `utils/html`, `utils/markdown`
moved by `git mv` (rename history preserved; `git log --follow`
shows 21 commits for `render.rs`); `teloxide::utils::{html, markdown,
render}` re-export the new crate, preserving paths and type identity.
The new crate depends only on `teloxide-core` wire types
(`default-features = false`) plus `url`/`serde_json` dev-dependencies
for moved unit tests. Its normal dependency graph contains no
`teloxide` facade, dptree, sqlx, axum or deadpool crates.

Verification on the extraction head: renderer unit tests 45 passed
(`cargo test` and `nextest`), facade integration tests incl. the
Lean literal oracle passed, `teloxide --lib` 68 passed, clippy
`-D warnings` clean for the new crate, `cargo hack check
-p teloxide-renderer --feature-powerset` 1/1, downstream minimal
consumer (renderer + core types only) compiles and runs.

Before/after with the §6 harness (same probes; ±10% cold noise):

| Graph | Before (next) | After extraction |
| --- | --- | --- |
| teloxide-default cold | 49.05 s / 141 crates | 51.07 s / 142 crates |
| teloxide-default incr render leaf | 0.26 s / 1 crate | 0.34 s / 2 crates |
| renderer graph cold | — (part of teloxide) | 50.50 s / 123 crates |
| renderer graph incr render leaf | — | 0.17 s / 1 crate |
| minimal consumer cold check | 57.44 s / 127 (via teloxide facade) | 54.57 s / 124 (renderer only) |

Honest conclusion: no measurable cold/incremental build win from this
step alone — the `teloxide-core` unit (≈40 s of every cold graph)
dominates both sides, and the moved code was already a leaf. The
benefit is dependency independence (renderer consumers no longer
pull the facade/dispatcher/storage graph) and unblocking the types
extraction, which is where the critical path actually lives. No
regression beyond noise was measured; the Lean proof boundary is
unchanged (pure move; oracle test exercises the same code via the
facade).

## 13. Extraction result: teloxide-drafter (measured)

Mechanical extraction on branch `refactor/teloxide-drafter-crate`
(base `c1bb2d19`): `teloxide/src/drafter` moved by `git mv` into the
new `teloxide-drafter` crate (depends only on `teloxide-core`, tokio,
optional tracing). The facade re-exports it as `teloxide::drafter`
behind the existing `drafter` feature; `teloxide`'s `tracing` feature
forwards weakly (`teloxide-drafter?/tracing`). History preserved
(`git log --follow` on `machine.rs`: 49 commits).

Verification on the extraction head: 61 moved unit tests passed
(`cargo test` and `nextest`), facade `teloxide --lib --features
drafter` 113 passed plus `drafter_limiter_parity` 10 passed, clippy
clean, `cargo hack` powerset 2/2 (tracing on/off), drafter example
compiles under `drafter,tracing`, downstream minimal consumer
(drafter + core types only) compiles and runs; no facade/dptree/
sqlx/axum in its normal graph.

Before/after with the §6 harness (`teloxide --features drafter`
graph, same probes):

| Graph | Before (`next`) | After extraction |
| --- | --- | --- |
| teloxide+drafter cold | 45.05 s / 141 crates | 44.62 s / 142 crates |
| teloxide+drafter incr drafter leaf | 0.35 s / 1 crate | 0.39 s / 2 crates |
| drafter graph cold | — (inside teloxide) | 43.59 s / 123 crates |
| drafter graph incr leaf | — | 0.22 s / 1 crate |
| minimal consumer cold check | 44.30 s / 127 via facade | 44.10 s / 124 drafter-only |

Same conclusion as §12: no measurable build-time change beyond noise
(core unit dominates); the benefit is an independent crate whose
consumers skip the facade/dispatcher/storage graph. Existing draft
drafter PRs (#474/#488/#497, currently rebasing-needed vs `next`)
will need rebasing onto the new location after integration.
