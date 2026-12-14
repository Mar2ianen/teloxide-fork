# Defect candidates — awaiting maintainer approval

**Approval gate (2026-12-14):** nothing in this list is fixed, refactored or
optimized until the maintainer explicitly approves that candidate. Audit
documentation commits do not imply approval of any fix.

TG verdicts are checked against official Telegram Bot API documentation
(fetched 2026-12-14): `getUpdates`, `setWebhook`, `ResponseParameters`,
`MessageEntity`, error envelope in "Making requests".

Verdict key: **CONTRADICTS-TG** = conflicts with an official TG contract ·
**CONSISTENT** = matches TG contract (candidate is teloxide-side ergonomics/policy) ·
**TG-SILENT** = TG docs say nothing; teloxide policy choice ·
**N-A** = not a Telegram-contract matter (internal/CI/process).

## Headline finding

Of the 44 candidates available so far (B3+B6+B9+DOC), **none contradicts an
official Telegram contract**. All are teloxide-internal correctness,
robustness, security-ergonomics or CI matters. TG-side facts confirmed:
updates stored ≤24h; `getUpdates` offset must be *highest received id + 1* and
recalculated after each response (polling watermark is consistent);
`secret_token` is *optional* server-side (header sent only "if specified");
entities use UTF-16 code-unit offsets (invariant G8 consistent);
`retry_after` = seconds before a request *may be repeated* (no scope promised);
`error_code` contents are explicitly "subject to change".

## B3 — transport / outbound (17)

| ID | Sev | TG verdict | Candidate | Decision |
|---|---|---|---|---|
| B3-D01 | high | TG-SILENT | Parked jobs stall indefinitely (promote one head/tick; actor sleeps ~365d) | awaiting |
| B3-D02 | medium | TG-SILENT | FIFO violated by reservation succession (test pins `[0,1,3,2]`) | awaiting |
| B3-D03 | medium | N-A | Actor panics swallowed; `Instant` overflow on extreme durations | awaiting |
| B3-D04 | medium | TG-SILENT | HTTP responses materialized unbounded into memory | awaiting |
| B3-D05 | medium | TG-SILENT | Any 5xx sleeps 10 s; status/`error_code` discarded (TG: error_code "subject to change") | awaiting |
| B3-D06 | medium | TG-SILENT | 17 s total timeout governs long-polls/uploads; `timeout_hint` discarded | awaiting |
| B3-D07 | medium | N-A | `OutboundRequestError` loses source chain + `is_api_error` classification | awaiting |
| B3-D08 | low | N-A | Backpressure weaker than documented (unbounded lifecycle channel) | awaiting |
| B3-D09 | low | N-A | `InMemoryOutboxStore` retains all records; full scan per claim | awaiting |
| B3-D10 | low | TG-SILENT | Outbox reschedules without attempt budget (indefinite redelivery) | awaiting |
| B3-D11 | low | N-A | Token-redaction gaps outside `From<reqwest::Error>` path | awaiting |
| B3-D12 | low | N-A | Error-source loss at outbox worker boundary | awaiting |
| B3-D13 | low | CONSISTENT | Local Bot API downloads inconsistent; network path never flushes (TG documents local file-path/URI support) | awaiting |
| B3-D14 | low | N-A | Hot-path clones/allocations in adaptor/scheduler/envelope | awaiting |
| B3-D15 | low | N-A | Workers-target assumptions enforced nowhere in types | awaiting |
| B3-D16 | low | N-A | Public constructors panic on env/TLS/proxy failures | awaiting |
| B3-D17 | low | TG-SILENT | `RetryAfter` penalties always follow request scope (TG promises seconds only, no scope) | awaiting |

## B6 — listeners / utils / drafter (13)

| ID | Sev | TG verdict | Candidate | Decision |
|---|---|---|---|---|
| B6-D01 | medium | CONSISTENT | Webhook without `secret_token` accepts any POST (`None` vs `None` pass). TG: secret optional, header only "if specified" — secure default is teloxide's call | awaiting |
| B6-D02 | low | TG-SILENT | Secret comparison not constant-time (FIXME in source) | awaiting |
| B6-D03 | low | TG-SILENT | Webhook body limit implicit axum default (2 MiB), undocumented | awaiting |
| B6-D04 | low | CONSISTENT | Detached spawned server (`expect`); delete-on-stop can be lost | awaiting |
| B6-D05 | low | TG-SILENT | `PollingBuilder::limit` validation bypassable via public fields (TG accepts limit 1–100) | awaiting |
| B6-D06 | low | TG-SILENT | `webhooks::Options` public fields bypass secret/range/path validation | awaiting |
| B6-D07 | low | TG-SILENT | `hint_allowed_updates` diverges polling vs webhooks (TG documents allowed_updates for both methods; client hint API is teloxide's) | awaiting |
| B6-D08 | low | N-A | Cancelled dispatch leaves `ShutdownToken` non-idle; re-dispatch panics | awaiting |
| B6-D09 | low | N-A | Drafter commit/finish near-duplicated (~375 lines each) | awaiting |
| B6-D10 | low | N-A | Drafter mutex-poison cascade; callback panic contracts undocumented | awaiting |
| B6-D11 | low | N-A | Drafter snapshot taken/cloned twice; user `snapshot()` may be inconsistent | awaiting |
| B6-D12 | low | N-A | Rate limiter: unbounded waiters, O(n) rescans, yield-spin | awaiting |
| B6-D13 | info | N-A | Duplicated helpers; dead `webhooks` feature surface | awaiting |

## B9 — formal / CI / tests (13) — all N-A (process), TG-SILENT none

B9-D01 (high) formal gate proves only existing obligations · B9-D02 (medium)
`ci-pass` excludes formal gate · B9-D03 (medium) path filters skip jobs ·
B9-D04 (medium) floating tool versions · B9-D05 (medium) Linux-only testing ·
B9-D06 (medium) mutation/fuzz advisory on `next` · B9-D07 (low) MSRV step
no-op · B9-D08 (medium) hard-coded axiom-audit module list · B9-D09 (low)
stale counts in docs/testing.md · B9-D10 (low) `just ci` overclaims ·
B9-D11 (low) service tests silently ignored locally · B9-D12 (low)
guidance-only PRs skip formal gate · B9-D13 (low) trivial constant-equality
proofs inflate counts. **All: awaiting.**

## DOC-01 (low, N-A)

`missing_docs` deny commented out at `crates/teloxide-core/src/lib.rs:80`.
**Awaiting.**

## PR cross-reference (checked 2026-12-14 against origin/next + open PRs)

Audit base `00e24f93` is **110 commits behind `origin/next`**. Merged PRs
#766–#775 and open PR #776 were cross-checked per candidate against
`origin/next` code (not just titles):

| Candidate(s) | PR status |
|---|---|
| B6-D01 webhook secret `None` pass | **Still present in origin/next** — `axum.rs:325-326` identical (`secret_header != secret`, FIXME constant-time). No PR fixes it |
| B6-D02 constant-time | **Still present** (same FIXME line in origin/next) |
| B6-D05 polling limit bypass | **Partially addressed by merged #766** — `validate_polling_limit` + `PollingConfigError` + `try_build()` exist in origin/next (`polling.rs:102,180,195,235`), but `pub limit` field remains public (`polling.rs:60`); residual bypass question open |
| B6-D08 shutdown-token panic | Panic text still in origin/next (`shutdown_token.rs:140`); merged #771 changed dispatcher cancellation around it, token state machine itself unchanged there |
| B3-D01/D02 scheduler stall/FIFO | **Restructured by merged #770** (scheduler.rs heavily changed + new Lean `OutboundScheduler` proofs), but `promote_reservations` still promotes one head per tick in origin/next and `BLOCKED_FOREVER_DELAY` remains. NOT re-verified — needs re-audit on new base before claiming fixed |
| B3-D14 hot-path clones | Partially: merged #721 boxed `AcquireInner`; #728 (open) drops a no-op drop in outbox. Residue unassessed |
| B6-D09/D11 drafter duplication/snapshot | Open PR #776 ("typed Drafter terminal outcomes") and merged #731/#760/#772 touch adjacent drafter code; overlap unassessed |
| B9-D02/D12 CI gate scope | Open PR #740 measures the aggregate gate runner; formal-gate completeness (B9-D01) has no PR |
| All other candidates | No merged/open PR found addressing them (title+origin/next code check) |

Also noted, **not a PR**: the main checkout holds uncommitted local work
touching `polling.rs`, `webhooks.rs`, `axum.rs`, dispatcher/dialogue/storage
files. It may overlap B6 candidates; it is preserved untouched and was not
counted as a fix.

## B1 — teloxide-core types (23) — added 2026-12-14, TG-checked

TG facts used: types evolve via the Bot API changelog (new types/variants appear
regularly); "Optional fields may not be returned when irrelevant"; "It is safe
to use 32-bit signed integers for storing all Integer fields unless otherwise
noted"; entity offsets are UTF-16 code units (fetched MessageEntity page).
Batch executed `cargo test -p teloxide-core --lib -- types::` → 405 passed.

| ID | Sev | TG verdict | Candidate | PR status | Decision |
|---|---|---|---|---|---|
| B1-D01 | high | TG-SILENT (TG adds discriminators over time; no tolerance promise in docs) | 34/35 tagged enums lack Unknown fallback; new TG value breaks whole-object decode | Still present in origin/next (29 `serde(tag)` files, Unknown in only 4; spot-checked) | awaiting |
| B1-D02 | medium | TG-SILENT | Duplicate-key rejection only on UniqueJsonValue paths | Open PR #741 touches UniqueJsonValue marker boundary | awaiting |
| B1-D03 | medium | TG-SILENT | Unknown fields silently dropped; preservation partial | No PR found | awaiting |
| B1-D04 | medium | TG-SILENT | Numeric ranges enforced inconsistently | No PR found | awaiting |
| B1-D05 | medium | TG-SILENT | Username URL helpers panic/inject | **Still in origin/next** (`user.rs:70 parse().unwrap()`, spot-checked) | awaiting |
| B1-D06 | medium | TG-SILENT | Missing MessageOrigin.date → epoch 1970 silently | No PR found | awaiting |
| B1-D07 | medium | TG-SILENT | InputMessageContent legacy shape conflicts unresolved | No PR found | awaiting |
| B1-D08 | medium | N-A | JSON-centric decoders; private serde_json Number marker dependence | Open PR #741 adjacent | awaiting |
| B1-D09 | medium | TG-SILENT (TG caps uploads, e.g. 50 MB multipart; client buffering is local policy) | Shared-reader InputFile buffers unbounded into RAM | Open PR #754/#739 touch InputFile/multipart area | awaiting |
| B1-D10 | medium | TG-SILENT | Attach-id unstable across pre-init clones | Open PR #754 adjacent | awaiting |
| B1-D11 | medium | CONSISTENT (new entity kinds appear in TG evolution; lossy Unknown is teloxide's choice) | Unknown entity round-trip destroys tag+fields | No PR found | awaiting |
| B1-D12 | low | N-A | Whole-payload buffering; offset map rebuilt per call | No PR found | awaiting |
| B1-D13 | low | N-A | large_enum_variant suppressed; inconsistent boxing | **Open boxing series #717–#725, #718–#720, #724 overlap directly** | awaiting |
| B1-D14 | low | N-A | Dead `to_bot_api` kept by allow(unused) | No PR found | awaiting |
| B1-D15 | low | N-A | `#[path]` module pulls outside types.rs tree | No PR found | awaiting |
| B1-D16 | low | N-A | 15 unfixed TODO/FIXME; stale schema.ron comment | No PR found | awaiting |
| B1-D17 | low | N-A | "timestump" typo pinned by test | No PR found | awaiting |
| B1-D18 | low | N-A | JsonSchema only under cfg(test) | No PR found | awaiting |
| B1-D19 | low | TG-SILENT | No #[non_exhaustive] anywhere; compat decision unrecorded | No PR found | awaiting |
| B1-D20 | low | N-A | Hot-path deep clones vs borrow | Merged #742 (borrowed TransactionPartnerUserKind accessors) overlaps one site | awaiting |
| B1-D21 | low | N-A | Error(Value) Debug prints full payload | No PR found | awaiting |
| B1-D22 | low | TG-SILENT | ChatId::to_bare guesses out-of-range kinds | No PR found | awaiting |
| B1-D23 | low | N-A | Rich-text 28-variant table in 4 hand lists | No PR found | awaiting |

## B7 — teloxide-storage (15) — individual dossiers, added 2026-12-14

Format per candidate: class · severity · SHA · location · repro · violated
contract · TG section · upstream · origin/next+PR status · proposed fix +
alternatives · impact · adversarial review. Base SHA for all: `00e24f93`.
Dialogue storage is teloxide-internal: **no Telegram Bot API section applies**
to B7 candidates (stated per candidate, not assumed). Batch executed storage
lib tests 40/40 PASS and reproduced D01/D02/D05 with out-of-tree probes
(probes deleted after capture).

### B7-D01 — BUG · high
- Location: `crates/teloxide-storage/src/sqlite_v2.rs`, `postgres_v2.rs` (raw `BEGIN` in `SqliteTx`/`PgTx`).
- Repro: begin tx, drop it without commit/rollback, begin again → second `begin()` fails, write-lock held (probe-reproduced by batch).
- Contract violated: a dropped transaction must return its connection clean to the pool (sqlx::Transaction drop semantics).
- TG: none (internal storage). Upstream: V2 transactional storage is fork-new; no upstream counterpart.
- origin/next: **still present** — coordinator spot-check: raw `BEGIN IMMEDIATE` at origin/next `sqlite_v2.rs:429`. PRs #764/#774 touch storage but do not fix this (not verified line-by-line beyond spot-check).
- Proposed fix: use `sqlx::Transaction` (drop = rollback to pool). Alternative: explicit rollback-on-drop guard returning connection only after ROLLBACK succeeds. Impact: API unchanged; perf neutral-positive; WASM: n/a (native backends).
- Review: **pending** (independent reviewer not yet assigned to B7).

### B7-D02 — BUG · medium
- Location: `sqlite_v2.rs`, `postgres_v2.rs` autocommit lease acquire.
- Repro: acquire with `ttl = Duration::MAX` → panic from `Instant::now() + ttl` *after* lease row written; next acquire sees fencing=2 (probe-reproduced).
- Contract violated: acquire is all-or-nothing; a panic after mutation leaves fencing advanced without a lease holder.
- TG: none. Upstream: fork-new V2.
- origin/next: **still present** — `Instant::now() + ttl` at origin/next `sqlite_v2.rs:367`.
- Proposed fix: `checked_add` on Instant with error before any write, or saturating expiry. Alternative: clamp ttl with documented max. Impact: behavior change only for absurd TTLs; no API break.
- Review: pending.

### B7-D03 — SPEC_VIOLATION · medium
- Location: V2 transactional backends (`crates/teloxide-storage/src/v2.rs` + per-backend Tx).
- Repro: begin tx, commit, then issue op via stale handle → behavior differs per backend; in-flight ops may execute after commit on some backends.
- Contract violated: the V2 transaction contract itself (one contract, divergent implementations).
- TG: none. Upstream: fork-new.
- origin/next: not re-verified. PR #774 (dialogue snapshots) adjacent, not assessed.
- Proposed fix: single conformance test suite run against every Tx backend pinning post-commit semantics. Alternative: document per-backend divergence (weaker). Impact: tests only / possible behavior unification (breaking for anyone relying on divergence).
- Review: pending.

### B7-D04 — BUG · medium
- Location: legacy `redis_storage.rs` `remove_dialogue`.
- Repro: specific Redis reply shapes hit `unreachable!()` + unchecked indexing → panic instead of StorageError.
- Contract violated: storage errors are returned as `Result`, never panic on server data.
- TG: none. Upstream: legacy dialogue storage descends from upstream teloxide storages (exact parity not verified this pass).
- origin/next: not re-verified.
- Proposed fix: replace `unreachable!`/indexing with checked parsing returning `StorageError`. Impact: API unchanged.
- Review: pending.

### B7-D05 — BUG · medium
- Location: SQLite path handling in `sqlite_v2.rs`/`sqlite_storage.rs`.
- Repro: pass `file:probe3?mode=memory` → silently creates a literal file named `file:probe3?mode=memory` on disk (probe-reproduced); URI params ignored.
- Contract violated: documented SQLite connection-string semantics (sqlx URI handling).
- TG: none. Upstream: fork V2 path handling; legacy similar.
- origin/next: no `file:` handling found by grep — **inconclusive, needs re-verification** (do not treat as fixed).
- Proposed fix: detect `file:` prefix and hand to sqlx URI parsing, or reject loudly. Alternative: document literal-path behavior. Impact: users relying on literal `file:` filenames would break (unlikely); document in changelog if changed.
- Review: pending.

### B7-D06 — ARCHITECTURE · medium
- Location: V2 versioned store (tombstones/generations in `v2.rs` + backends).
- Repro: create/delete many keys → tombstones accumulate forever; no GC/compaction entry point exists.
- Contract violated: none written — missing lifecycle contract for retained metadata (resource-growth invariant per root AGENTS.md bounding rules).
- TG: none. Upstream: fork-new.
- origin/next: not re-verified.
- Proposed fix: bounded retention (e.g. drop tombstone after N generations/time via maintenance op) + documented `compact()` API. Alternative: document unbounded retention as accepted cost. Impact: new API surface (additive maintenance method); storage-format compatible if additive.
- Review: pending.

### B7-D07 — SECURITY · medium
- Location: `StorageError` variants + backend error mapping.
- Repro: trigger backend failure → `NotFound`/`LeaseLost` never produced (dead variants); `Backend` errors embed raw server detail on some paths, sanitized on others.
- Contract violated: uniform error contract; server internals must not leak in error payloads inconsistently.
- TG: none. Upstream: fork-new error enum.
- origin/next: not re-verified.
- Proposed fix: wire or remove dead variants; single sanitization point for backend details. Impact: removing variants is breaking (enum); wiring them is additive.
- Review: pending.

### B7-D08 — BUG · low
- Location: `redis_v2.rs` response parsing.
- Repro: short/malformed Redis array replies → panic on indexing; numeric parse failures silently default.
- TG: none. Upstream: fork-new.
- origin/next: not re-verified.
- Proposed fix: checked conversions with `StorageError::Backend` on malformed replies. Impact: none breaking.
- Review: pending.

### B7-D09 — ARCHITECTURE · low
- Location: lease expiry in distributed backends (Redis/Postgres/Turso).
- Repro: two clients with skewed clocks → lease considered expired/not-expired inconsistently across machines.
- Contract violated: lease-expiry assumption (single-clock) unstated for distributed deployments.
- TG: none. Upstream: fork-new.
- origin/next: not re-verified.
- Proposed fix: server-side time (DB `now()`/Redis TIME) for expiry checks, or document single-clock assumption + fuzz skew tests. Impact: extra round-trip per check (perf cost) vs documented assumption (free).
- Review: pending.

### B7-D10 — CODE_SMELL · low
- Location: duplicated autocommit/Tx implementations across backends (`sqlite_v2.rs`, `postgres_v2.rs`, `redis_v2.rs`, `turso_v2.rs`).
- Repro: N/A (maintenance hazard); batch observed already-divergent branch bodies.
- Contract violated: one canonical owner per invariant (root AGENTS.md).
- TG: none. Upstream: fork-new.
- origin/next: not re-verified.
- Proposed fix: extract shared autocommit/Tx skeleton over a small backend-ops trait. Alternative: conformance suite (B7-D03) makes duplication safe without merging. Impact: internal refactor; large diff, needs care.
- Review: pending.

### B7-D11 — SECURITY · low
- Location: `in_mem_storage.rs` (tokens/leases), V2 token handling.
- Repro: tokens are forgeable strings; InMem fencing starts at 0; token identity semantics differ per backend.
- Contract violated: lease/token unforgeability assumed by CAS callers but not enforced/typed.
- TG: none. Upstream: fork-new (legacy dialogue had no leases).
- origin/next: not re-verified.
- Proposed fix: opaque token type with generation+randomness, uniform fencing start; document trust boundary (in-process only vs distributed). Impact: token format change may break persisted leases (migration note needed).
- Review: pending.

### B7-D12 — CODE_SMELL · low
- Location: `crates/teloxide-storage/Cargo.toml` features; cloudflare module gating.
- Repro: enable `cloudflare-sqlite-storage` on native target → feature compiles to no-op module; legacy `sqlx` feature pulls both drivers (batch `cargo check` PASS confirms).
- Contract violated: feature must not silently do nothing (engineering-practices runbook); dead feature surface.
- TG: none. Upstream: fork-new features.
- origin/next: not re-verified in code; merged #764 restructured WASM/native features — overlap unassessed.
- Proposed fix: compile_error!/cfg-guard cloudflare feature off-emscripten; deprecate-or-remove `sqlx` alias with changelog. Impact: removing `sqlx` alias is breaking for explicit requesters.
- Review: pending.

### B7-D13 — ARCHITECTURE · low
- Location: V2 put/serializer inputs.
- Repro: store arbitrarily large values → accepted without bound on any backend.
- Contract violated: resource limits before materialization (root AGENTS.md).
- TG: none. Upstream: fork-new.
- origin/next: not re-verified.
- Proposed fix: per-backend documented value-size cap enforced pre-write. Impact: rejects previously-accepted huge values (behavior change, document).
- Review: pending.

### B7-D14 — ARCHITECTURE · low
- Location: pool/timeout configuration per backend.
- Repro: N/A — defaults differ silently per backend/driver.
- Contract violated: explicit configuration over implicit divergence.
- TG: none. Upstream: fork-new.
- origin/next: not re-verified.
- Proposed fix: builder options with documented defaults per backend. Impact: additive API.
- Review: pending.

### B7-D15 — BUG · low
- Location: `inmem_capabilities_are_honest` test.
- Repro: run test on bare wasm32-unknown → fails.
- Contract violated: test asserts capability honesty that the build target cannot satisfy.
- TG: none. Upstream: fork-new.
- origin/next: not re-verified.
- Proposed fix: cfg-gate the assertion to non-wasm or assert the wasm-truth. Impact: test-only.
- Review: pending.

## B3R — missed by B3, found by independent review (3)

### B3R-01 — BUG · medium
- Location: outbound RetryAfter handling, `Seconds(u32)` (~136 years max).
- Repro: server returns `RetryAfter` near u32 max → scope frozen ~136 years; no clamp.
- Contract violated: penalties must be bounded/sane (resource-limit invariant); TG `retry_after` is advisory seconds, client must still sanity-bound.
- TG: ResponseParameters.retry_after (fetched) — no upper bound promised server-side; clamping is client policy. Upstream: fork outbound, no counterpart.
- origin/next: not re-probed. Proposed fix: clamp penalty to a documented max (e.g. hours) with metric. Alternatives: treat absurd values as errors. Impact: behavior change for absurd server values only; API unchanged.
- Review: **found by reviewer** (B3-review.md).

### B3R-02 — SECURITY · medium
- Location: `crates/teloxide-core/src/bot/download.rs:63-78`.
- Repro: local Bot API server mode; server returns absolute file path outside intended dirs → client copies arbitrary absolute path.
- Contract violated: containment — server-supplied paths must be confined to the file-download root.
- TG: Local Bot API Server section (fetched main page) documents absolute `file_path` returns — hence client must contain. Upstream: fork local-download logic.
- origin/next: not re-probed. Proposed fix: canonicalize + prefix-check against allowed roots, reject traversal. Alternatives: document unsafe-trust requirement loudly. Impact: rejects previously-copied exotic paths (security fix).
- Review: found by reviewer.

### B3R-03 — BUG · medium
- Location: `crates/teloxide-core/src/outbound/outbox.rs:389` heartbeat.
- Repro: `Instant + renew_period` overflow with extreme period → panic in heartbeat task.
- Contract violated: no panic on configuration extremes (same class as B7-D02, different site).
- TG: none. Upstream: fork outbox.
- origin/next: not re-probed. Proposed fix: `checked_add` + clamp renew period. Alternative: validate at construction. Impact: none breaking.
- Review: found by reviewer.

## B9R — missed by B9, found by independent review (8)

### B9R-01 — ARCHITECTURE · medium
- Location: `.github/workflows/downstream-compat.yml:22` (`continue-on-error: true`).
- Repro: downstream fixture breaks against checkout → job red but non-blocking and invisible in aggregate.
- Contract violated: downstream-compat signal must be observable; mutable `ref = "main"` makes the check non-reproducible.
- TG: none. Upstream: fork CI.
- origin/next: present at B9 audit (`60ef6e74` re-check owed). Proposed fix: pin ref to tested SHA, drop continue-on-error or surface as required informational check. Impact: CI-only.
- Review: found by reviewer; coordinator confirmed `:22` line.

### B9R-02 — ARCHITECTURE · medium
- Location: `release-package-preflight.yml`. Only 4/8 crates get `cargo package --list`; archive never built.
- Repro: packaging breakage in auth/moderation/renderer/statistics packages passes preflight.
- Proposed fix: enumerate all publishable crates from workspace metadata; build at least one archive. Impact: CI-only.
- Review: found by reviewer.

### B9R-03 — SECURITY · medium
- Location: Rust cache (`Swatinem/rust-cache`) save policy across workflows, vs guarded Lake cache.
- Repro: PR-code-seeded cache restored on later runs — poisoning path unassessed in B9.
- Contract violated: cache trust symmetry (Lake guarded: save only on green push to next; Rust cache relies on GitHub scoping).
- Proposed fix: audit + document, or restrict save to non-PR events like Lake. Impact: CI build times.
- Review: found by reviewer; coordinator noted Lake guard from B9.

### B9R-04 — CODE_SMELL · low
- Location: repo root — no `CODEOWNERS` (coordinator-verified absent); gate scripts executable from PRs.
- Contract violated: review ownership for gate/workflow changes is implicit.
- Proposed fix: add CODEOWNERS for workflows/scripts/verification paths. Impact: process-only.
- Review: found by reviewer.

### B9R-05 — CODE_SMELL · low
- Location: `.github/workflows/ci.yml` — no `timeout-minutes` (coordinator grep: 0 hits).
- Repro: hung job burns runner until platform default kill.
- Proposed fix: set explicit timeouts per job. Impact: CI-only.
- Review: found by reviewer.

### B9R-06 — ARCHITECTURE · low
- Location: fuzz corpus handling in deep-testing (corpus copied to target/, tracked seeds not mutated, but grown corpus not persisted back).
- Contract violated: fuzz findings accumulation across runs.
- Proposed fix: persist corpus artifacts per target on schedule. Impact: CI-only.
- Review: found by reviewer.

### B9R-07 — ARCHITECTURE · low
- Location: `merge_group` and master-push legs coverage gaps.
- Proposed fix: document intended coverage or add legs. Impact: CI-only.
- Review: found by reviewer.

### B9R-08 — ARCHITECTURE · low
- Location: `--each-feature` cargo-hack depth exists only for teloxide-core (check-only).
- Contract violated: feature-matrix claims for teloxide/storage/renderer rest on full-feature builds only.
- Proposed fix: extend each-feature checks or narrow documented claims. Impact: CI time.
- Review: found by reviewer.

## B2 — payloads / requests / adaptors (14)

Common: base `00e24f93`, re-verified on `60ef6e74` where noted. Upstream:
Requester/adaptors/Bot mapping descend from upstream teloxide; fork additions
noted per candidate.

### B2-D01 — SPEC_VIOLATION · high
- Location: `crates/teloxide-core/src/payloads/replace_sticker_in_set.rs:9`, `payloads/edit_ephemeral_message_media.rs:8`, `bot/api.rs:1357,2209` (base).
- Repro: `bot.replace_sticker_in_set(...).sticker(InputSticker::new(...file...)).send()` with a new file → JSON body contains dangling `attach://` id, no multipart part → Telegram cannot receive bytes.
- Contract violated: every `MultipartPayload` payload must be reachable as `MultipartRequest` through `Bot`; TG file-sending rules (fetched): `application/json` "(except for uploading files)".
- TG: `replaceStickerInSet` — `sticker: InputSticker` (JSON-serialized object; new-file variant requires multipart upload). Upstream: Bot Requester mapping exists upstream; these two payloads are fork-era (ephemeral) / upstream sticker — parity assessed at base.
- origin/next: **ReplaceStickerInSet FIXED** (`MultipartRequest`, bot/api.rs:1357, commit `3c3194a7`, test replace_sticker_wire 3/3 PASS); **EditEphemeralMessageMedia STILL JsonRequest** (bot/api.rs:2209) → candidate narrowed to the ephemeral half. IR `multipart:true`, override `multipart=[media]`, sibling EditMessageMedia is Multipart, no upload prohibition anywhere — split verdict **confirmed by reviewer**. A fix commit `bbe767ac` exists but is NOT an ancestor of `60ef6e74` (lost in rebase, lives on origin/upstream/bot-api-10.3).
- Proposed fix: cherry-pick/reapply `bbe767ac` (map to MultipartRequest) + enumeration test over all 32 MultipartPayload types (exactly 1 mismatch remains today). Impact: wire behavior change for ephemeral media (currently broken); assoc-type change breaking for exhaustive downstream matches.
- Review: **confirmed** (B2-review.md).

### B2-D02 — BUG · medium
- Location: `adaptors/parse_mode.rs:64-82,139-177`; contract `requests/request.rs:67-76`.
- Repro: `bot.erase().parse_mode(...).send_ref()` → recipient gets clone; `.erase().parse_mode()` may not even compile (`ErasedRequest: !Clone`).
- Contract violated: `send_ref` documented to avoid copying the request.
- TG: none (client adaptor). Upstream: DefaultParseMode adaptor is fork-era; send_ref contract shared.
- origin/next: `self.clone().send()` still present (reverified).
- Proposed fix: apply default at construction in macro forwarding; or shared-interior send_ref. At minimum document clone cost + stacking order. Impact: removing Clone bounds is additive; changing construction-time application alters explicit-entity semantics (decision needed).
- Review: running.

### B2-D03 — BUG · medium
- Location: `adaptors/cache_me.rs:31-37,102-116`.
- Repro: `CacheMe` bot → `log_out().await` → `get_me().await` returns cached `Me` with no network call (revoked credential masked).
- Contract violated: struct doc promises self-mutating methods invalidate cache; only 2 wired.
- TG: `logOut`/`close` invalidate bot token server-side (method semantics). Upstream: CacheMe adaptor exists upstream; invalidation wiring incomplete in fork.
- origin/next: not re-probed. Proposed fix: wire `InvalidateMeRequest` for log_out/close; audit all self-mutating methods; document list. Impact: extra invalidation traffic (correctness-positive).
- Review: running.

### B2-D04 — SPEC_VIOLATION · medium
- Location: `requests/validation.rs:849-855,935-953`; hooks `payloads/codegen.rs:59-63` (24/205 payloads).
- Repro: `send_message` with 5000-char text passes local validation, fails only at Telegram; empty `EditMessageText` without rich_message returns Ok locally.
- Contract violated: locally-determinable constraints documented on payloads should be checked pre-flight (validation trait purpose).
- TG: `sendMessage.text` "1-4096 characters after entities parsing" (fetched sendmessage.md); analogous caption/poll limits in respective method pages. Upstream: validation framework fork-added.
- origin/next: not re-probed. Proposed fix: declarative constraint table in IR for length/range/count; start with text/caption + empty-edit. Impact: previously-server-rejected requests now rejected locally with typed error (behavior-improving, error-kind change).
- Review: running.

### B2-D05 — BUG · medium
- Location: `requests/validation.rs:360-530,573-681,1090-1118`.
- Repro: iteratively wrap `RichText::List` 10k deep → `validate()` stack-overflows (abort) during dispatch; serialization later is stacker-guarded, validation is not.
- Contract violated: validation must return `RequestValidationError`, never crash the process.
- TG: none (client robustness). Upstream: rich validation fork-new.
- origin/next: no `depth` token in validation.rs (reverified absent).
- Proposed fix: depth budget through recursive validators returning structured error; or run validation under `stacker::maybe_grow`. Impact: deep-but-valid payloads near limit could newly error (choose generous bound); perf negligible.
- Review: running.

### B2-D06 — ARCHITECTURE · medium
- Location: `adaptors/erased.rs` (2,995 lines; trait 190-397, impl 401-2995).
- Repro: `ErasedRequester::new(bot)` moved across tokio tasks → compile error (!Send/!Sync) even if inner bot is Send+Sync; file has zero unit tests.
- Contract violated: erased adaptor should preserve auto-traits of inner; single enumeration source (codegen) violated 3×.
- TG: none. Upstream: ErasedRequester exists upstream (smaller surface); fork expanded to 205 methods by triple enumeration.
- origin/next: not re-probed. Proposed fix: generate trait+impl from schema like Requester; add Send+Sync bounds (breaking) or document restriction; auto-trait tests. Impact: Send/Sync bounds = breaking for !Send inners.
- Review: running.

### B2-D07 — BUG · low
- Location: `adaptors/parse_mode.rs:349` (identity list), `:461-479`.
- Repro: parse_mode default silently not applied to `AnswerGuestQuery` while sibling inline-result methods are visited; no test pins the exclusion.
- Contract violated: uniform DefaultParseMode coverage (or documented exception).
- TG: answerGuestQuery carries InlineQueryResult (fetched method list). Upstream: fork adaptor.
- Proposed fix: wrap with VisitParseModes like siblings, or document+test exclusion. Impact: guest answers would gain default parse mode (visible text-rendering change — needs decision).
- Review: running.

### B2-D08 — BUG · low
- Location: `adaptors/cache_me.rs:99,328,359-368`; contract `requests/has_payload.rs:26-30`.
- Repro: `payload_mut()` on CachedMeRequest mutates dummy `GetMe::new()`; wire uses inner payload. Dead today (GetMe fieldless) — latent.
- Contract violated: HasPayload must expose the underlying payload.
- Proposed fix: delegate to inner request like InvalidateMeRequest (`cache_me.rs:423-433`), drop dummy. Impact: API-correctness, no behavior change today.
- Review: running.

### B2-D09 — BUG · low
- Location: `adaptors/throttle_compat/request.rs:246-307`; default `settings.rs:94`.
- Repro: endpoint permanently 429 + `retry=true` (default) → infinite loop; actor death → direct unthrottled send.
- Contract violated: bounded retries/backpressure expectations (documented legacy-compat, still a hazard).
- TG: flood control / retry_after semantics (ResponseParameters). Upstream: Throttle adaptor legacy upstream; compat layer fork.
- Proposed fix: document unbounded loop on `Settings::retry`; opt-in max attempts/backoff; error-level metric for fallback. Impact: default change = behavior break; opt-in = additive.
- Review: running.

### B2-D10 — BUG · low
- Location: `adaptors/cache_me.rs:71,341,350,497`; `throttle_compat.rs:322-483`.
- Repro: user `on_queue_full` callback panics while mutex held → both mutexes poisoned → cascade panics in later `lock().unwrap()`.
- Contract violated: user callbacks must not run under locks; poison recovery expected.
- Proposed fix: invoke callback after dropping guards; `unwrap_or_else(into_inner)` recovery or lock-free state. Impact: panic-behavior change (improvement).
- Review: running.

### B2-D11 — DOC · low
- Location: `requests/request.rs:105-131` (commented Either), `Cargo.toml:43` (vecrem), `throttle_compat.rs:9-12` ("25 methods" vs 27).
- Repro: N/A (dead surface + stale docs). `HasPayload for Either` live while Request impls commented — asymmetry.
- Proposed fix: delete commented blocks (VCS history), remove/deprecate vecrem, fix counts/docs. Impact: vecrem removal is feature-surface break (deprecate first).
- Review: running.

### B2-D12 — ARCHITECTURE · info
- Location: alias payload pairs (`get_chat_member_count(s)`, kick/ban) across all adaptors + erased enumeration.
- Repro: N/A — mirrors TG API itself (distinct method names).
- Contract violated: none; maintenance cost only. Classification FEATURE_REQUEST-adjacent note, kept info.
- TG: both method names exist in TG API. Upstream: same duplication upstream.
- Proposed fix: none recommended. Impact: n/a.
- Review: running.

### B2-D13 — SECURITY · low
- Location: `adaptors/trace.rs:25,343-352`; `payloads/set_webhook.rs:37-38`.
- Repro: `TRACE_REQUESTS_VERBOSE=1` + `set_webhook(secret)` → secret_token printed in full payload Debug.
- Contract violated: secrets must not reach logs (root AGENTS.md).
- TG: setWebhook secret_token is a credential (fetched setwebhook.md: 1-256 chars header). Upstream: Trace adaptor upstream; verbose mode fork.
- Proposed fix: redact secret fields in verbose formatter or document prohibition. Impact: log-format change only.
- Review: running.

### B2-D14 — BUG · low
- Location: `requests/multipart.rs:84-106` vs `requests/json.rs:83-95`.
- Repro: direct field assignment via DerefMut on MultipartRequest requires extra `'static + Output: DeserializeOwned` bounds vs JSON twin.
- Contract violated: symmetric request API surface.
- Proposed fix: align Deref bounds with HasPayload or document. Impact: bound relaxation additive; tightening breaking — align downward.
- Review: running.

## B5 — dispatching (18)

Common: base `00e24f93`; dispatcher/dialogue are teloxide-original (upstream),
update-queue-limit/atomic features fork added. TG: none directly (internal
runtime), except where noted via Update ordering.

### B5-D01 — ARCHITECTURE · high
- Location: `crates/teloxide/src/dispatching/dispatcher.rs` (`for_each_concurrent(None, …)` at :1176 on `60ef6e74`).
- Repro: burst of 10k updates → unbounded concurrent handler tasks (one FuturesUnordered slot each); global bound exists only under opt-in `update-queue-limit` feature, absent from `full`.
- Contract violated: bounded concurrency/backpressure (root AGENTS.md); per-key parallelism alone does not bound total load.
- TG: none. Upstream: dispatcher concurrent-by-default upstream; queue-limit is fork mitigation not enabled by default.
- origin/next: **still present** (multiline call re-verified at :1176); `update_queue_limit` builder remains feature-gated (dispatcher.rs:185,238-244).
- Proposed fix: finite default concurrency (e.g. derived from queue size) or include `update-queue-limit` in `full` + document. Alternatives: document unbounded default as accepted (weak). Impact: throughput/latency tradeoff; enabling limit by default changes scheduling observable behavior.
- Review: **confirmed** (B5-review.md) — plus: feature enabled without configured limit also does not bound.

### B5-D02 — BUG · medium
- Location: dispatcher worker distribution/channel lifecycle.
- Repro: worker task dies (panic/abort) with buffered updates in its channel → those updates silently lost; later updates for same key can overtake (ordering break).
- Contract violated: per-key FIFO + at-most-one-in-flight per admission without silent loss.
- TG: none. Upstream: worker model fork-evolved from upstream dispatcher.
- Proposed fix: worker-death detection with channel drain/requeue to successor worker. Impact: recovery-path complexity; ordering restored.
- Review: **corrected** — trigger narrower than reported (contained-panic path now almost unreachable from outside).

### B5-D03 — BUG · medium
- Location: handler execution in dispatcher loop.
- Repro: one handler awaits forever → its key stalls, then shutdown waits forever (no timeout/grace bound anywhere).
- Contract violated: graceful shutdown must terminate.
- Proposed fix: per-handler timeout option + shutdown grace deadline after which tasks are aborted. Impact: new builder options (additive); default grace changes shutdown latency.
- Review: running.

### B5-D04 — BUG · medium
- Location: dispatch future + `ShutdownToken` (`utils/shutdown_token.rs:138-163`); dedupe with B6-D08.
- Repro: drop/cancel the `dispatch()` future mid-run → token left non-Idle → second `dispatch()` panics; worker tasks detached/leaked.
- Contract violated: Dispatcher must be reusable or fail cleanly; cancellation must not brick.
- Proposed fix: Drop/reset guard returning token to Idle; own worker tasks in a JoinSet aborted on drop. Impact: panic→error/ok transition (improvement).
- Review: **corrected** — bricking confirmed (no `Drop` impl, dispatcher.rs:431-463), but detach windows for send/ctrlc/idle-cleanup were closed by #771/#774; residual is core task ownership.

### B5-D05 — SECURITY · medium
- Location: default logging error handlers in dispatcher (`error_handlers.rs` consumers).
- Repro: default handler prints full `Update` Debug incl. message text/chat/user data into logs.
- Contract violated: no private payloads in logs by default (root AGENTS.md).
- Proposed fix: summarized default logging (ids/kinds/counts), opt-in verbose. Impact: log-format break for scrapers (note in changelog).
- Review: running.

### B5-D06 — BUG · medium
- Location: dispatcher drop paths (distribution panic, malformed quarantine, dialogue storage errors).
- Repro: malformed update quarantined / storage fails → update dropped without reaching configured error handler (masked as "unhandled"/silent).
- Contract violated: all drop paths must route through error policies.
- Proposed fix: funnel every drop through on_error with typed reason. Impact: handler-visible error volume increases (correctness-positive).
- Review: running.

### B5-D07 — SPEC_VIOLATION · medium
- Location: distribution key function vs dialogue key derivation.
- Repro: custom `distribution_function` whose key ≠ dialogue key → same dialogue processed concurrently by two workers → state races, despite ordering promises.
- Contract violated: per-dialogue ordering guarantee (documented) silently conditional on key equality.
- Proposed fix: derive/select keys from one source, or document + debug-assert equality when both custom. Impact: API clarification; possible breaking if keys unified.
- Review: running.

### B5-D08 — FALSE_POSITIVE (fixed) · low
- Location: `worker_queue_size` builder.
- Originally: `.worker_queue_size(0)` accepted → panic in dispatch loop.
- Review verdict: **REFUTED — fixed**: `config_limits.rs:3-5`, `try_worker_queue_size` (`dispatcher.rs:170-179`), tests pass on `60ef6e74` (B5-review.md). Excluded from fix queue per re-verification policy.
- Impact: none (already fixed upstream of base).

### B5-D09 — ARCHITECTURE · low
- Location: idle-worker retention/eviction in dispatcher.
- Repro: one burst raises historical peak → workers retained forever at peak; cleanup uses stale-prone heuristics + sequential awaits in loop.
- Contract violated: resource retention should track current load, not monotonic history.
- Proposed fix: decaying retention metric; concurrent cleanup outside loop. Impact: churn vs memory tradeoff.
- Review: running.

### B5-D10 — BUG · low
- Location: `dispatching/dialogue.rs` `get_or_default` (B9: Lean-proved at u64 instance only).
- Repro: `get_or_default` returns value X but stored value differs (generic D, Clone/default edge paths outside Lean boundary).
- Contract violated: get_or_default postcondition (returned == stored).
- TG: none. Upstream: dialogue fork/upstream-shared.
- Proposed fix: store-then-return-readback or prove generic instance; integration test with non-u64 D. Impact: possible extra storage round-trip.
- Review: running.

### B5-D11 — SPEC_VIOLATION · medium
- Location: dialogue `enter` across backends (`atomic-dialogue-storage` feature does not include all backends).
- Repro: backend without atomic enter → `Unsupported` fallback: non-atomic check-then-act on miss; undecodable stored data → stuck forever.
- Contract violated: atomic enter invariant must hold uniformly or fail loudly at startup.
- Proposed fix: startup capability check per backend; error on undecodable instead of stuck. Impact: some backend/feature combos become startup errors (breaking, document).
- Review: **confirmed with backend matrix** — conditional recovery exists only for SQLite (`sqlite_storage.rs:198-383`); Redis/Postgres never classify decode errors (recovery unreachable); InMem legacy upsert. Merged #774 snapshots (`in_mem_storage.rs:76-87`) do not change `enter` (read-path of one backend). `dialogue.rs` byte-identical post-B5.

### B5-D12 — BUG · low
- Location: panic classification in dispatcher loop.
- Repro: error_handler itself panics → reported as handler panic; default_handler panic similarly misattributed.
- Contract violated: panic source attribution in error policies.
- Proposed fix: catch_unwind boundaries per phase with tagged panic origin. Impact: error-kind changes.
- Review: running.

### B5-D13 — BUG · low
- Location: ctrl-c handler spawn in dispatcher builder.
- Repro: build N dispatchers → N leaked ctrl-c tasks; task can die silently (second ctrl-c unhandled).
- Proposed fix: tie task lifetime to dispatch run; surface death via log/result. Impact: lifecycle tightening.
- Review: running.

### B5-D14 — BUG · low
- Location: `dispatch_with_listener` bootstrap.
- Repro: bootstrap `expect` panics on listener setup failure; user-supplied Me/Bot dependencies silently overwritten by bootstrap injection.
- Proposed fix: fallible bootstrap returning error; dependency injection precedence documented + non-overwriting. Impact: signature change (breaking) or additive fallible variant.
- Review: running.

### B5-D15 — PERFORMANCE · low
- Location: per-update handling (`DependencyMap` clone, watch subscription per iteration, filter clones).
- Repro: benchmark per-update handling → allocations scale with dependency count per update.
- Contract violated: no needless per-item cloning (root AGENTS.md perf rules); needs measurement before/after per policy.
- Proposed fix: Arc-share DependencyMap; hoist subscription. Impact: perf-only; verify with bench.
- Review: running.

### B5-D16 — DOC · low
- Location: dispatching docs/surface (`stack_size` dead, TODOs, opaque `DefaultKey`, cloudflare/turso storage not re-exported despite features).
- Proposed fix: remove/document dead surface; align re-exports with feature claims. Impact: minor API additions; removals breaking (deprecate first).
- Review: running.

### B5-D17 — BUG · low
- Location: `crates/teloxide/src/backoff.rs` (no jitter; reverified absent on `60ef6e74`).
- Repro: N pollers hit 429 simultaneously → synchronized retries thundering-herd Telegram.
- TG: flood-control retry_after (ResponseParameters) — jitter is standard client practice, docs silent on client policy.
- Proposed fix: full-jitter backoff. Impact: retry timing distribution changes (improvement).
- Review: running.

### B5-D18 — BUG · low
- Location: `LoggingErrorHandler` (`error_handlers.rs`).
- Repro: log line emitted eagerly at handler construction, before its future is polled → logs for errors never awaited / duplicated under cancellation.
- Proposed fix: log inside the future's poll. Impact: log timing semantics.
- Review: running.

## B5R — missed by B5, found by independent review (5, all low)

### B5R-01 — ARCHITECTURE · low
- Location: worker cancellation paths after #771/#774.
- Repro: idle-cleanup aborts workers; shutdown-drain on host detaches them; Emscripten aborts everywhere; aborting a busy worker in its receive-window goes unreported. Path-dependent semantics for the same logical operation.
- Contract violated: uniform cancellation semantics.
- Proposed fix: one documented cancellation policy per phase + reporting. Impact: semantics unification.
- Review: found by reviewer.

### B5R-02 — BUG · low
- Location: `dispatcher.rs:408-410,1019` — Ctrl-C spawned in `build()`.
- Repro: build dispatcher outside a tokio runtime → panic at build time.
- Proposed fix: spawn ctrl-c handling at dispatch start (or fallible build). Impact: build-time behavior.
- Review: found by reviewer.

### B5R-03 — BUG · low
- Location: `distribution.rs:34-36`; `get_chat_id.rs:23-27`.
- Repro: `business_connection` updates match neither ordering key extraction nor dialogue chat-id → fall outside ordered/dialogue processing, undocumented.
- TG: Update kind `business_connection` exists in API; client routing is teloxide policy.
- Proposed fix: route explicitly or document exclusion. Impact: routing completeness.
- Review: found by reviewer.

### B5R-04 — BUG · low
- Location: `stop.rs:62-71` waker handling; `dispatcher.rs:641`.
- Repro: user waker panics during wake → wakeups lost, dispatch loop can die silently.
- Proposed fix: catch_unwind around waker invocation. Impact: robustness.
- Review: found by reviewer.

### B5R-05 — ARCHITECTURE · low
- Location: `dispatcher.rs:1320-1322` — unknown panic payloads `mem::forget`-ed without bound or metric.
- Repro: repeated unknown panics leak payloads unbounded, invisible operationally.
- Proposed fix: bounded forget with counter metric. Impact: memory/observability.
- Review: found by reviewer.

## B4 — codegen / serde_multipart (15)

Common: base `00e24f93`; pipeline frozen HTML → DOM lane → JSON IR →
`schema_from_ir`+overrides → `#[test]` generators (check-only default).
TG sections noted per candidate where wire-relevant.

### B4-D01 — CODE_SMELL · medium
- Location: `crates/teloxide-core/src/serde_multipart/mod.rs:13-15`; `unserializers.rs:1-3`; `unserializers/input_file.rs:107`.
- Repro: grep `mod unserializers` → absent; `bytes.rs`/`string.rs` missing on disk; macro `forward_to_unsuported_ty!` undefined repo-wide; embedded test never runs.
- Contract violated: dead code must not advertise live coverage; module tree honesty.
- TG: none. Upstream: fork multipart module.
- origin/next: reverified — undeclared, files present (orphan persists). Proposed fix: delete both files, or restore+wire+test. Impact: none (dead code removal).
- Review: running.

### B4-D02 — BUG · medium
- Location: `serde_multipart/mod.rs:50-65`; `serializers.rs:310-493`; `types/input_file.rs:575-593`.
- Repro: shared-reader `InputFile` over a slow/infinite `AsyncRead` → whole stream materialized into `Vec<Bytes>` with no ceiling before upload starts.
- Contract violated: resource limits before materialization (root AGENTS.md). Same root as B1-D09 (dedupe: one fix unit).
- TG: upload size caps exist server-side (fetched: 50 MB multipart non-photo) but client must bound first. Upstream: fork multipart.
- Proposed fix: explicit caps (attachments count, per-part/total bytes, reader total) with typed error; document in module docs. Impact: previously-accepted giant uploads now error locally (documented behavior change).
- Review: running.

### B4-D03 — SPEC_VIOLATION · medium
- Location: `serde_multipart/mod.rs:108-115`; test `integration_tests.rs:834-855`; conceded in `types/input_file.rs:216-217`.
- Repro: same post-init clone used twice (media + thumbnail) → two form parts with identical `attach://` name in one request (test pins this).
- Contract violated: wire runbook invariant "exactly one intended multipart part named `<id>`" (`docs/development/wire.md:15`).
- TG: TG multipart semantics for duplicate part names are not documented (TG-SILENT on duplicates) — teloxide's own invariant is the violated contract, not a TG promise. Upstream: fork.
- Proposed fix: dedupe by attach id at collection (first wins; resolve differing-filename clones deliberately), or document duplicate-name support with TG evidence. Impact: wire change for repeated-clone shapes (previously undefined server interpretation).
- Review: running.

### B4-D04 — ARCHITECTURE · medium
- Location: `serde_multipart/mod.rs:33-47`; traversal impls `requests/multipart_payload.rs:15-117`, `local_macros.rs:393-407`.
- Repro: hand traversal misses a field → `attach://` reference with no part (or orphan part) detected only by per-payload tests, never at runtime.
- Contract violated: attach/part correspondence (C7) enforced by construction claim, verified by nothing.
- TG: `attach://` scheme is TG-defined for multipart file references. Upstream: fork.
- Proposed fix: runtime/debug verification multiset(collected ids) == multiset(serialized attach ids). Impact: small CPU per multipart request; catches divergence classes.
- Review: running.

### B4-D05 — SPEC_VIOLATION · medium
- Location: `ron_check.rs:414-440,722-739`; `rust_types_check_codegen.rs:1559-1669`.
- Repro: mutate method string-enum / object integer range / bool requiredness / union membership in IR → schema checks stay green (pinned by tests asserting absence of errors; comments label "KNOWN GAP (#250)").

- Contract violated: schema_check must detect API-constraint loss against official TG docs (authoritative per AGENTS.md).
- TG: method pages define enums/ranges (e.g. sendMessage text 1–4096). Upstream: fork codegen checks.
- Proposed fix: track each pin as issue vs DOM-lane checker; until fixed, state unchecked dimensions in `schema_check.rs` docs. Impact: test/docs only until checker lands.
- Review: running.

### B4-D06 — CODE_SMELL · low
- Location: `schema_overrides.json` patch_ty (11 entries) vs hard-coded `patch.rs:264-320`; `schema_from_ir.rs:306-311` admits JSON copy is not applied.
- Repro: edit one table only → generated public types (`Url`/`DateTime`) silently change or generation breaks confusingly; no equivalence test exists.
- Proposed fix: single authoritative table (apply JSON in generate) or equivalence test. Impact: generator-internal.
- Review: running.

### B4-D07 — CODE_SMELL · low
- Location: `payloads/codegen.rs:1519-1545` (HashSet<String> joins); `rustfmt.toml` (reorder_imports unset).
- Repro: run generator locally with non-pinned rustfmt → spurious stale-file failure or churn; determinism rides on rustfmt's import sorting masking randomized HashSet order.
- Proposed fix: BTreeSet in generators; pin `reorder_imports=true`. Impact: generator-only.
- Review: running.

### B4-D08 — BUG · low
- Location: `codegen.rs:72` — `var_os("TELOXIDE_CODEGEN_WRITE").is_some()`.
- Repro: `TELOXIDE_CODEGEN_WRITE=0 cargo test` → every generator test writes sources (docs prescribe `=1`).
- Contract violated: check-only safety property ("CI and a failed unit test never mutate sources").
- origin/next: reverified present. Proposed fix: require exact trimmed value `"1"`. Impact: local-dev workflow only.
- Review: running.

### B4-D09 — BUG · low
- Location: `codegen.rs:146-166` (`min_prefix`, `to_uppercase`); callers `local_macros.rs:2170-2177`.
- Repro: add a method param pair `chat`+`chat_id` both needing Into conversion → generator panics "there is no different prefix".
- Contract violated: generator must handle prefix-related names (correct distinguishing prefix exists).
- Proposed fix: return shorter string when one is prefix of other; unit-test pairs/empty. Impact: generator-only.
- Review: running.

### B4-D10 — BUG · low
- Location: `schema_from_ir.rs:49-71,280-282,297-298,373,440`.
- Repro: malformed IR (unknown kind/missing name) lowers to Schema with `"?"`/`""`/`"10.5"` defaults and Ok — detection deferred to a second lowering sharing the IR.
- Proposed fix: return Err for unknown kinds/missing names/category/version. Impact: generator robustness.
- Review: running.

### B4-D11 — CODE_SMELL · low
- Location: `schema_from_ir.rs:171-191,363,374,421,433-444`; `convert.rs:3-5`; `codegen.rs:146-149` vs `patch.rs:259-262`; duplicated ~100-line prefix algorithm (`local_macros.rs:2141-2257` vs `requests/requester.rs`).
- Repro: N/A (dead computed values, unread fields, twice-implemented helpers).
- Proposed fix: delete dead items; extract single helpers. Impact: generator-internal, output must stay byte-identical (check-only tests prove).
- Review: running.

### B4-D12 — DOC · low
- Location: `patch.rs:190-204` (Replace = str::replace, no occurrence assert); `codegen.rs:123-135` (empty duplicate-marker panic, "Coulnd't").
- Repro: IR wording drift → doc patches silently no-op; no check compares doc markdown.
- Proposed fix: assert exactly-one replacement for exact targets; informative panics. Impact: generator diagnostics.
- Review: running.

### B4-D13 — BUG · low
- Location: `types/input_file.rs:367-377,409-412,561-566`; `errors.rs:47-71`.
- Repro: `File::open` failure surfaces mid-body during reqwest send (ambiguous-outcome retry hazard); wasm unsupported source maps to bare `Io` so `is_multipart_serialization_error()` lies false for a config error.
- Proposed fix: open files eagerly at part construction; route wasm error through non-Io wrapping. Impact: error timing/classification changes (safer retries).
- Review: running.

### B4-D14 — CODE_SMELL · low
- Location: generated test template `rust_types_check_codegen.rs:1025-1162`; `codegen.rs:37,151-156`.
- Repro: `cargo test` on packaged teloxide-core (no `tools/`/`docs/` at relative paths) → panic in test_rust_objects; rustfmt.toml resolved via hard-coded `../../`.
- Proposed fix: embed fixtures via include_str!; workspace-root discovery for rustfmt.toml. Impact: packaging testability.
- Review: running.

### B4-D15 — DOC · low
- Location: `docs/development/bot-api.md:7-8`; `tools/bot-api-dom/README.md`.
- Repro: runbook still names deleted `schema.ron`/`custom_v2.json` as sources of truth, contradicting crate AGENTS.md (canonical JSON IR).
- Proposed fix: update both docs to post-cutover reality. Impact: docs-only.
- Review: running.

## B2R — missed by B2, found by independent review (3)

### B2R-01 — SPEC_VIOLATION · high
- Location: `requests/validation.rs:795` (allows any source); `bot/api.rs:2188` JsonRequest; **no `MultipartPayload` impl exists at all** for EditEphemeralMessageText.
- Repro: edit ephemeral text with local-file rich media → dangling `attach://`, and no user workaround exists (unlike Inline/Draft which correctly forbid uploads at validation.rs:788-794).
- Contract violated: upload-allowed content must be reachable as multipart; validation must not promise what transport cannot deliver.
- TG: editEphemeralMessageText carries rich message content with media (same attach:// family as B2-D01).
- Proposed fix: implement MultipartPayload + MultipartRequest mapping (same enumeration test as B2-D01 covers it), or forbid uploads in validation like Inline/Draft. Impact: wire fix; assoc-type change.
- Review: found by reviewer (B2-review.md).

### B2R-02 — BUG · low
- Location: throttle retry loop (`RetryAfter=0`).
- Repro: server returns retry_after=0 repeatedly → tight infinite retry loop (amplifies B2-D09).
- Proposed fix: minimum backoff floor even for 0 hints. Impact: timing only.
- Review: found by reviewer.

### B2R-03 — SECURITY · low
- Location: `payloads/send_invoice.rs:44`, `payloads/create_invoice_link.rs:36`; verbose trace in `adaptors/trace.rs`.
- Repro: `TRACE_REQUESTS_VERBOSE` on Invoice sends → `provider_token` logged in full (extends B2-D13 beyond secret_token).
- Proposed fix: redact provider_token (and audit all credential-shaped fields) in verbose formatter. Impact: log format.
- Review: found by reviewer.

## Pending (not yet candidates)

Batches B1 (types — the most TG-heavy), B2, B4, B5, B7, B8 still running;
independent reviews of B3 and B9 running. Their candidates will be appended
here with TG verdicts before any fix is proposed.
