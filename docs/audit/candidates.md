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

## Pending (not yet candidates)

Batches B1 (types — the most TG-heavy), B2, B4, B5, B7, B8 still running;
independent reviews of B3 and B9 running. Their candidates will be appended
here with TG verdicts before any fix is proposed.
