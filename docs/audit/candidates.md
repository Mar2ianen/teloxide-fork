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

## B6 — listeners / utils / drafter (13) — backfill dossiers

> Independent review complete (B6-review.md, on `60ef6e74`): D05 **refuted**
> (fully fixed by #766); D01 confirmed-inherited; D08 confirmed+extended;
> D04/D10/D11/D12 corrected; **new high B6R-01** contradicts B6's "no high".
> Base `00e24f93` unless noted.

### B6-D01 — SECURITY · medium
- Location: `crates/teloxide/src/update_listeners/webhooks/axum.rs:325-328` (identical on `60ef6e74` and upstream master:174 — **inherited**).
- Repro: `axum_no_setup` with `secret_token=None` → any POST accepted (`None == None` passes); the doc example itself uses `None`.
- TG: `setWebhook` — secret optional, header sent only "if specified" (fetched). Behavior is TG-consistent when unset; the defect is teloxide's silently-insecure default ergonomics.
- Proposed fix: require secret for internet-facing setup helper (or loud warning + rename), constant-time compare (with D02). Impact: API tightening (breaking for no-secret users — intended).
- Review: **confirmed (inherited)**.

### B6-D02 — SECURITY · low
- Location: axum.rs secret comparison (FIXME in source, still present on new base).
- Repro: timing side-channel on secret comparison (network-adjacent, low exploitability).
- Proposed fix: constant-time equality (subtle crate already in workspace graph via auth). Impact: none visible.
- Review: **confirmed**.

### B6-D03 — BUG · low
- Location: axum webhook body handling. Body-size limit only implicit axum default (2 MiB), undocumented and untested.
- Proposed fix: explicit `DefaultBodyLimit` + documented limit + oversized-body test. Impact: behavior documented; limit choice is policy.
- Review: **confirmed**.

### B6-D04 — BUG · low
- Location: `axum()` setup path (detached spawned server, `expect` on serve).
- Reviewer correction: mechanism yes, impact no — dispatcher finishes with Ok silently rather than hanging. Residual: delete-on-stop can be lost on serve-error path.
- Proposed fix: propagate serve errors; ensure delete_webhook attempted on shutdown paths. Review: **corrected**.

### B6-D05 — FALSE_POSITIVE (fixed) · low
- Review verdict: **refuted** — merged #766 closed the bypass fully: `validate`/`try_build` (polling.rs:180-214), builder `#[non_exhaustive]`, test over all 256 limit values passes. Excluded per re-verification policy.

### B6-D06 — SPEC_VIOLATION · low
- Location: `webhooks::Options` public fields bypass secret/range/path validation (same class B6-D05 had, still open here).
- Proposed fix: validated construction mirroring polling's fix. Impact: API tightening.
- Review: **confirmed**.

### B6-D07 — BUG · low
- Location: polling vs webhooks `hint_allowed_updates` handling.
- Repro: same listener hint silently overwritten by polling, entirely ignored by webhooks.
- TG: allowed_updates documented for both methods (fetched getUpdates/setWebhook); the hint API divergence is teloxide-internal.
- Proposed fix: uniform hint semantics or documented divergence. Review: **confirmed**.

### B6-D08 — BUG · low
- Location: `crates/teloxide/src/utils/shutdown_token.rs:138-163` (panic text still at :140 on new base); same root as B5-D04.
- Repro: cancel dispatch future → token non-Idle → re-dispatch panics; reviewer extends: `shutdown()` futures can also wedge forever (not only panic on re-dispatch).
- Proposed fix: reset-on-drop / wedged-shutdown resolution (shared fix unit with B5-D04). Review: **confirmed+extended**.

### B6-D09 — CODE_SMELL · low
- Location: drafter terminal machine (`machine/terminal.rs`): commit/finish near-duplicated (~375 lines each) + 3 cleanup variants.
- Proposed fix: single parameterized terminal routine. Impact: internal refactor; behavior must stay identical (existing drafter tests).
- Review: **confirmed**.

### B6-D10 — BUG · low
- Location: drafter mutex/poison handling around user callbacks.
- Reviewer correction: core stands, some facets fixed after B6. User-callback panic contracts for observers still undocumented.
- Proposed fix: poison recovery + documented callback panic contract. Review: **corrected**.

### B6-D11 — PERFORMANCE · low
- Location: drafter preview snapshot path.
- Reviewer correction: core stands (snapshot taken/cloned twice per attempt; user snapshot() may run twice with different results), some facets fixed since B6.
- Proposed fix: single snapshot per attempt. Impact: halves snapshot cost; consistency fix. Review: **corrected**.

### B6-D12 — ARCHITECTURE · low
- Location: `InProcessRateLimiter` (drafter/limiter.rs): unbounded waiter list, O(n) rescans, yield-spin priority path, silent permit fallback.
- Reviewer correction: core stands, facets partially fixed. Proposed fix: bounded waiters + efficient wakeup. Review: **corrected**.

### B6-D13 — CODE_SMELL · info
- Location: duplicated helpers (`has_uri_scheme`, `escape_html`, three `Parsed*` types) across utils/sugar; dead feature surface `webhooks` without axum.
- Proposed fix: single helpers in owning crate; prune or wire the feature. Review: **confirmed**.

## B6R — missed by B6, found by independent review (6)

### B6R-01 — BUG · high
- Location: `crates/teloxide/src/update_listeners/polling.rs:564-567` → fallthrough `:611-648`.
- Repro (reviewer temporary test, run then deleted): `poll_next` creates the next request in the same call that accepted a normal batch, with offset frozen before buffer delivery → request #2 goes out with `offset=0`; consumer receives `[10, 11, 10]` — every drained batch delivered twice, watermark regresses. All 16 existing polling tests pass because they stop/drop before polling the prefetch (masking).
- Contract violated: getUpdates offset semantics (TG: "recalculate offset after each server response"; offset = highest received id + 1, fetched) and at-most/at-least-once delivery expectations of listeners.
- TG: getUpdates offset contract (official, fetched). Upstream: polling listener is upstream-descended; regression shape to be treated as fork-introduced until upstream parity checked.
- Proposed fix: recompute offset at prefetch time from delivered watermark; add regression test with scripted HTTP transport driving ≥3 polls (existing scripted-HTTP harness). Impact: duplicate-delivery elimination; handlers relying on dedupe unaffected.
- Review: **found by reviewer, probe-reproduced**.

### B6R-02 — BUG · medium
- One-shot webhook listener: re-dispatch returns silent Ok without processing (listener consumed). Fix: error or reusable listener semantics documented. Review: found by reviewer.

### B6R-03 — BUG · medium
- `polling_default` swallows `delete_webhook` failure → eternal 409-conflict loop against TG (webhook still set server-side). Fix: surface/retry with backoff + log. Review: found by reviewer.

### B6R-04 — BUG · low
- `backoff_strategy` panic inside `poll_next` has no contract (panic propagates through stream poll). Fix: document or contain. Review: found by reviewer.

### B6R-05 — BUG · low
- `ClosableSender` poison-unwrap path. Fix: poison recovery. Review: found by reviewer.

### B6R-06 — CODE_SMELL · low
- `ParseError` (rich-text time utils) lacks `#[non_exhaustive]` — adding variants breaks downstream exhaustive matches. Fix: annotate (breaking-once, then stable). Review: found by reviewer.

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

> Independent review complete (B7-review.md, on `60ef6e74`): 8 confirmed,
> 3 confirmed+extended (D08, D14 Turso busy_timeout discarded at two sites;
> D15 unconditional lease-capability asserts), 2 corrected, D05
> mechanism-corrected (byte classification in sqlite_path_policy.rs:20-27;
> `./` prefix in sqlite_v2.rs:48-50 kills URI recognition), **D04 refuted
> on current base** (typed DEL at redis_storage.rs:70-74; B7 was right at
> old base). D01 **corrected, High stands**: SQLite probe-confirmed; PG
> proven by sqlx-core 0.9.1 source (pool return = ping only); Turso half
> refuted (WAL-drop clean). D02 extended: deadline_unix_ms wraps on all
> backends incl. renew. New: B7R-01…06. Priority: D01 incl. B7R-01 first.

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

## B3 — transport / outbound (17) — backfill dossiers

> Independent review complete (B3-review.md): D01/D02/D05/D07 **confirmed**
> (D01 with empirical repro), D03 confirmed-with-corrections, **D06
> corrected to low** (documented contract #404). Base `00e24f93`;
> re-verified on `60ef6e74` where noted. Upstream: transport/Bot descend
> from upstream teloxide; outbound scheduler/outbox are fork-new.

### B3-D01 — BUG · high
- Location: `crates/teloxide-core/src/outbound/scheduler.rs:1366-1408` (promote), `:1442-1471` (rearm), `:2350-2359` (next_deadline), `actor.rs:1250-1270` (365d sleep), const at `scheduler.rs:41`.
- Repro (reviewer probe): parked jobs in a reserved window stall indefinitely; promote advances exactly one head per tick, re-armed `until == now` is ignored by `next_deadline`, actor sleeps ~365 days. Escape paths exist but all require external events (snapshot / set_limits / owner cancel) — no autonomous rescue.
- Contract violated: scheduler liveness (every admitted job must eventually be offered a grant absent external blockers).
- TG: none (client-internal scheduling). origin/next: mechanism present (reverified: BLOCKED_FOREVER_DELAY + one-head comment).
- Proposed fix: promote until queue head deadline > now (loop), and treat `until <= now` re-armed reservations as immediate wakeups in next_deadline. Alternatives: deadline-driven promotion loop with bounded iterations. Impact: scheduling latency only; API unchanged.
- Review: **confirmed**.

### B3-D02 — BUG · medium
- Location: `scheduler.rs:1618-1627` (re-park behind job3); pinning test `bounded_model_reservation_succession_inverts_fifo` (`scheduler.rs:5391-5430`, re-run PASS by reviewer).
- Repro: reservation succession yields grant order `[0,1,3,2]` — FIFO within effective priority violated.
- Contract violated: documented FIFO within effective priority (`scheduler.rs:7-13`).
- Proposed fix: succession must reinsert at original queue position by enqueue sequence. Impact: ordering semantics change (correction).
- Review: **confirmed**.

### B3-D03 — BUG · medium
- Location: outbound actor panic handling; Instant arithmetic on penalty durations.
- Repro: actor panic swallowed (silent death of scheduling); extreme durations approach Instant overflow. Reviewer corrections: server RetryAfter is `Seconds(u32)` (~136 years → freeze, see B3R-01, not overflow-panic); panic hook does print to stderr; lane debug_assert unreachable via public API.
- Proposed fix: surface actor death as typed error + restart policy; clamp durations. Impact: error visibility.
- Review: **confirmed with corrections**.

### B3-D04 — BUG · medium
- Location: `net/request.rs` response body read.
- Repro: unbounded response materialization into memory (no size cap before allocation).
- TG: no response-size promise (getUpdates limit is count-based 1–100); local resource policy.
- Proposed fix: cap bytes with typed error (chunked read with limit). Impact: oversized responses now error locally (documented).
- Review: confirmed (batch); reviewer sampled.

### B3-D05 — BUG · medium
- Location: `net/request.rs:20,135-140`.
- Repro: any 5xx sleeps fixed 10 s *before* body read; HTTP status and `error_code` otherwise discarded. Reviewer adds: native path also eats the 17 s budget (not only workers).
- TG: error envelope (fetched): `error_code` contents "subject to change"; `parameters` (retry_after) "can help automatically handle" — discarding loses handler-relevant data. Verdict TG-SILENT (policy), candidate stands as robustness.
- Proposed fix: read body first (bounded), classify by error_code/retry_after, sleep only where policy says. Impact: latency on 5xx paths.
- Review: **confirmed**.

### B3-D06 — CODE_SMELL · low (corrected from medium)
- Location: `net.rs:83-88` (17 s default); `timeout_hint` plumbing in payloads.
- Reviewer correction: facts right, but this is a **documented, test-pinned contract (#404)** — payload.rs:33-40 + timeout_hint_contract.rs. Dead plumbing, not a Medium defect. No fix proposed beyond removing/documenting the dead hint path (maintainer decision).
- Review: **corrected**.

### B3-D07 — BUG · medium
- Location: `outbound/adaptor.rs:81-103` vs `errors.rs:170-192`.
- Repro: `OutboundRequestError` drops the source chain and `is_api_error()` classification (definite-server-answer guard) — downstream retry logic loses the ambiguity signal; no in-repo caller affected.
- Proposed fix: preserve source + classification on the outbound error type. Impact: error-type surface addition.
- Review: **confirmed**.

### B3-D08 — ARCHITECTURE · low
- Location: outbound actor channels. Backpressure bound weaker than documented: unbounded lifecycle channel + up to 2× queue capacity of pending work pending. Fix: unify bounds, document actual worst case. Review: confirmed (batch).

### B3-D09 — PERFORMANCE · low
- Location: `InMemoryOutboxStore` (outbox.rs). Retains every record forever; scans/sorts all records per claim. Fix: eviction/claim index (open PR #728 touches outbox area). Review: confirmed (batch).

### B3-D10 — BUG · low
- Location: outbox worker reschedule path. Scheduler-unavailable reschedules have no attempt budget → indefinite redelivery loop. Fix: attempt budget + dead-letter surfacing. Review: confirmed (batch).

### B3-D11 — SECURITY · low
- Location: token redaction paths outside `From<reqwest::Error>`. Gaps where URLs with token segment can surface unredacted. Fix: single redaction choke point. Review: confirmed (batch).

### B3-D12 — BUG · low
- Location: outbox worker boundary. Error source() lost crossing the worker boundary. Fix: carry source chain. Review: confirmed (batch).

### B3-D13 — BUG · low
- Location: `bot/download.rs:28-92` vs `net/download.rs:106-165`. Local Bot API download inconsistent between `download_file` and `download_file_stream`; network path never flushes destination. TG local-server file paths documented (fetched) — intent consistent, implementation divergent (+B3R-02 containment). Fix: unify paths, flush+sync policy documented. Review: confirmed (batch).

### B3-D14 — PERFORMANCE · low
- Location: adaptor/scheduler/envelope hot paths. Unneeded clones/allocations (partly addressed by merged #721 boxing AcquireInner). Fix: measure-first per hot path. Review: confirmed (batch), residue unassessed.

### B3-D15 — ARCHITECTURE · low
- Location: outbound types. Workers-target assumptions enforced nowhere in types (Emscripten fetch path selected by cfg in net layer). Fix: type-level or documented assumptions. Review: confirmed (batch).

### B3-D16 — BUG · low
- Location: `Bot::new`/`from_env` (bot.rs:71-157). Public constructors panic on env/TLS/proxy failures; no fallible alternative. Fix: `try_new` fallible constructors (additive). Review: confirmed (batch).

### B3-D17 — ARCHITECTURE · low
- Location: RetryAfter penalty scope in scheduler. Penalties always follow request scope (documented temporary policy). TG: retry_after = seconds only, no scope (fetched ResponseParameters). Fix: maintainer decision on scope semantics + clamp (cf. B3R-01). Review: confirmed (batch).

## B2 — payloads / requests / adaptors (14)

> Independent review complete (B2-review.md, on `60ef6e74`): **8 confirmed**
> (D02, D05, D06, D07, D08, D09, D11, D14), **6 corrected** (D01 split
> confirmed; D03 → low; D04 second empty-edit sibling; D05 depth-cap
> insufficient — Drop/Clone recursive too, plus missed
> `validate_rich_button_label`; D10 mechanism corrected — `last_queue_full`
> not held during callback, `on_queue_full` is; D12/D13 confirmed-as-notes),
> 0 refuted. Per-card "Review: running" lines below are superseded by this
> summary and B2-review.md. Reviewer tests PASS (validation/multipart/
> cache_me 39, replace_sticker_wire 3, codegen drift 2); deep-recursion and
> !Send compile probes NOT RUN.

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

> Independent review complete (B4-review.md, on `60ef6e74`): **0 refuted**.
> Confirmed: D01–D04, D06–D08, D13, D15; extended: D05 (undercounted
> sub-gaps), D09, D12 (hazard already realized → B4R-01), D14. **Corrected:
> D10** (fallbacks real but mostly fail-loud end-to-end via other gates;
> truly silent only tg_category/version defaults) and **D11** (BCI
> sub-claim refuted: workaround only in local_macros.rs copy, currently
> unreachable → B4R-03; `is_multipart_param` never called at all). New:
> B4R-01…06 incl. **B4R-05 CRLF header injection via InputFile filename**
> (probe-verified). Reviewer tests PASS (serde_multipart now 33).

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

## B8 — small crates: teloxide-auth (13)

Common: base `00e24f93`; batch ran `--all-features --lib` PASS (auth 48 tests).
TG: OAuth/OIDC are not Bot API — verdicts N-A unless noted (Telegram identity
initData path noted in D01). Upstream: auth crate is fork-new.

### B8-D01 — SECURITY · medium
- Location: `crates/teloxide-auth/src/oidc.rs:132-222`.
- Repro: hostile JWKS/id_token → full JSON parse + base64 decode of `n`/`e` before size caps (caps apply after zero-trimming); token segments uncapped (unlike initData's 8 KiB cap, telegram.rs:158-160).
- Contract violated: enforce resource limits before materialization on all pre-auth inputs.
- Proposed fix: cap token length, JWKS bytes, decoded segment lengths pre-decode. Impact: rejects absurd inputs only.
- Review: running.

### B8-D02 — SECURITY · low
- Location: `oidc.rs:162-175`. RSA params: maximum exists, no minimum modulus/exponent sanity; a compromised/misconfigured JWKS can pin a factorable key (mitigated: JWKS is consumer-supplied/trusted).
- Proposed fix: minimum modulus bits + odd exponent ≥3 in loader. Impact: rejects weak JWKS keys.
- Review: running.

### B8-D03 — SECURITY · low
- Location: `oidc.rs:274-283`. Trait `verify` silently passes `expected_nonce=None` — nonce-issuing flows lose replay binding without error (documented in comment, invited by trait shape).
- Proposed fix: loud trait docs or separate nonce-requiring trait; consider error when nonce was issued. Impact: API design decision.
- Review: running.

### B8-D04 — CODE_SMELL · low
- Location: `identity.rs:105-116`. `random_token(0)` returns empty string; per-byte `rand` draws into Vec; per-byte hex Strings in sha256_hex.
- Proposed fix: fill_bytes boxed slice, debug_assert >0, single capacity-64 hex buffer. Impact: perf on every token op.
- Review: running.

### B8-D05 — PERFORMANCE · medium
- Location: `oauth.rs:836,1040,1067-1081,1147-1150`.
- Repro: rotate a token family repeatedly → `token_hashes` append-only (2/rotation), every rotation revokes over full history O(n), lifetime O(n²) + ever-growing JSON record cloned per CAS retry.
- Contract violated: bounded retention (root AGENTS.md resource rules).
- Proposed fix: track only live access hashes; prune on rotation. Impact: storage-write reduction; format-compatible if additive.
- Review: running.

### B8-D06 — BUG · medium
- Location: `oauth.rs:846-858,1067-1081` (doc claim at :976-978).
- Repro: backend CAS exhausts retries during rotation revocation → `let _ =`/`continue` swallows; superseded access token stays valid until expiry; family NOT revoked on rotation path, contradicting documented semantics.
- Proposed fix: propagate or log-and-reconcile + failing-backend test. Impact: error visibility.
- Review: running.

### B8-D07 — BUG · low
- Location: `oauth.rs:806-818`. Auth code minted before take-once CAS → losing concurrent polls + CAS retries insert orphan CodeRecords (plaintext discarded). Fail-closed, storage-bloating.
- Proposed fix: claim first with pre-generated hash, insert once. Impact: storage writes.
- Review: running.

### B8-D08 — BUG · low
- Location: `oauth.rs:676-705,778-799,1321-1325`.
- Repro: crash between the 3 record writes → confirm-pending record with no expiry; poll returns Pending forever (expiry checked only on confirm record).
- Proposed fix: store expiry in pending record; return Expired past it. Impact: format addition (additive field).
- Review: running.

### B8-D09 — BUG · low
- Location: `oauth.rs:1135-1180`. Hashes appended to family before token insert → failure between leaves dangling hashes forever; refresh-insert collision after access-insert leaves half-pair. Fail-closed validation.
- Proposed fix: insert tokens first then family-append (inverse orphan window) or cleanup. Impact: failure-window tradeoff.
- Review: running.

### B8-D10 — SECURITY · low
- Location: `axum_adapter.rs:313-322` (safe main path comment :301-304).
- Repro: if the "unreachable" discovery fallback is ever reached, `code`/`state` concatenated unencoded into redirect → hostile `state` injects parameters (the exact bug the main path prevents).
- Proposed fix: return 500 in fallback. Impact: none (dead path hardening).
- Review: running.

### B8-D11 — BUG · low
- Location: `oauth.rs:68-91,1298-1301`. `validate` checks non-empty issuer/positive TTLs/grace/scopes only: issuer need not be absolute/parseable (discovery emits malformed URLs); scope entries unvalidated as tokens (duplicates/whitespace pass).
- Proposed fix: absolute-URI issuer parse; scope-token validation. Impact: config-time errors for previously-accepted bad configs.
- Review: running.

### B8-D12 — SECURITY · low
- Location: `error.rs:3-4` (doc) vs `error.rs:77-78` (Display embeds backend error); axum adapter sanitizes (axum_adapter.rs:80-91).
- Repro: core-only consumer logging `OAuthError::Storage` Display leaks backend detail, contradicting module doc "never embed stored records".
- Proposed fix: align doc or sanitize at core. Impact: error-text change.
- Review: running.

### B8-D13 — CODE_SMELL · info
- Location: `axum_adapter.rs:145-159` vs `rmcp_adapter.rs:157-168` (verbatim Bearer parsing, drifted ToOwned); token endpoint client_secret_post only (no RFC6749 Basic — confirm intentional); PKCE challenge charset rejects `.`/`~` allowed by RFC7636 (harmless for SHA256 b64url, stricter than spec).
- Proposed fix: shared helper; confirm Basic-auth gap as intended or implement. Impact: interop.
- Review: running.

## B8 — teloxide-macros (6)

### B8-D14 — BUG · medium
- Location: `command.rs:56-66`; `command_name.rs:6-8`; generated arms `bot_commands.rs:211-219`.
- Repro: two variants rename to same final name, or alias == another command's name, or empty rename, or name with space/`@`/separator → macro accepts silently; duplicates become unreachable-pattern warnings or silent first-wins.
- Contract violated: final namespace must be collision-free (checked with spans; alias spans already stored command.rs:20).
- TG: bot_command entity format (`/cmd@bot`) — names with `@`/space cannot be expressed. Upstream: macros upstream/fork-derived.
- Proposed fix: collect final prefixed names+aliases, compile_error_at collisions. Impact: previously-compiling bad code now errors (correctness).
- Review: **corrected** — largely fixed by rebase (60ef6e74); residual = B8R-01 (duplicate registration names at different prefixes, probe-verified).

### B8-D15 — BUG · medium
- Location: `command_enum.rs:55-63`; `command.rs:68-71`; semantics at `bot_commands.rs:196-208`, `fields_parse.rs:188`.
- Repro: empty/multichar `command_separator` changes splitn semantics; prefix containing `@` breaks @botname split; empty `separator` tokenizes per character.
- Proposed fix: reject empty command_separator; `@`/newline in prefix/separator. Impact: config errors at macro time.
- Review: **corrected** — largely fixed by rebase; multichar-separator sub-claim **refuted as defect** by reviewer; residual `@`-in-prefix = B8R-02.

### B8-D16 — DOC · low
- Location: `command_attr.rs:97,101-127,200-206`; `fields_parse.rs:136-138`.
- Repro: unexpected-attribute error omits valid keys (rename_rule, command_separator, hide_aliases); duplicate-attribute error names no attribute; duplicate description silently joins with `\n` unlike all other keys; Default-parser arity error points at call-site span uselessly.
- Proposed fix: span-aware errors using existing Span slots. Impact: diagnostics only.
- Review: running.

### B8-D17 — BUG · low
- Location: `bot_commands.rs:20-30`.
- Repro: renamed teloxide dependency + proc-macro-crate detection failure → every generated path becomes `::teloxide` → cascade of unresolved-path errors instead of one actionable macro error.
- Proposed fix: distinguish CrateNotFound → compile_error with guidance. Impact: diagnostics.
- Review: **corrected** — largely fixed by rebase.

### B8-D18 — PERFORMANCE · low
- Location: `bot_commands.rs:210`; `fields_parse.rs:126,150,187`.
- Repro: every parsed command message pays `args.to_owned()` + owned String parsers, even unit variants/unknown commands.
- Proposed fix (API-breaking tradeoff): borrow &str through parsers or defer arg materialization into matched arm. Note merged #732 borrowed command args until custom parser needs ownership — overlap to assess in review. Impact: parser signature break if borrowing chosen.
- Review: **corrected** — largely fixed by rebase (#732 borrowing landed).

### B8-D19 — CODE_SMELL · info
- Location: `attr.rs:26-34,120-161,208-234,257-273`.
- Maintenance debt: syn-1-era parser with explicit TODO, commented-out expect_path, joke diagnostics (`:shrug:`/`:mag:`); recursive Attrs parsers recurse on nesting (compile-time, self-inflicted input only).
- Proposed fix: modernize parser opportunistically. Impact: none user-facing.
- Review: running.

## B8 — teloxide-moderation (8)

### B8-D20 — SPEC_VIOLATION · medium
- Location: `crates/teloxide-moderation/src/lib.rs:40-60,396-1008`.
- Repro: `TargetRef::User(-5)` constructs directly (pub variants) bypassing `user()` validation; executors never accept TargetRef — all ports take raw i64 → invalid ids (0/negative) flow to Telegram.
- Contract violated: TargetRef invariants must be the only entry path (type-enforced), per crate design intent.
- TG: Telegram user/chat ids validity is server-enforced; client-side invariant is teloxide's contract. Upstream: moderation crate is fork-new (no upstream counterpart).
- Proposed fix: crate-private variants + constructors only, or executors accept TargetRef. Impact: API tightening (breaking for direct constructors).
- Review: running.

### B8-D21 — BUG · medium
- Location: `lib.rs:373-379,928,933-1006`.
- Repro: batch with duplicate user id → two prepared slots both pending with distinct action ids (snapshot before effects) → Telegram effect fires twice unless host dedupes inside prepare tx (obligation unstated in port contracts).
- Proposed fix: reject duplicates in-crate or document host obligation in port trait. Impact: behavior tightening.
- Review: running.

### B8-D22 — BUG · medium
- Location: `lib.rs:714-723,827-836,971-1005`.
- Repro: revoke/undo `finish_*` error mid-batch → whole batch Err, outcomes for already-processed targets discarded; restriction executor instead continues per-target returning AppliedUnrecorded. Same asymmetry for previous_action/start_* errors.
- Contract violated: uniform partial-failure semantics across executors.
- Proposed fix: outcome-carrying error or continue-and-collect-first-error uniformly. Impact: error-surface change.
- Review: running.

### B8-D23 — BUG · medium
- Location: `lib.rs:962-970,985-998`.
- Repro: executor future dropped (timeout/shutdown) between start_* (Processing) and finish_* → row stranded in Processing; redelivery yields Uncertain forever; failing mark_failed only logged → same stuck state. No lease/sweeper obligation documented for hosts.
- Contract violated: recovery contract for in-flight actions (must exist or be documented as host obligation).
- Proposed fix: document required Processing reconciliation in port contract, or carry start timestamp/lease. Impact: contract documentation + possible schema addition.
- Review: running.

### B8-D24 — BUG · low
- Location: `lib.rs:792-842,938-970`.
- Repro: store returns PreparedAction.expires_at ≠ Preparation.expires_at (or undo ClaimedUndo.action inconsistent) → effect uses store values unchecked; buggy host store silently applies different durations/actions. Revoke never checks prepared==expected.
- Proposed fix: cross-check, map mismatch to Error::Store. Impact: stricter host contract.
- Review: running.

### B8-D25 — BUG · low
- Location: `lib.rs:95-135`. BatchTarget constructors unvalidated + pub fields + Deserialize: user_id≤0 constructs; Username source with None username silently yields None; reply() with Some(username) constructs; "normalized" documented but never normalized.
- Proposed fix: validating constructors; try_from checks. Impact: tightening.
- Review: running.

### B8-D26 — CODE_SMELL · low
- Location: `lib.rs:20-35,619-621,788-790,897-931`.
- Wrong slot count = Error::Store in one executor, Error::InvalidInput in identical misalignment elsewhere; no source() chaining; empty batches not short-circuited; mixed actor_user_id within batch unchecked.
- Proposed fix: unify taxonomy, add source(), validate batch-level invariants. Impact: error-kind changes.
- Review: running.

### B8-D27 — CODE_SMELL · info
- Location: `lib.rs:5-7,538-548`. `TargetRef::SenderChat` + accessors dead (module doc puts sender-chat out of scope; all executors user-only); decide_undo_claim accepts internally inconsistent snapshots (invariants unstated; fail-closed enough given host trust).
- Proposed fix: remove or wire SenderChat; state snapshot invariants. Impact: removal breaking (deprecate first).
- Review: running.

## B8 — teloxide-renderer (8)

TG baseline (official formatting page, fetched): HTML style — `<`,`>`,`&` must be entities; `&quot;` is a supported named entity. MarkdownV2 — inside `(...)` destination `)` and `\` must be escaped; inside code/pre only `` ` `` and `\` escaped; elsewhere a fixed reserved set. Date-time format regex: `r|w?[dD]?[tT]?`.

### B8-D28 — SECURITY · high
- Location: `crates/teloxide-renderer/src/html.rs:72-74,123-139`.
- Repro (probe, batch + reviewer): `link("https://e.com/\"><script>…", "x")` → `<a href="https://e.com/"&gt;&lt;script&gt;…">x</a>` — attribute terminated early. `escape()` handles only `&<>`; siblings already do it right (`code_block_with_lang` html.rs:100 replaces `"`, render-IR escapes attributes at render/html.rs:97-107).
- Contract violated: TG HTML § attribute quoting — **CONTRADICTS-TG** (Telegram parser sees broken tag/injected attributes).
- Proposed fix: escape `"` in link (share write_attribute), validate scheme/whitespace. Impact: output change for quote-bearing URLs (correctness).
- Review: **confirmed by probe** (B8-review.md).

### B8-D29 — SECURITY · medium
- Location: `markdown.rs:84-96,101-103`.
- Repro (probe): label `x](https://evil.example/) [y` → `[x](https://evil.example/) [y](https://e.com/)` — forged destination. HTML twin escapes text; `user_mention_or_link` escapes before calling — `link`/`user_mention` don't follow the convention.
- TG: MarkdownV2 link syntax — **CONTRADICTS-TG** (label must escape reserved chars incl. `[`/`]`/`(`).
- Proposed fix: escape label (breaking output change) or mark raw-markup API + pinned test. Impact: breaking for raw-label users if escaped.
- Review: confirmed byte-for-byte.

### B8-D30 — BUG · medium
- Location: `render/tag.rs:187` (ilog10), `render.rs:110,147-148` (offset+length, sums).
- Repro (probes): `TextMention(UserId(0))` panics; `offset+length` overflows (debug panic / release wrap). Entities arrive from deserialized updates — remotely triggerable inputs.
- Review: **corrected** — panic fixed on new base, but `new`/`helper.rs` still render garbage for hostile values and `try_new` is optional → residual garbage-render issue remains (see B8R-03).
- Proposed fix: filter/clamp in Renderer::new, saturating_add, ilog10 guard. Impact: invalid entities dropped/clamped (behavior change for garbage inputs only).
- Review: corrected (partially fixed).

### B8-D31 — BUG · medium
- Location: `render/tag.rs:58-66`; `render.rs:113,184-186`.
- Repro (probes): zero-length Bold emits `</b><b>` (End sorts before Start); entity past end-of-text emits fabricated trailing tags (`abc<b></b>`).
- TG: entity nesting rules (formatting page: containment restrictions) — fabricated tags violate render contract; TG-SILENT on renderer internals.
- Review: **corrected** — panic side fixed; garbage emission remains via new/helper paths (try_new optional).
- Proposed fix: drop/clamp zero-length and out-of-range at construction (make try_new the only constructor). Impact: garbage inputs normalized.
- Review: corrected.

### B8-D32 — SPEC_VIOLATION · medium
- Location: `render.rs:154-182`; writer `render/markdown.rs:24`; contract `markdown.rs:187-195`.
- Repro (probe): code `` a.b_c*d\e`f `` renders `` `a\.b\_c\*d\\e\`f` `` — only `` ` `` and `\` may be escaped inside code/pre (TG MarkdownV2, fetched); over-escaping corrupts code content round-trip.
- Contract violated: TG MarkdownV2 code/pre escaping rules + crate's own escape_code contract — **CONTRADICTS-TG**.
- Proposed fix: track Code/Pre context in IR walk, switch char writer inside spans. Impact: output bytes change for code spans with reserved chars (correctness).
- Review: confirmed byte-for-byte.

### B8-D33 — SPEC_VIOLATION · low
- Location: `markdown/link_destination_policy.rs:2-4`; `render/markdown.rs:101-120`; `markdown.rs` code_block_with_lang.
- Repro (probes): two destination policies diverge (standalone escapes `` ` ``,`)`,`\`; IR escapes only `)`,`\`); neither escapes space/newline/controls/`(` — `link("https://e.com/a b\nc","t")` emits raw space/newline inside `(…)`; newline in lang splits fence header (IR path strips CR/LF, standalone doesn't).
- TG: destination rules cover `)`/`\`; space/control handling TG-SILENT.
- Proposed fix: one shared destination/language policy; reject/escape controls. Impact: output changes for exotic URLs/langs.
- Review: confirmed.

### B8-D34 — SECURITY · medium
- Location: `render/markdown.rs:79-94`.
- Repro (probes): CustomEmoji id verbatim — id `1) https://evil.example/ (` closes destination early; DateTime format escaped only for `\`/`)` so `&unix=9` forges duplicate query param. HTML path escapes both as attributes.
- TG: `tg://emoji?id=` / `tg://time?unix=&format=` destination structure (fetched formatting page) — **CONTRADICTS-TG** via parameter forgery.
- Proposed fix: destination-escape ids/formats (unify with B8-D33), validate emoji-id charset. Impact: output for hostile ids/formats.
- Review: confirmed.

### B8-D35 — PERFORMANCE · low
- Location: `render.rs:93-108,147-201`; `render/tag.rs:154-201`.
- Nits: rescan per blockquote entity; String alloc per DateTime tag in size estimation; Kind::clone per tag; expect() on length overflow (practically unreachable); `unreachable!()` for MidNewLine safe only by construction invariant.
- Review: **corrected** — rescan and String-allocation fixed on new base; remainder stands.
- Proposed fix: track remaining nits opportunistically. Impact: perf only.
- Review: corrected (partially fixed).

## B8 — teloxide-statistics (8)

### B8-D36 — SPEC_VIOLATION · medium
- Location: `reputation.rs:3-6,16-43,124-148`.
- Repro: load features `["a","b"]` or duplicates/any version string → accepted; FEATURES_V1/V2 whitelists never consulted despite module doc "unknown feature names are rejected at load time". Misordered artifact silently produces wrong scores.
- Proposed fix: validate against V1/V2 (exact names, no dupes, declared order) or correct doc + pin weaker contract. Impact: previously-loadable bad artifacts now error.
- Review: confirmed.

### B8-D37 — BUG · low
- Location: `reputation.rs:47-65,152-158`. Pub fields allow post-load NaN injection; score checks only input finiteness → dot-product overflow saturates sigmoid to spurious 0.0/1.0/NaN.
- Proposed fix: private fields + validated constructors, or re-validate in score. Impact: API tightening (breaking for field writers).
- Review: confirmed.

### B8-D38 — SPEC_VIOLATION · low
- Location: `engagement.rs:10-50`. Ratios >1.0 when numerator>denominator; impossible triples accepted (messages>0 with active_days=0; New beats Regular regardless).
- Proposed fix: document caller-trusted or return None on violation. Impact: contract clarification.
- Review: confirmed.

### B8-D39 — PERFORMANCE · low
- Location: `engagement.rs:55-86,139-177`. retention_table allocates unbounded Vec per cohort (huge max_offset hangs/OOMs; negative silently empty); cumulative_returns rescans users×days per horizon.
- Proposed fix: bound max_offset; sort horizons, single sweep. Impact: perf; bound = behavior tightening.
- Review: confirmed.

### B8-D40 — BUG · low
- Location: `sentiment.rs:39-51`; `storage.rs:433-434,570`.
- Repro: per-day counts saturate at u64::MAX then window sum `+=` → debug panic / release wrap. Needs corrupt/adversarial stored data.
- Proposed fix: saturating_add (storage writers already saturate). Impact: none breaking.
- Review: confirmed.

### B8-D41 — BUG · low
- Location: `sentiment.rs:54-144`. Exact-string matching after stripping only U+FE0F: skin-tone/ZWJ/whitespace-padded emoji → Unknown (silently skews aggregates); skeleton String alloc + ~73-entry linear scan per call.
- Proposed fix: strip modifiers/trim (or document exact-match); static map. Impact: classification changes for variant emoji (correctness).
- Review: confirmed.

### B8-D42 — PERFORMANCE · medium
- Location: `storage.rs:35-39,322-333,368-393,425-437,536-575`.
- Repro: many authors → authors-index single CAS Vec: linear contains + full re-encode per new author O(N²), single contention point; applied-sets re-encode whole history per ingest; cumulative_returns one sequential get per author; reaction window one get per day over unbounded window. (Partially documented in code at storage.rs:35-39.)
- Proposed fix: sharded index keys/prefix scans when V2 grows them; bounded windows enforced in-crate. Impact: storage layout (migration care).
- Review: confirmed.

### B8-D43 — DOC · low
- Location: `storage.rs:61-71,341-343,404-406,449-451,871`; `format.rs:10-30`; `tools/train_reputation.py:5`.
- Empty ids → InvalidKey wrapped as Storage (caller error conflated with backend error, test-pinned); DayBoundary ranges unvalidated; first_text_chars truncates by char (splits graphemes); message_link formats negative ids into broken URLs; Python docstring says "nine FEATURES_V2" over 12-name list.
- Proposed fix: separate caller-error taxonomy; validate ranges; grapheme-aware truncation; fix docstring. Impact: error-kind changes.
- Review: confirmed.

## B8R — missed by B8, found by independent review (6)

### B8R-01 — BUG · medium (from low group, reviewer probe)
- Duplicate macro registration names at different prefixes (probe `[foo, foo]`) — namespace collision variant not covered by D14 (which was largely fixed by rebase; this residual remains).
- Proposed fix: same final-namespace map as residual D14 work. Review: found by reviewer (probe).

### B8R-02 — BUG · low
- Unvalidatable `prefix` containing `@` → unreachable command (residual of D15 after rebase fixes).
- Proposed fix: reject `@` in prefix at macro time. Review: found by reviewer.

### B8R-03 — BUG · medium
- `try_new` does not validate TG nesting rules: crossing entities, bold>code, nested blockquote all probe-Ok. TG formatting page nesting restrictions (fetched) define legal nesting — validator must enforce or document absence.
- Proposed fix: nesting validation in try_new (and default in new). Impact: rejects TG-illegal entity sets.
- Review: found by reviewer (probes).

### B8R-04 — SPEC_VIOLATION · low
- DateTime format string not validated against `r|w?[dD]?[tT]?` regex (TG formatting page, fetched).
- Proposed fix: validate format at construction. Impact: rejects malformed formats.
- Review: found by reviewer.

### B8R-05 — BUG · low
- Moderation port payloads beyond BatchTarget lack validation (residual class of B8-D25).
- Proposed fix: validating constructors for remaining payload types. Review: found by reviewer.

### B8R-06 — ARCHITECTURE · low
- Auth CAS-retry limits inconsistent (4/4/4/16/16) → 500s under contention.
- Proposed fix: single documented retry policy/budget. Impact: error behavior under contention.
- Review: found by reviewer.

## B1 — core types (23) — backfill dossiers

> Independent review complete (B1-review.md, on `60ef6e74`): 18 confirmed,
> 5 corrected, 0 refuted. Counts re-verified by reviewer grep: 35 `tag`
> attrs / 29 files, `serde(other)` ×1, deny_unknown_fields ×1, schemars
> 653/220, unsafe 0. Reviewer tests: 426 passed + 1 ignored. Base
> `00e24f93` unless noted. Upstream: types descend from upstream teloxide
> object model; fork additions noted.

### B1-D01 — BUG · high (count corrected by review)
- Location: tagged enums across `crates/teloxide-core/src/types/**` (e.g. `reaction_type.rs:8-35`, `message_origin.rs:10-47`, `background_type.rs:11-17`, `chat_member.rs:25`); sole fallback `message_entity.rs:380`; catch-all at `update.rs:734-741`.
- Repro: server sends new discriminator (new reaction/origin/background/member status) → whole containing object fails decode; at Update level degrades to `UpdateKind::Error(Value)` (raw preserved, typed access lost).
- Reviewer recount: 35 tag attributes in 29 files ≠ 35 enums; 4 sites already protected (MessageEntityKind serde(other), KeyboardButtonPollType manual Any, KnownRichTextObject/RichBlockKind manual wrappers), 1 macro template, 2 attrs = 1 enum (InlineQueryResult). Net: **~29 enums without fallback, ~21 incoming-reachable** — high stands.
- TG: types evolve via changelog; docs promise no unknown-tag tolerance (TG-SILENT) — violated contract is teloxide's own forward-compat posture (precedents: RichBlock::Unknown(Value), BotSubscriptionState::Unknown(String)).
- Proposed fix: payload-preserving Unknown variants for evolving tagged families; or documented+tested hard-fail contract per type. Impact: additive variants (matches using them need rebuild; non_exhaustive interaction per B1-D19).
- Review: **corrected count, confirmed substance**.

### B1-D02 — BUG · medium
- Location: `unique_json_value.rs:8-14,112-119`; enforced `message.rs:296,1385`; plain-Value paths `rich_message.rs:97,212,543`; `input_message_content.rs:79-88`.
- Repro: duplicate `"type"` keys in RichText/RichBlock JSON collapse last-wins inside Map before dispatch, silently merging both occurrences; InputMessageContent legacy fields overwrite via Map::insert while rich_message duplicates are rejected.
- Contract violated: uniform duplicate-key rejection (wire correctness policy).
- TG: none (JSON duplicate semantics undefined). Open PR #741 adjacent (UniqueJsonValue marker boundary).
- Proposed fix: route all manual Value dispatch through UniqueJsonValue/UniqueBinaryJsonValue by is_human_readable (pattern wire_decode.rs:185-196). Impact: rejects previously-merged malformed payloads.
- Review: **confirmed**.

### B1-D03 — BUG · medium
- Location: `update.rs:371` (only deny_unknown_fields in scope); `message.rs:837-846`.
- Repro: decode→encode round-trip loses unknown fields everywhere except MessageApiKwargs top-level capture (nested media/service fields lost).
- TG: "Optional fields may not be returned when irrelevant" (fetched) — preservation promise is teloxide's; partial today.
- Proposed fix: per-family documented preservation promise + round-trip tests, or capture maps mirroring MessageApiKwargs. Impact: memory for captured extras.
- Review: **confirmed**.

### B1-D04 — SPEC_VIOLATION · medium
- Location: `percentage.rs:33-52`, `rgb.rs:76-84` (strict) vs `dice.rs:15-17`, `background_fill.rs:41-55`, `star_amount.rs:12-18`, `birthdate.rs:9-12` (doc-only ranges).
- Repro: Percentage 101 hard-fails whole object decode; Dice value 65 retained; gradient rotation 360–65535 accepted; Birthdate 0 accepted.
- TG: documented ranges per type (method/type pages); TG-SILENT on client enforcement policy — inconsistency itself is the defect (opposite failure modes for two incoming fields).
- Proposed fix: per-field policy decision (wrapper vs tolerant int), applied consistently, documented. Impact: decode strictness changes.
- Review: **confirmed**.

### B1-D05 — SECURITY · medium (corrected)
- Location: `user.rs:69-71`, `bot_full_info.rs:69-101`, `message.rs:3398-3440`, `story.rs:29-32`.
- Reviewer correction: `parse().unwrap()` on 4 sites is practically unreachable as a crash (host literal; WHATWG URL encodes rather than rejects path/query) — defect is **semantic injection** (`&`/`?`/`#`/`/` in username change URL meaning), plus a *real* undocumented panic in `BotFullInfo::username()` via expect on None.
- TG: username charset constrained server-side; wire-supplied values are untrusted client-side.
- Proposed fix: percent-encode/validate usernames or path-segment URL building; return Option from helpers; document `# Panics`; steer to `_opt` variants. Impact: URL output changes for exotic usernames (correctness).
- Review: **corrected** (still present on new base: user.rs:70 verified).

### B1-D06 — FALSE_POSITIVE (fixed) · medium
- Review verdict: **fixed between bases** — `message_origin.rs:14,22,30,41` no longer has `#[serde(default)]` on date; tests added. Excluded from fix queue.

### B1-D07 — BUG · medium
- Location: `input_message_content.rs:28-36,101-153`.
- Repro: payload with both `message_text` and location fields decodes as Text (untagged order), location silently ignored; exclusivity enforced only on rich_message path.
- Contract violated: eight-shape exclusivity (strict message policy at message.rs:691-710).
- Proposed fix: apply exclusivity to legacy path too + pairwise-conflict tests. Impact: previously-accepted conflicting payloads now error.
- Review: **confirmed**.

### B1-D08 — ARCHITECTURE · medium
- Location: `unique_json_value.rs:117,130,225-234`; dispatchers `message.rs:296`, `update.rs:715`.
- Repro: non-JSON formats (bincode/RON) forced through JSON Value semantics (human_readable hardcoded); singleton number reconstruction relies on serde_json's private `$serde_json::private::Number` marker — a serde_json internal change silently alters decoding. Binary-safe variant exists but used only by rich-input path.
- Proposed fix: dispatch on is_human_readable everywhere (wire_decode.rs:190-195 pattern) or document JSON-only. Impact: non-JSON format correctness.
- Review: **confirmed**.

### B1-D09 — BUG · medium
- Location: `input_file.rs:193-199,569-594` (read loop :577-592). Same root as B4-D02 (one fix unit).
- Repro: shared-reader InputFile cloned/reused → entire reader buffered unbounded into RAM (OOM vector proportional to reader length). Reviewer caveat: reader is app-supplied, DoS framing overstated — hazard is accidental retention, not remote attack.
- Proposed fix: documented memory cost + configurable cap/spill (shared with B4-D02 fix). Review: **confirmed with caveat**.

### B1-D10 — BUG · medium
- Location: `input_file.rs:46-50,208-221,261-276,304-310`.
- Repro: two clones of a pre-init InputFile serialize with different attach:// ids (per-value OnceCell); filename override doesn't reset id; Eq ignores id. (Cf. B4-D03 duplicate parts.)
- Proposed fix: shared `Arc<OnceCell>` id (like reader's Arc<TakeCell>) or eager ids for local sources. Impact: identity semantics change (documented).
- Review: **confirmed**.

### B1-D11 — BUG · medium
- Location: `message_entity.rs:338-381`; test :1190-1198 asserts decode only.
- Repro: `{"type":"new_kind","language":"rust"}` → Unknown → serializes back `{"type":"unknown"}` with fields dropped; round-trip untested (unlike rich types).
- TG: new entity kinds arrive via changelog (fetched MessageEntity types list evolves). Lossy contract is teloxide's choice.
- Proposed fix: `Unknown { tag, fields: Map }` or documented lossy contract + round-trip test. Impact: wire preservation.
- Review: **confirmed**.

### B1-D12 — PERFORMANCE · low
- Location: whole-payload Value buffering per dispatch level (message.rs, update.rs, rich_message.rs per node); Utf16OffsetMap rebuilt per parse call.
- Proposed fix: measure first; extend streaming buffer_until_tag (wire_decode.rs:252-299) to message/update dispatch. Review: **confirmed**.

### B1-D13 — PERFORMANCE · low
- Location: `large_enum_variant` suppressed file-wide in message.rs/update.rs/inline_query_result.rs; every Update/Message copy sized by largest variant.
- Reviewer: still allow×3 file-wide on HEAD, no size_of assertions in types; the entire open boxing series (#717–#725 opt/* branches incl. richblock/inline/pollmedia) is NOT ancestor of 60ef6e74 (not merged).
- Proposed fix: size_of pins; boxing largest variants (breaking — separate approval). Review: **confirmed**.

### B1-D14 — CODE_SMELL · low
- Location: `chat_id.rs:94-105` (`#[allow(unused)]`); production-dead `to_bot_api` kept for tests. Fix: `#[cfg(test)]`. Review: **confirmed**.

### B1-D15 — CODE_SMELL · low
- Location: types.rs module tree vs `#[path]` pulls in siblings (3 policy modules undeclared centrally; re-exports split from declarations). Fix: central declarations, drop #[path]. Review: **confirmed**.

### B1-D16 — DOC · low
- Location: 15 TODO/FIXME in types/** (incl. sender_chat loss message.rs:4401, missing getters :3352, unchecked base64 encrypted_credentials.rs:24); stale IR comment dice.rs:34-36 naming deleted schema.ron. Fix: triage to issues; regression test for :4401. Review: **confirmed**.

### B1-D17 — DOC · low
- Location: `types.rs:487` "invalid timestump"; test pins typo (until_date.rs:99). Fix both + changelog note. Still present on new base (reverified). Review: **confirmed**.

### B1-D18 — ARCHITECTURE · low (corrected)
- Location: JsonSchema derived only under cfg(test) (653 hits / 220 files — reviewer recount matches).
- Reviewer correction: `False` lacks BOTH derive and schemars(with) (B1 understated); but False is alive crate-wide in net/ — not dead code. Decision needed: schemars as public feature (proper gate) vs test-only (documented). Review: **corrected**.

### B1-D19 — ARCHITECTURE · low
- Location: no `#[non_exhaustive]` on any of 464 structs / 82 enums (chat_action.rs compile-fail doctest documents breakage).
- Contract: every new TG variant/field breaks downstream exhaustive matches — de-facto per-release breakage policy, unrecorded as decision.
- Proposed fix: record decision; plan #[non_exhaustive] migration for new evolving enums first. Review: **confirmed**.

### B1-D20 — PERFORMANCE · low (corrected)
- Location: keyboard_button.rs:232-238, transaction_partner.rs:139-166, paid_media.rs:97-100.
- Reviewer correction: `*_ref` getters added by rebase for transaction_partner (140-172, cf. merged #742) — that site fixed; ButtonRequest/PaidMedia clones remain.
- Proposed fix: borrow in raw wire structs; *_ref getters elsewhere. Review: **corrected (partially fixed)**.

### B1-D21 — SECURITY · low
- Location: `update.rs:96-97,233` derived Debug on UpdateKind::Error(Value) prints full payload (may include passport/credential/payment fields) vs deliberately redacted Debug elsewhere (message.rs:196,851-855).
- Proposed fix: manual Debug summarizing Error by shape/counts. Review: **confirmed**.

### B1-D22 — BUG · low
- Location: `chat_id.rs:66-79,109-114`. `to_bare` guesses peer kind for out-of-range ids (i64::MIN → Channel, 0 → User(0)); tests pin the guess.
- Proposed fix: explicit Unknown/raw outcome or document guess per is_* method. Review: **confirmed**.

### B1-D23 — CODE_SMELL · low
- Location: `rich_message.rs:174-408`: 28-variant table in 4 parallel hand lists (match, enum, From, Serialize) — drift hazard; file already demonstrates macro-table pattern (rich_text_wrapper!).
- Proposed fix: generate all four from one macro table. Review: **confirmed**.

## B1R — missed by B1, found by independent review (4 live + 1 fixed group)

### B1R-01 — BUG · low
- Panic inventory incomplete: missed `input_file.rs:600-601` expects and undocumented assert in max_quantity. Fix: document/contain. Review: found by reviewer.

### B1R-02 — BUG · low
- Second default fabrication: `FileMeta.size = u32::MAX` (file.rs:91-97) — plausible-looking wrong metadata like B1-D06's epoch. Fix: honest Option/error. Review: found by reviewer.

### B1R-03 — FALSE_POSITIVE (fixed) · low
- Explicit-null emitters, `TopicId(i32)`, `files()` Vec allocations — found at old base, **fixed by rebase** per reviewer. Excluded.

### B1R-04 — DOC · low
- Two missed doc typos: "choro" in types.rs:482; self-reference in sticker.rs:98. Fix opportunistically. Review: found by reviewer.

## B9 — formal / CI / tests (13) — backfill dossiers

> Independent review complete (B9-review.md): 11 confirmed, 2 corrected
> (D04 floating-stable sub-claim refuted for async-audit — pinned
> nightly-2025-06-12 — while B9 missed floating stable/beta in ci.yml:154,157;
> D05 severity medium→low), 0 refuted, +8 missed (B9R-01…08, dossiers above).
> All B9 candidates are process/CI class unless noted; TG: none.

### B9-D01 — ARCHITECTURE · high
- Location: `.github/workflows/utf16-verification.yml:141-150`; `scripts/check_utf16_obligations.py:45-55,103-104` (reviewer evidence).
- Repro: add a new semantic invariant in production code with no Lean obligation → formal gate stays green (it checks committed manifests against themselves; no base diff, no completeness check).
- Contract violated: AGENTS.md rule "Lean evidence for every agent production change" is not mechanically enforced; gate detects drift of modelled helpers, never absence of a model.
- Proposed fix: proof-impact declaration checked in CI (changed production files vs the 27 symlinked files must intersect or carry recorded disposition). Impact: CI-only.
- Review: **confirmed**.

### B9-D02 — ARCHITECTURE · medium
- Location: `.github/workflows/ci.yml:49-52` — `ci-pass` needs only fmt+test+check-examples; formal/deep/async jobs are separate checks.
- Repro: formal gate failure does not fail the aggregate "CI succeeded" signal (branch-protection dependence unobservable from repo).
- Proposed fix: fold formal job into aggregate needs or document required-check set in-repo. Review: **confirmed**.

### B9-D03 — BUG · medium
- Location: path filters in entity-tdlib-oracle.yml (omits teloxide-renderer/** it differentially tests), experimental-cloudflare-tokio.yml:5-6 (PR→next only, hand list, no push/schedule/master), statistics-ci.yml (omits teloxide-storage its storage feature builds against), mutation-gamma.yml (PR only when its own workflow file changes).
- Repro: renderer-only change → tdlib oracle job silently skipped.
- Proposed fix: widen path lists to compiled crates or drop filters for PRs. Review: **confirmed**.

### B9-D04 — ARCHITECTURE · medium (corrected)
- Location: deep-testing.yml:37-38,71,109,146,181,207 (cargo install without --version), floating nightly :203, untagged postgres image ci.yml:133, unpinned apt/pip installs; four different nightlies in play.
- Reviewer correction: async-audit leg is pinned (nightly-2025-06-12, async-audit.yml:31) — that sub-claim refuted; B9 missed floating stable/beta at ci.yml:154,157. Core claim stands.
- Proposed fix: pin versions/digests; consolidate nightly pins. Review: **corrected**.

### B9-D05 — ARCHITECTURE · low (corrected from medium)
- All runners ubuntu-*; wasm32/emscripten/workerd only via experimental job (PR→next, path-filtered, beta toolchain).
- Reviewer correction: facts accurate, severity → low (repo promises no Windows/macOS/wasip support; Workers explicitly disclaimed in README:52,60).
- Proposed fix: state supported targets explicitly; optionally promote minimal wasm check into ci.yml. Review: **corrected**.

### B9-D06 — ARCHITECTURE · medium
- Location: deep-testing.yml:88,127,160 (mutants skip PRs to next — the default integration target), :209-232 (fuzz 20–60 s budgets; weekly schedule repeats same budgets), coverage artifact without threshold.
- Proposed fix: run offset-helpers mutant job on next PRs touching mutated files; distinct long-budget scheduled fuzz. Review: **confirmed**.

### B9-D07 — CODE_SMELL · low
- Location: `.github/workflows/ci.yml:202-205` — MSRV "Downgrade deps for MSRV" step body is literally `exit 0` (coordinator-verified verbatim) under a comment describing downgrades that never happen.
- Proposed fix: implement downgrades or delete step + correct comment. Review: **confirmed verbatim**.

### B9-D08 — ARCHITECTURE · medium
- Location: `crates/teloxide-core/lean/Proofs/AxiomAudit.lean:31-45` (hand-written module list); `scripts/check_utf16_formal_gate.sh` mutates only 5 of 27 production helpers.
- Repro: new Spec/Proofs module not added to the hard-coded list escapes the untagged-theorem env scan; 22 helpers rely solely on hash-staleness with no semantic-drift scenario.
- Proposed fix: derive audited set from on-disk files (fail on divergence); extend drift scenarios to ≥1 helper per crate. Review: **confirmed**.

### B9-D09 — DOC · low
- Location: `docs/testing.md:171` ("six reviewed refinements"), `:286-291` (58 audited theorems / "all six Aeneas refinements") vs actuals 45 obligations (60ef6e74) / 134+ theorems (coordinator-verified :171).
- Proposed fix: regenerate numbers from manifests + CI grep-check, or point to manifests. Review: **confirmed**.

### B9-D10 — DOC · low
- Location: `Justfile:23` ("Run all checks we do in CI" — recipes are fmt+clippy/test/docs only, no formal gate, no --locked); scripts without CI callers (benchmark_utf16_lookup.rs 0 references, modular-baseline.py, check-mentioned-user-schema.py, generate_utf16_*.py manual generators).
- Proposed fix: fix comment or add legs; mark manual-only scripts with invocation headers. Review: **confirmed**.

### B9-D11 — BUG · low
- Location: `crates/teloxide/tests/postgres.rs:25-31` + redis/storage tests (`#[cfg_attr(not(CI_POSTGRES), ignore)]`): plain local `cargo test` reports success while silently skipping service tests; fixed DB names/ports 7777–7779; catalog-race lock quirk.
- Proposed fix: visible notice when compiled out; ephemeral DBs/ports in CI. Review: **confirmed**.

### B9-D12 — ARCHITECTURE · low
- Location: `utf16-verification.yml:66,83` — guidance-only PRs (M-mode AGENTS.md/copilot edits, exact-merge-commit verified) skip the formal gate entirely and go green.
- Contract violated (weakness): AGENTS.md *is* the proof-policy input; weakening it merges with green "formal" check (well-guarded otherwise — anomaly ⇒ full run).
- Proposed fix: run cheap manifest/source-link checks even on skip path, or name check to reflect skip in branch protection. Review: **confirmed**.

### B9-D13 — DOC · low
- Location: trivial constant-equality obligations (pre_close 3-byte, custom_emoji_open 2-byte, empty_json_object "{}" — each ~15 lines ending in rfl); 13/27 domains use inline spec blocks in lib.rs instead of independent Spec files.
- Contract violated (reporting honesty): "41 proved" (45 now) read as 41 substantive proofs inflates assurance.
- Proposed fix: label constant-only obligations in manifest/docs. Review: **confirmed**.

## Pending (not yet candidates)

Batches B1 (types — the most TG-heavy), B2, B4, B5, B7, B8 still running;
independent reviews of B3 and B9 running. Their candidates will be appended
here with TG verdicts before any fix is proposed.
