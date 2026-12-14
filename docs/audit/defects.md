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
| B9-D05 | low (corrected by B9 review from medium: repo promises no Win/macOS/wasip support; Workers explicitly disclaimed) | B9 | all workflows (`runs-on: ubuntu-*`) | Linux-only testing; wasm/emscripten/workerd rest on one experimental job | open |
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
| B6-D02 | low | B6 | axum.rs (FIXME in source) | Secret comparison is not constant-time  — **FIXED (axum webhook secret compared with subtle::ConstantTimeEq; semantics unit-tested, router accept/reject integration green; subtle 2.6.1 already in lock graph, one lock edge added)** | fixed (review pending) |
| B6-D03 | low | B6 | axum webhook path | Body-size limit only implicit axum default (2 MiB), undocumented/untested | open |
| B6-D04 | low | B6 | axum() setup | Detached spawned server panics on serve error; delete-on-stop may be lost | open |
| B6-D05 | low | B6 | PollingBuilder::limit | Validation bypassable via public fields — **REFUTED by B6 review: fully fixed by merged #766** (`validate`/`try_build` polling.rs:180-214, builder `#[non_exhaustive]`, test over all 256 limit values passes) | false_positive (fixed) |
| B6R-01 | **high** | B6-review | crates/teloxide/src/update_listeners/polling.rs:564-567,611-648 (probe-reproduced, test deleted after) | Next poll request created in same `poll_next` call that accepted a batch, with offset frozen before buffer delivery → request #2 with offset=0, consumer receives `[10,11,10]`; every drained batch delivered twice, watermark goes backwards. All 16 existing polling tests pass (they mask it via stop/drop before prefetch poll) — **maintainer triage P0/A; persistent reproducer committed 2026-12-14 (`polling_prefetch_offset.rs`), reproduced on 4216c424 (request 2 offset=0 ≠ 12); FIXED in 667a076d (return Pending after buffering; next request only after drain), randomized state-machine test added, negative controls run (M1 fix-revert detected by both tests; M2 premature-ack masked by yield-overwrite — residual window recorded). Independent fix review: accept-with-notes (B6R01-fix-review.md); Lean boundary unchanged (subscription.rs untouched), scheduling invariant itself unproven — maintainer decision noted** | fixed (review accept-with-notes) |
| B6R-02 | medium | B6-review | webhook listener lifecycle | One-shot webhook listener: silent Ok on re-dispatch | open |
| B6R-03 | medium | B6-review | polling_default delete_webhook path | Swallowed delete_webhook failure → eternal conflict loop | open |
| B6R-04 | low | B6-review | backoff_strategy in poll_next | Panic path without contract | open |
| B6R-05 | low | B6-review | ClosableSender | Poison-unwrap path | open |
| B6R-06 | low | B6-review | ParseError (rich-text utils/time) | Missing `#[non_exhaustive]` | open |
| DOC-02 | low | coord | rustdoc on 60ef6e74: teloxide + teloxide-storage lib docs | 6 broken intra-doc links (`SqliteStorage`×3, `RedisStorage`, `webhooks`×2) — pre-existing warnings, verified by `cargo doc --workspace --no-deps` 2026-12-14 | open |
| B6-D06 | low | B6 | webhooks::Options | Public fields bypass secret/range/path validation | open |
| B6-D07 | low | B6 | polling vs webhooks | `hint_allowed_updates`: polling silently overwrites, webhooks ignore entirely | open |
| B6-D08 | low | B6 | crates/teloxide/src/utils/shutdown_token.rs:138-163 | Cancelling dispatch future leaves token non-Idle; re-dispatch panics | open |
| B6-D09 | low | B6 | drafter terminal machine | commit/finish logic near-duplicated (~375 lines each) | open |
| B6-D10 | low | B6 | drafter | Mutex-poison cascade on user-callback panic; contracts undocumented | open |
| B6-D11 | low | B6 | drafter preview | Snapshot taken/cloned twice per attempt; user `snapshot()` may run twice inconsistently | open |
| B6-D12 | low | B6 | InProcessRateLimiter | Unbounded waiters, O(n) rescans, yield-spin, silent permit fallback | open |
| B6-D13 | info | B6 | utils/time, sugar, webhooks feature | Duplicated helpers (`has_uri_scheme`, `escape_html`); dead `webhooks` feature surface w/o axum | open |
| B3-D01 | **high** | B3 | crates/teloxide-core/src/outbound/scheduler.rs:1362-1366,41; actor.rs:1269 | Parked (reserved) jobs can stall indefinitely: `promote_reservations` promotes one head per tick, re-armed `until == now` ignored by `next_deadline`, actor sleeps ~365 days — **FIXED in 3d3d0190 (next_deadline considers expired reservations → Immediate). Independent review: live bug confirmed via natural rearm scenario (filler10/heavy6/parked2+2); permanent natural regression + surgical contract test committed (af86f32d); doc drift corrected. Lean: wakeup computation is outside the OutboundScheduler spec model (disposition corrected in af86f32d)**  — **REVERIFY on origin/next 5b7553e2 (#780/#781 integrated scheduler evolution supersedes branch fix pending re-verification; see reconciliation-next-5b7553e2.md)** — **VERIFIED on canonical next scheduler post-merge (f323b794): ported wide randomized liveness + safety replay pass; expired-promotion wakeup integrated via #781** | verified-on-next |
| B3-D02 | medium | B3 | scheduler reservation succession (test pins `[0,1,3,2]`) | FIFO within effective priority violated by reservation succession  — **CLOSED by #780 design decision (FIFO-preserving succession on canonical scheduler; branch inverts_fifo pin deliberately not ported)** | closed (next #780) |
| B3-D03 | medium | B3 | outbound actor | Actor panics swallowed silently; extreme durations can overflow `Instant` | open |
| B3-D04 | medium | B3 | net/request.rs response read | HTTP responses materialized unbounded into memory | open |
| B3-D05 | medium | B3 | net/request.rs:20,135-140 | Any 5xx sleeps 10 s before body read; HTTP status/`error_code` otherwise discarded | open |
| B3-D06 | low (corrected by B3 review from medium: documented, test-pinned contract #404 at payload.rs:33-40 — dead plumbing, not a Medium defect) | B3 | net.rs:83-88; timeout_hint plumbing | 17 s default total timeout governs downloads/uploads/long-polls; per-payload `timeout_hint` plumbed then discarded | open |
| B3R-01 | medium | B3-review | outbound RetryAfter handling (Seconds(u32), ~136 years) | Unclamped server RetryAfter freezes scope for ~136 years | open |
| B3R-02 | medium | B3-review | crates/teloxide-core/src/bot/download.rs:63-78 | Loopback download copies any absolute path from server without containment | open |
| B3R-03 | medium | B3-review | crates/teloxide-core/src/outbound/outbox.rs:389 | Unchecked `Instant + renew_period` in outbox heartbeat | open |
| B3R-08 | medium (DESIGN approved by maintainer with rules) | coord (model alphabet expansion) | outbound scheduler complete(NoRequest) vs reservation holds | Prod/model divergence found by expanded bounded alphabet (524 traces; minimal trace [E,E,E,C,C] per independent review): after NoRequest refund frees window capacity, prod keeps queued jobs parked until reservation expiry while model grants immediately. **FIXED in 8ce1fb3f + c79d0533 per maintainer rules: refund recomputes reservation deadline from post-refund debits (live owner: shrink-only to earliest fit, wake unchanged, owner protection preserved per existing weighted-owner tests; gone owner: recompute from FIFO head, idle-pruned set = fits-now); reservation release generalized to ANY owner finish (complete/cancel) — stale holds with no live successor removed outright (safety replay found this). Safety/liveness oracle split from policy oracle (full alphabet incl. Complete, order-free invariants); former policy-divergence trace now agrees and is pinned as regression**  — **REVERIFY on origin/next 5b7553e2 (branch-local fix superseded pending re-verification; see reconciliation-next-5b7553e2.md)** — **RESIDUAL FIXED on canonical scheduler post-merge: ported refund reproducers failed on next (ownerless/dead-owner reservations stranded parked queue); recompute_ownerless_reservation_after_refund added (live-head earliest_for, absent-set = now); 127/127 scheduler tests incl. ported safety/wide oracles, mutant killed** | fixed (review pending) |
| B3-D07 | medium | B3 | OutboundRequestError (errors.rs) | Loses error source chain and `is_api_error` safety classification | open |
| B3-D08 | low | B3 | outbound actor backpressure | Bound weaker than documented: unbounded lifecycle channel, up to 2× capacity pending | open |
| B3-D09 | low | B3 | InMemoryOutboxStore | Retains every record forever; scans/sorts all records per claim | open |
| B3-D10 | low | B3 | outbox worker | Scheduler-unavailable reschedules have no attempt budget (indefinite loop) | open |
| B3-D11 | low | B3 | token redaction paths | Redaction gaps outside `From<reqwest::Error>` path  — **FIXED for production paths (free download_file_stream terminal hide_token map covers send/status/chunk errors; hide_token generalized to any path position incl. prefixed bases with unit pins; short secrets still hide whole URL). Residual: public Network variants remain constructible with unsanitized errors (sealing is a breaking API change, documented must-not-create note stands)** | fixed (partially) |
| B3-D12 | low | B3 | outbox worker boundary | Error-source loss at boundary  — **FIXED (OutboxWorkerError::source() returns the store error; chain/downcast pinned by test, mutant killed). outbox.rs verified byte-identical on origin/next, fix applies cleanly to reconciliation** | fixed (review pending) |
| B3-D13 | low | B3 | bot/download.rs vs net/download.rs | Local download inconsistent between paths; network path never flushes destination | open |
| B3-D14 | low | B3 | adaptor/scheduler/envelope | Hot-path clones and allocations | open |
| B3-D15 | low | B3 | outbound types | Workers-target assumptions enforced nowhere in types | open |
| B3-D16 | low | B3 | Bot constructors | Public constructors panic on env/TLS/proxy failures; no fallible alternative | open |
| B3-D17 | low | B3 | RetryAfter penalties | Penalties always follow request scope (documented temporary policy) | open |
| B1-D01 | **high** | B1 | crates/teloxide-core/src/types/reaction_type.rs:8-35; message_origin.rs:10-47; background_type.rs:11-17; chat_member.rs:25; sole fallback message_entity.rs:380 | 34 of 35 internally-tagged enums lack unknown-variant fallback; one new TG discriminator fails the whole object decode (Update degrades to `Error(Value)`) | open |
| B1-D02 | medium | B1 | unique_json_value.rs:8-14,112-119; rich_message.rs:97,212,543; input_message_content.rs:79-88 | Duplicate-key rejection only on UniqueJsonValue paths; RichText/RichBlock plain Value collapses last-wins; InputMessageContent legacy fields overwrite silently  — **FIXED (manual Value dispatch in RichText/RichTextObject/RichBlock and InputMessageContent legacy capture routes through UniqueJsonValue/UniqueBinaryJsonValue by is_human_readable + top-level duplicate check; duplicate type/message_text/nested-duplicate pins, plain-Value mutant killed)** | fixed (review pending) |
| B1-D03 | medium | B1 | update.rs:371 (only deny_unknown_fields); message.rs:837-846 | Unknown fields silently dropped everywhere; preservation partial (MessageApiKwargs top-level only) | open |
| B1-D04 | medium | B1 | percentage.rs:33-52; rgb.rs:76-84 vs dice.rs:15-17, background_fill.rs:41-55 | Numeric ranges enforced inconsistently (Percentage/Rgb strict; Dice/Birthdate/StarAmount doc-only) | open |
| B1-D05 | medium | B1 | user.rs:69-71; bot_full_info.rs:69-101; message.rs:3398-3440; story.rs:29-32 | URL helpers `parse().unwrap()`/`expect` on unvalidated username → panic + query/path injection  — **FIXED (t.me/resolve URLs built via path-segment/query-pair APIs: hostile wire usernames percent-encoded as single segment/param value, no format+parse unwrap left; BotFullInfo panics documented with _opt steering; hostile-username pins + mutant killed)** | fixed (review pending) |
| B1-D06 | medium | B1 | message_origin.rs:14,22,30,41 | Missing `date` silently becomes epoch 1970 (`#[serde(default)]` on non-Option); file has no tests — **FIXED between bases per B1 review (`default` removed + tests added on 60ef6e74)** | false_positive (fixed) |
| B1-D07 | medium | B1 | input_message_content.rs:28-36,101-153 | Legacy shape exclusivity not enforced; Text silently wins over Location fields  — **FIXED (decode_existing applies the shared eight-shape selector on the legacy path; conflicting text/location/contact/invoice/widget payloads now error instead of untagged-first-wins; pairwise pins + mutant killed)** | fixed (review pending) |
| B1-D08 | medium | B1 | unique_json_value.rs:117,225-234; message.rs:296; update.rs:715 | JSON-centric manual decoders (`human_readable` hardcoded); number reconstruction relies on serde_json private `$serde_json::private::Number` protocol | open |
| B1-D09 | medium | B1 | input_file.rs:193-199,569-594 | Shared-reader InputFile buffers entire reader unbounded into RAM (OOM/DoS vector) | open |
| B1-D10 | medium | B1 | input_file.rs:46-50,208-221 | Attach-id unstable across pre-init clones; filename override doesn't reset id; Eq ignores id | open |
| B1-D11 | medium | B1 | message_entity.rs:338-381 | `Unknown` entity captures neither tag nor payload; round-trip rewrites type to "unknown", drops fields (untested) | open |
| B1-D12 | low | B1 | message.rs:296; rich_message.rs:97-111; Utf16OffsetMap | Whole-payload Value buffering at every dispatch level; offset map rebuilt per call | open |
| B1-D13 | low | B1 | message.rs:1; update.rs:1; inline_query_result.rs:1 | `large_enum_variant` suppressed file-wide in 3 largest enums; inconsistent boxing | open |
| B1-D14 | low | B1 | chat_id.rs:94-105 | `BareChatId::to_bot_api` dead in production, kept by `#[allow(unused)]` for tests | open |
| B1-D15 | low | B1 | types.rs module tree; `#[path]` mods in siblings | 3 policy modules undeclared in types.rs tree, pulled via `#[path]` | open |
| B1-D16 | low | B1 | 15 TODO/FIXME in types/**; dice.rs:34-36 stale IR comment | Untriaged markers incl. known sender_chat bug (message.rs:4401), stale schema.ron reference | open |
| B1-D17 | low | B1 | types.rs:487; until_date.rs:99 | Error string typo "timestump" pinned by test | open |
| B1-D18 | low | B1 | JsonSchema `cfg(test)`-only (220 files) | Downstream can never generate schemas; False/True attribute asymmetry | open |
| B1-D19 | low | B1 | chat_action.rs:5-56; no #[non_exhaustive] anywhere | Every new TG variant/field is breaking for downstream; compat decision unrecorded | open |
| B1-D20 | low | B1 | keyboard_button.rs:232-238; transaction_partner.rs:139-166; paid_media.rs:97-100 | Hot-path helpers deep-clone instead of borrowing | open |
| B1-D21 | low | B1 | update.rs:96-97,233 vs message.rs redacted Debug | `UpdateKind::Error(Value)` derived Debug prints full payload (may incl. credential fields)  — **FIXED (manual Debug for UpdateKind: Error variant summarized by shape/counts only, other variants keep derived format; leak reproducer pinned, mutant killed)** | fixed (review pending) |
| B1-D22 | low | B1 | chat_id.rs:66-79,109-114 | `ChatId::to_bare` guesses peer kind for out-of-range ids (incl. i64::MIN, 0) | open |
| B1-D23 | low | B1 | rich_message.rs:174-408 | 28-variant rich-text table in 4 parallel hand-written lists (drift hazard) | open |
| B7-D01 | **high** (corrected by review: SQLite probe-confirmed; PG proven by sqlx-core 0.9.1 source — pool return = ping only, passes inside open/aborted tx; Turso half refuted — WAL-drop clean) | B7 | crates/teloxide-storage/src/sqlite_v2.rs:429, postgres_v2.rs:403-412 (raw `BEGIN`, no Drop impl) | `SqliteTx`/`PgTx` use raw BEGIN instead of sqlx::Transaction: dropped tx returns connection to pool with open transaction; symptoms rotate (busy-lock BEGIN, `database is locked`, in-tx autocommit reads) — **FIXED in 08a37a21 (Drop guard: spawned rollback before pool return; forget without runtime); persistent tests committed; independent review accept-with-notes; F1/F3 follow-up in 83976e57, re-review pending** | fixed (re-review pending) |
| B7-D02 | medium (extended by review) | B7 | sqlite_v2.rs, postgres_v2.rs autocommit acquire; v2.rs:58-60 deadline_unix_ms | `Instant::now() + ttl` panics on Duration::MAX *after* lease row written (probe: panic + fencing=2); additionally `deadline_unix_ms` wraps on ALL backends incl. renew (probe: renew(u64::MAX ms) → Ok(true), lease already past, competitor acquires) — **FIXED in 08a37a21 (checked deadline_unix_ms + checked_instant_deadline validated before any write on all acquire/renew paths; TTL test pinned); independent review accept-with-notes; F1/F3 follow-up in 83976e57, re-review pending** | fixed (re-review pending) |
| B7-D03 | medium | B7 | V2 transaction backends | Transaction contract backend-divergent; in-flight ops can execute after commit — **F7 escaped-op fixed on all backends: SQLite/PG via TxState (test pinned), InMem/Turso via finished-flag (InMem test pinned; Turso live NOT RUN). Residual Low: drop-with-outstanding-futures executes inside open tx then rolls back (native review)** | fixed (review pending) |
| B7-F8 | **high** | maintainer-review | TxState Arc clones in escaped futures (v2.rs TxState) | Owner Drop did not close admission: retained unpolled op futures kept the native transaction alive via Arc clone and could execute after drop/cancelled-commit. **FIXED in b00a39f3: owner-lifecycle closed state (Drop sets closed; lock_active checks under mutex; take() closes) for SQLite/PG/InMem/Turso; drop/cancelled-commit retained-op tests pinned (SQLite pool=1, InMem, Turso); independent re-review pending** | fixed (re-review pending) |
| B7-D04 | medium | B7 | legacy redis_storage remove_dialogue | `unreachable!` + unchecked indexing → panic path — **REFUTED on current base by B7 review** (not reachable at 60ef6e74) | false_positive (fixed) |
| B7R-01 | medium | B7-review | sqlite_v2/postgres_v2 Tx drop paths | D01 trigger wider: failed/cancelled commit, rollback, begin also poison pool — **FIXED in 08a37a21 + begin-path completion 83976e57 (guard before BEGIN; cancelled-begin test); independent review accept-with-notes, re-review pending** | fixed (re-review pending) |
| B7R-02 | low | B7-review | TursoTx docs | Drop-rollback documentation unsubstantiated for raw BEGIN | open |
| B7R-03 | low | B7-review | trace_storage.rs | observe/recover not logged; update formats before write | open |
| B7R-04 | low | B7-review | legacy PG open | Legacy PG `open` races itself (race V2 already fixed) | fixed (review pending) |
| B7R-05 | low | B7-review | legacy SQLite recovery | Recovery can panic on stateful Serializer | fixed (review pending) |
| B7R-06 | low | B7-review | Turso reads | Silently reads non-BLOB values as absent — **FIXED in 2a00f9eb (ConversionFailure on non-BLOB/non-NULL); review pending** | fixed (review pending) |
| B7-D05 | medium | B7 | sqlite path handling | `file:` prefix silently becomes literal filename; URI params ignored (probe created file `file:probe3?mode=memory`) | open |
| B7-D06 | medium | B7 | V2 versioned store | Unbounded tombstone/generation retention; no GC/compaction | open |
| B7-D07 | medium | B7 | StorageError variants | Dead `NotFound`/`LeaseLost`; server detail leaked in `Backend` inconsistently | open |
| B7-D08 | low | B7 | redis_v2 response parsing | Panics on short arrays; silent defaults on parse failure — **FIXED in cb10f3c5 (outcome_int/outcome_bytes typed errors on all Lua reply paths; live Redis NOT RUN locally)** | fixed (review pending) |
| B7-D09 | low | B7 | lease expiry (distributed backends) | Expiry compares client clocks | open |
| B7-D10 | low | B7 | backend implementations | Duplicated autocommit/Tx implementations already drifting | open |
| B7-D11 | low | B7 | InMem tokens/leases | Forgeable tokens; fencing starts at 0; token semantics inconsistent across backends | open |
| B7-D12 | low | B7 | Cargo features | Dead legacy `sqlx` feature; Cloudflare feature silently no-ops off-emscripten | open |
| B7-D13 | low | B7 | V2/serializer inputs | No size limits on values or serializer input | open |
| B7-D14 | low | B7 | pool/timeout config | Implicit and inconsistent across backends | open |
| B7-D15 | low | B7 | inmem capabilities test | Test fails on bare Wasm | open |
| B2-D01 | **high** | B2 | crates/teloxide-core/src/payloads/replace_sticker_in_set.rs:9; payloads/edit_ephemeral_message_media.rs:8; bot/api.rs:1357,2209 (at base) | Two payloads declare `MultipartPayload` but `Bot` mapped them to `JsonRequest`: new-file upload serializes as dangling `attach://` with no bytes. **origin/next: ReplaceStickerInSet fixed to MultipartRequest (:1357); EditEphemeralMessageMedia still JsonRequest (:2209)** | open (partially fixed upstream of base) |
| B2-D02 | medium | B2 | adaptors/parse_mode.rs:64-82,139-177; erased.rs:47-55; requests/request.rs:67-76 | `DefaultParseMode::send_ref` clones whole request, violating send_ref no-copy contract; forces Clone on 36 types; breaks `.erase().parse_mode()` stacking | open |
| B2-D03 | low (corrected by B2 review from medium: field audit leaves only log_out/close) | B2 | adaptors/cache_me.rs:31-37,102-116 | CacheMe invalidates only on set_my_name/set_my_settings; after log_out/close cached Me returned indefinitely | open |
| B2R-01 | **high** | B2-review | validation.rs:795; bot/api.rs:2188 (no MultipartPayload impl at all) | `EditEphemeralMessageText`: validation allows any source, but JsonRequest + no multipart impl ⇒ dangling attach:// with **no user workaround** | open |
| B2R-02 | low | B2-review | throttle retry loop | `RetryAfter=0` → tight infinite retry loop (amplifies B2-D09) | open |
| B2R-03 | low | B2-review | payloads/send_invoice.rs:44; create_invoice_link.rs:36; adaptors/trace.rs | Verbose trace also prints `provider_token`, not only secret_token (extends B2-D13)  — **FIXED (same redaction covers provider_token; audit of payloads shows secret_token+provider_token are the only credential-shaped fields)** | fixed (review pending) |
| B2-D04 | medium | B2 | requests/validation.rs:849-855,935-953; payloads/send_message.rs:19 | Local validation covers 24/205 payloads; locally-determinable length/range/count constraints unchecked (empty EditMessageText without rich passes) | open |
| B2-D05 | medium | B2 | requests/validation.rs:360-681,1090-1118 | Unbounded recursion in rich validation → stack overflow (abort) before stacker-guarded serialization | open |
| B2-D06 | medium | B2 | adaptors/erased.rs (2,995 lines) | Triple enumeration of 205 methods; ErasedRequester/ErasedRequest never Send/Sync; no unit tests in file | open |
| B2-D07 | low | B2 | adaptors/parse_mode.rs:349,461-479 | AnswerGuestQuery excluded from DefaultParseMode without stated reason/test | open |
| B2-D08 | low | B2 | adaptors/cache_me.rs:99,328,359-368 | CachedMeRequest HasPayload returns dummy payload disconnected from actual request | open |
| B2-D09 | low | B2 | adaptors/throttle_compat/request.rs:246-307; settings.rs:94 | Throttle retry unbounded by default; actor-death fallback sends unthrottled (documented legacy) | open |
| B2-D10 | low | B2 | adaptors/cache_me.rs:71,341,350,497; throttle_compat.rs:322-483 | Panic paths: RwLock unwraps; user callback invoked while holding mutex → poison cascade | open |
| B2-D11 | low | B2 | requests/request.rs:105-131; Cargo.toml:43 vecrem; throttle_compat.rs:9-12 | Dead commented Either impls; unused vecrem feature; stale "25 methods" doc (actual 27) | open |
| B2-D12 | info | B2 | payloads/get_chat_member_count(s).rs; kick/ban | TG alias payloads duplicate surface in every adaptor (upstream mirror; maintenance cost) | open |
| B2-D13 | low | B2 | adaptors/trace.rs:25,343-352; payloads/set_webhook.rs:37-38 | Verbose tracing logs secret_token in full payload Debug  — **FIXED (verbose trace redacts secret_token/provider_token string values in formatted Debug, escape-aware; unit + realistic SetWebhook pins; identity mutant killed)**  — **Residual noted (B2D13 review): verbose responses can still carry bare Ok("<token>") from GetManagedBotToken/ReplaceManagedBotToken and invite_link: values (no matching field name); follow-up redaction by response shape** | fixed (partially) |
| B2-D14 | low | B2 | requests/multipart.rs:84-106 vs json.rs:83-95 | MultipartRequest Deref bounds stricter than JsonRequest (asymmetric API) | open |
| B5-D01 | **high** | B5 | crates/teloxide/src/dispatching/dispatcher.rs (for_each_concurrent(None)) | Total concurrency/worker count unbounded by default; global limit is opt-in feature not in `full`. Still present in origin/next (feature-gated `update_queue_limit`) | open |
| B5-D02 | medium | B5 | dispatcher worker channels | Updates buffered in dead worker channel silently lost and can be overtaken | open |
| B5-D03 | medium | B5 | dispatcher handler execution | No handler timeout/shutdown grace: one stuck handler stalls key → loop → shutdown | open |
| B5-D04 | medium | B5 | dispatcher dispatch future + ShutdownToken | Cancelling dispatch future bricks Dispatcher, leaks detached workers (cf. B6-D08)  — **PARTIALLY FIXED on origin/next 5b7553e2 by ac939902 (#781): waiter release + terminal Cancelled phase + no lock poisoning; residual worker ownership on cancel-drop open (see B5-reverify-next.md)** | partial (next) | open residual |
| B5-D05 | medium | B5 | default logging handlers | Default logging emits full update payloads  — **FIXED (default unhandled-update log is id+kind summary via exhaustive UpdateKind tag match, never payload; unit pin + Debug-dump mutant killed). Opt-in verbose logging remains a follow-up API decision**  — **Residual tracked (B5D05 review): WorkerError::UpdateUndeliverable carries Box<Update>; default LoggingErrorHandler Debug-prints it (full payload) on that rare path — pre-existing, needs redacted Debug or summarized variant; builder doc scoped accordingly** | fixed (partially) |
| B5-D06 | medium | B5 | dispatcher drop paths | Several drop paths bypass error policies (distribution panic, malformed quarantine, dialogue storage errors)  — **FIXED for dispatcher-loop drop paths (MalformedUpdate/ErrorUpdate/DistributionPanicked reach worker_error_handler with id+size/count/message only, never payload; tests pinned, mutant killed). Residual: dialogue `enter` storage-failure drops remain log-and-skip by the staged #188 env behaviour (no policy access inside filter_map) — deferred design item** | fixed (partially) |
| B5-D07 | medium | B5 | distribution key vs dialogue key | Ordering silently depends on custom distribution key matching dialogue key | open |
| B5-D08 | low | B5 | worker_queue_size builder | `worker_queue_size(0)`/huge accepted, panics inside dispatch loop — **REFUTED by B5 review: fixed before audit base was re-verified (`config_limits.rs:3-5`, `try_worker_queue_size` dispatcher.rs:170-179, tests pass)** | false_positive (fixed) |
| B5-D09 | low | B5 | idle worker retention | Retention by monotonic historical peak; stale-prone cleanup; sequential awaits in loop | open |
| B5-D10 | low | B5 | dispatching/dialogue get_or_default | Public `get_or_default` can return different value than stored (Lean-proved only at u64 instance, B9)  — **FIXED (store-then-readback: returned == stored even for nondeterministic Default; lazy fallback only on readback failure/removal race; non-u64 Counted integration test pinned, mutant killed)** | fixed (review pending) |
| B5-D11 | medium | B5 | dialogue `enter` atomicity | Backend-dependent; `Unsupported` fallback non-atomic on miss, stuck on undecodable | open |
| B5-D12 | low | B5 | error/default handler panics | Misreported as handler panics  — **FIXED (per-phase catch_unwind with tagged origin: new WorkerError::ErrorHandlerPanicked/DefaultHandlerPanicked, non_exhaustive enum; reproducer tests pinned, mutant killed)** | fixed (review pending) |
| B5-D13 | low | B5 | ctrl-c handler task | Task leaked per built dispatcher, can die silently | open |
| B5-D14 | low | B5 | dispatch_with_listener bootstrap | Bootstrap panics; silent Me/Bot dependency overwrites | open |
| B5-D15 | low | B5 | per-update handling | DependencyMap cloned per update; watch subscription per iteration; filter value clones | open |
| B5-D16 | low | B5 | docs/dead surface | Stale docs; dead `stack_size`; opaque DefaultKey; cloudflare/turso without re-export | open |
| B5-D17 | low | B5 | backoff.rs | No jitter; retries synchronized across pollers | open |
| B5-D18 | low | B5 | LoggingErrorHandler | Logs eagerly before future polled | open |
| B9R-01 | medium | B9-review | .github/workflows/downstream-compat.yml | Mutable `ref = "main"`, compile-only, failures invisible under continue-on-error | open |
| B9R-02 | medium | B9-review | release-package-preflight.yml | `cargo package --list` for only 4/8 crates; archive never built | open |
| B9R-03 | medium | B9-review | Rust cache usage in workflows | Unguarded Rust-cache save from PRs vs guarded Lake cache (poisoning path unassessed) | open |
| B9R-04 | low | B9-review | repo governance | No CODEOWNERS; gate scripts PR-executable | open |
| B9R-05 | low | B9-review | .github/workflows/ci.yml | No `timeout-minutes` anywhere in main CI workflow | open |
| B9R-06 | low | B9-review | fuzz/ corpus handling | Corpus non-persistent across CI runs | open |
| B9R-07 | low | B9-review | merge_group / master-push legs | Gaps in merge-queue and master-push coverage | open |
| B9R-08 | low | B9-review | feature-matrix depth | `--each-feature` check-only depth exists only for teloxide-core | open |
| B5R-01 | low | B5-review | worker cancellation paths post-#771/#774 | Path-dependent cancellation semantics (idle-cleanup aborts, shutdown-drain detaches on host, Emscripten aborts everywhere); busy-worker abort in receive-window unreported | open |
| B5R-02 | low | B5-review | dispatcher.rs:408-410,1019 | Ctrl-C spawned in `build()`; panics outside runtime | open |
| B5R-03 | low | B5-review | distribution.rs:34-36; get_chat_id.rs:23-27 | `business_connection` updates fall outside both ordering and dialogue, undocumented | open |
| B5R-04 | low | B5-review | stop.rs:62-71; dispatcher.rs:641 | Panicking waker loses wakeups, can kill dispatch loop | open |
| B5R-05 | low | B5-review | dispatcher.rs:1320-1322 | Unbounded `mem::forget` of unknown panic payloads without metric | open |
| B8-D01 | medium | B8 | crates/teloxide-auth/src/oidc.rs:132-222 | OIDC token/JWKS inputs unbounded before allocation (full parse+decode before caps)  — **FIXED (pre-decode caps: JWKS document 256 KiB, n/e encoded lengths 8192/256 chars before decode, id_token 16 KiB before segment decoding; absurd-padding + oversized-token reproducers pinned)** | fixed (review pending) |
| B8-D02 | low | B8 | oidc.rs:162-175 | No minimum RSA modulus/exponent sanity in OIDC loader  — **FIXED (loader rejects modulus <2048 effective bits and odd-exponent violations e<3/even; weak-key pins + mutant killed; legit e=3 with 2048-bit modulus accepted)** | fixed (review pending) |
| B8-D03 | low | B8 | oidc.rs:274-283 | OIDC trait verify silently accepts `expected_nonce = None`  — **CHECKED per triage (not-auto-bug): nonce optional by flow; struct-level rustdoc now states trait path carries no nonce expectation and nonce-issuing flows must call verify_id_token(Some(..))** | checked (docs) |
| B8-D04 | low | B8 | identity.rs:105-116 | `random_token(0)` returns empty; per-byte RNG draws + per-byte hex Strings | open |
| B8-D05 | medium | B8 | oauth.rs:836,1040,1067-1081,1147-1150 | Token-family hashes append-only forever; rotation revocation O(n) per rotation, O(n²) lifetime | open |
| B8-D06 | medium | B8 | oauth.rs:846-858,976-978,1067-1081 | Revocation side-effects swallow errors (`let _ =`); superseded access token stays valid  — **FIXED (superseded-access kills propagate first error after attempting all hashes; rotation kills BEFORE its CAS so failure aborts rotation with refresh still usable; failing-backend reproducer pinned, swallow mutant killed)** | fixed (review pending) |
| B8-D07 | low | B8 | oauth.rs:806-818 | Auth code minted before take-once CAS → orphan CodeRecords under poll bursts | open |
| B8-D08 | low | B8 | oauth.rs:676-705,778-799,1321-1325 | Three records written non-atomically; pending record has no expiry → Pending forever | open |
| B8-D09 | low | B8 | oauth.rs:1135-1180 | Hashes appended before token insert → dangling hashes / half-pairs on failure | open |
| B8-D10 | low | B8 | axum_adapter.rs:313-322 | `/authorize` "unreachable" fallback concatenates code/state unencoded into redirect | open |
| B8-D11 | low | B8 | oauth.rs:68-91,1298-1301 | OAuthConfig::validate: issuer need not be absolute; scope tokens unvalidated | open |
| B8-D12 | low | B8 | error.rs:3-4,77-78 | Error doc promises no stored-record embedding; Storage Display embeds backend error | open |
| B8-D13 | info | B8 | axum_adapter.rs:145-159; rmcp_adapter.rs:157-168 | Bearer parsing duplicated verbatim; no RFC6749 Basic auth; PKCE charset stricter than RFC7636 | open |
| B8-D14 | medium | B8 | macros command.rs:56-66; command_name.rs:6-8; bot_commands.rs:211-219 | No validation of final command namespace (duplicates/collisions pass silently) | open |
| B8-D15 | medium | B8 | command_enum.rs:55-63; command.rs:68-71; bot_commands.rs:196-208 | prefix/separator/command_separator unchecked (empty/@ break parsing semantics) | open |
| B8-D16 | low | B8 | command_attr.rs:97,101-127,200-206; fields_parse.rs:136-138 | Poor diagnostics: omitted valid keys, unnamed duplicate error, silent description join, useless span | open |
| B8-D17 | low | B8 | bot_commands.rs:20-30 | Any proc-macro-crate error mapped to `::teloxide` → cascade of unresolved-path errors | open |
| B8-D18 | low | B8 | bot_commands.rs:210; fields_parse.rs:126,150,187 | Generated parse always allocates owned args per message | open |
| B8-D19 | info | B8 | attr.rs:26-34,208-234 | syn-1-era parser debt: TODOs, commented expect_path, joke diagnostics | open |
| B8-D20 | medium | B8 | moderation lib.rs:40-60,396-1008 | `TargetRef` pub variants bypass validation (User(-5)); executors take raw i64, never TargetRef | open |
| B8-D21 | medium | B8 | moderation lib.rs:373-379,928-1006 | Duplicate target ids in batch never rejected → Telegram effect fires twice | open |
| B8-D22 | medium | B8 | moderation lib.rs:714-723,827-836,971-1005 | revoke/undo finish errors abort batch losing partial outcomes; restriction executor continues  — **FIXED (uniform per-target failure semantics: NotStarted / RevokedUnrecorded / AppliedUnrecorded; batch continues; reproducer tests pinned)** | fixed (review pending) |
| B8-D23 | medium | B8 | moderation lib.rs:962-998 | Cancellation between start/finish strands Processing forever; no reconciliation contract  — **FIXED (host reconciliation contract documented on all three store ports: stranded Processing → Unknown, never Pending; cancellation characterization test pinned)** | fixed (review pending) |
| B8-D24 | low | B8 | moderation lib.rs:792-842,938-970 | Store-returned expiries/actions trusted without cross-check vs preparation | open |
| B8-D25 | low | B8 | moderation lib.rs:95-135 | BatchTarget constructors unvalidated; "normalized" username never normalized | open |
| B8-D26 | low | B8 | moderation lib.rs:20-35,619-931 | Error taxonomy inconsistent (Store vs InvalidInput); no source(); empty batches unchecked | open |
| B8-D27 | info | B8 | moderation lib.rs:5-7,538-548 | Dead SenderChat surface; undo snapshot invariants unstated | open |
| B8-D28 | **high** | B8 | renderer html.rs:72-74,123-139 | `html::link` does not escape `"` in URL → attribute breakout (probe-verified)  — **FIXED (standalone html::link + code_block_with_lang share canonical render write_attribute escaping incl. `&quot;`; injection reproducer pinned, mutant killed; URL whitespace/scheme policy remains TG-SILENT follow-up)** | fixed (review pending) |
| B8-D29 | medium | B8 | renderer markdown.rs:84-96,101-103 | `markdown::link` label verbatim → `](` breakout forges destination (probe-verified) | open |
| B8-D30 | medium | B8 | render/tag.rs:187; render.rs:110,147-148 | Renderer panics on hostile entities: ilog10(0), offset+length overflow (probe-verified) — **maintainer triage 2026-12-14: already fixed on current base (decimal_len handles zero; saturating_add + checked ctor); exclude** | false_positive (fixed) |
| B8-D31 | medium | B8 | render/tag.rs:58-66; render.rs:113,184-186 | Zero-length/out-of-range entities emit fabricated tags (probe-verified) — **maintainer triage: partially fixed (`Renderer::try_new` checked; `new` documented unchecked)** | open (partially fixed) |
| B8-D32 | medium | B8 | render.rs:154-182; render/markdown.rs:24 | Markdown code/pre over-escaped (contradicts own escape_code contract; corrupts code content)  — **FIXED (TagWriter.write_code_char_fn + Code/Pre depth tracking in render walk; MarkdownV2 code/pre now escapes only backtick/backslash per TG spec, reserved chars verbatim; byte pin + mutant killed; HTML path unchanged)** | fixed (review pending) |
| B8-D33 | low | B8 | markdown/link_destination_policy.rs:2-4; render/markdown.rs:101-120 | Divergent destination policies; raw space/newline/controls in destinations; lang newline splits fence | open |
| B8-D34 | medium | B8 | render/markdown.rs:79-94 | CustomEmoji id / DateTime format interpolated unescaped into tg:// destinations (probe-verified)  — **FIXED for tg:// destinations (CustomEmoji id + DateTime format: destination-escape \\ and ), percent-encode &/# so ids/formats cannot close destination or forge query params; ordinary http link & separators preserved; reproducer tests pinned, mutant killed, legacy pin updated)** | fixed (review pending) |
| B8-D35 | low | B8 | render.rs:93-108; render/tag.rs:154-201 | Perf nits: rescans per blockquote, per-tag String alloc, clone per tag, expect() on overflow | open |
| B8-D36 | medium | B8 | statistics reputation.rs:3-6,16-43,124-148 | Reputation loader ignores documented FEATURES_V1/V2 whitelist; accepts any names/duplicates | open |
| B8-D37 | low | B8 | reputation.rs:47-65,152-158 | Pub fields allow NaN injection; overflow saturates sigmoid spuriously | open |
| B8-D38 | low | B8 | engagement.rs:10-50 | Engagement inputs unvalidated (ratios >1, impossible triples accepted) | open |
| B8-D39 | low | B8 | engagement.rs:55-86,139-177 | retention_table unbounded Vec per cohort; cumulative_returns rescans all users×days | open |
| B8-D40 | low | B8 | sentiment.rs:39-51; storage.rs:433-575 | Overflow panics (debug)/wraps (release) on extreme counts | open |
| B8-D41 | low | B8 | sentiment.rs:54-144 | Exact-string emoji matching (skin tones/ZWJ/whitespace → Unknown); linear scans + alloc per call | open |
| B8-D42 | medium | B8 | statistics storage.rs:35-39,322-575 | Storage scalability hotspots: O(N²) authors-index CAS Vec, whole-history re-encodes, sequential gets | open |
| B8-D43 | low | B8 | storage.rs:341-451; format.rs:10-30; train_reputation.py:5 | API taxonomy conflates caller/backend errors; unvalidated ranges; grapheme-splitting truncation; doc count wrong | open |
| B4-D01 | medium | B4 | crates/teloxide-core/src/serde_multipart/mod.rs:13-15; unserializers/ | Orphaned unserializers module: undeclared, missing submodules, undefined macro, dead test  — **FIXED in ded66d59 (orphan files deleted; revival impossible against current InputFile struct)** | fixed (review pending) |
| B4-D02 | medium | B4 | serde_multipart/mod.rs:50-65; serializers.rs; types/input_file.rs:575-593 | No limits before materialization in multipart (attachments, JSON parts, shared reader) | open |
| B4-D03 | medium | B4 | serde_multipart/mod.rs:108-115; integration_tests.rs:834-855 | Duplicate part names for post-init clones violate exactly-one-part-per-attach invariant | open |
| B4-D04 | medium | B4 | serde_multipart/mod.rs:33-47; requests/multipart_payload.rs:15-117 | Collected attachments never cross-checked against serialized attach:// ids | open |
| B4-D05 | medium | B4 | ron_check.rs:414-440,722-739; rust_types_check_codegen.rs:1559-1669 | Schema-checker blind spots pinned as passing tests (enums/ranges/bool/union unchecked) | open |
| B4-D06 | low | B4 | schema_overrides.json patch_ty vs patch.rs:264-320 | patch_ty table duplicated; JSON copy provenance-only, no equivalence test | open |
| B4-D07 | low | B4 | payloads/codegen.rs:1519-1545; rustfmt.toml | Determinism rides on rustfmt masking HashSet iteration order — **FIXED in ad55d79e (review pending)** | fixed (review pending) |
| B4-D08 | low | B4 | codegen.rs:72 | TELOXIDE_CODEGEN_WRITE=0 also enables write mode (presence check)  — **FIXED in ded66d59 (exact value "1" required)** | fixed (review pending) |
| B4-D09 | low | B4 | codegen.rs:146-166; local_macros.rs:2170-2177 | min_prefix panics on prefix-related param names; to_uppercase panics on empty  — **FIXED in ded66d59 (shorter-string return + unit tests)** | fixed (review pending) |
| B4-D10 | low | B4 | schema_from_ir.rs:49-71,280-440 | Silent fallbacks in IR lowering ("?" defaults) discard malformed-input errors — **FIXED in ad55d79e + residuals (IR arg / destination-add / synthetic-param nameless hard errors) in the B4C3r2 follow-up; `nameless_params_are_hard_errors` pinned, mutant killed** | fixed (review pending) |
| B4-D11 | low | B4 | schema_from_ir.rs; convert.rs:3-5; codegen.rs:146-149 | Dead/duplicated generator code (is_multipart_param discarded, notes/tg_categories unread, to_uppercase twice, ~100-line algorithm twice) | open |
| B4-D12 | low | B4 | patch.rs:190-204; codegen.rs:123-135 | Doc patches fail silently on drift; opaque duplicate-marker panics; typo  — **FIXED in ded66d59 via B4R-01 (exact-match assert on Replace; patches revived)** | fixed (review pending) |
| B4-D13 | low | B4 | types/input_file.rs:367-377,409-412,561-566; errors.rs:47-71 | IO errors become in-stream upload errors; wasm unsupported-source misclassified — **FIXED in ad55d79e (review pending)** — **wasm classification FIXED in ad55d79e (typed Error); in-stream open-error half remains** | fixed (partially) |
| B4-D14 | low | B4 | rust_types_check_codegen.rs:1025-1162; codegen.rs:37,151-156 | Schema-check tests read files outside crate; ../../rustfmt.toml hardcode | open |
| B4-D15 | low | B4 | docs/development/bot-api.md:7-8; tools/bot-api-dom/README.md | Stale runbook names deleted schema.ron/custom_v2.json as sources of truth — **FIXED in ad55d79e (review pending)** | fixed (review pending) |
| B1R-01 | low | B1-review | input_file.rs:600-601 (expects); max_quantity assert | Panic inventory incomplete in B1 (missed expects + undocumented assert) | open |
| B1R-02 | low true-value / medium fabrication | B1-review | file.rs:91-97 | Second default fabrication: `FileMeta.size = u32::MAX`  — **FIXED (FileMeta.size: Option<u32>; missing file_size deserializes to None instead of fabricated u32::MAX; skip-serialize when None; [**BC**] changelog entry, pairs synced)** | fixed (review pending) |
| B1R-03 | low | B1-review | types (explicit-null emitters, TopicId(i32), files() Vec allocs) | Found at old base, **fixed by rebase** per reviewer — excluded | false_positive (fixed) |
| B1R-04 | low | B1-review | types.rs:482 ("choro"); sticker.rs:98 (self-ref) | Two doc typos missed by B1 | open |
| B1-D01-note | high (corrected count) | B1-review | 35 tag attrs / 29 files; 4 sites already protected; ≈29 enums w/o fallback, ≈21 incoming-reachable | B1's "34 of 35" corrected by reviewer; severity high stands | open |
| B1-D05-note | medium (corrected) | B1-review | user.rs etc. | parse().unwrap() practically unreachable as crash (WHATWG encodes); defect is semantic injection, plus real panic in BotFullInfo::username() | open |
| B8R-01 | medium | B8-review | macros registration names | Duplicate registration names at different prefixes (probe `[foo, foo]`) — residual of B8-D14 | open |
| B8R-02 | low | B8-review | macros prefix validation | Unvalidatable `prefix` (`@` → unreachable command) — residual of B8-D15 | open |
| B8R-03 | medium | B8-review | renderer try_new | try_new does not validate TG nesting rules (crossing, bold>code, nested blockquote probe-Ok) | open |
| B8R-04 | low | B8-review | renderer DateTime format | Format not validated against TG regex `r|w?[dD]?[tT]?` | open |
| B8R-05 | low | B8-review | moderation port payloads | Port payloads beyond BatchTarget lack validation (residual class of B8-D25) | open |
| B8R-06 | low | B8-review | auth CAS retry limits (4/4/4/16/16) | Inconsistent retry budgets → 500 under contention | open |
| B4R-01 | medium | B4-review | patch.rs DOC_PATCHES (getFile case mismatch bot_api_ir.json:7952; addStickerToSet text absent; &lt; escaping) | Both `Patch::Replace` doc patches already dead today (live instance of B4-D12)  — **FIXED in ded66d59 (targets/text corrected to post-escape reality; get_file.rs regenerated; dead addSticker patch removed)** | fixed (review pending) |
| B4R-02 | medium | B4-review | schema gates ron_check/api_schema | Both gates one-directional: extra params/fields and stale override keys invisible | open |
| B4R-03 | low | B4-review | local_macros.rs:2186-2188 BCI workaround | Dead BCI branch; duplicated generators already diverged (BCI workaround only in one copy) | open |
| B4R-04 | medium | B4-review | api_schema checker-side lowering | Silent fallbacks checker-side; malformed object kinds silently erase objects | open |
| B4R-05 | medium | B4-review | multipart Content-Disposition (probe-verified) | User-controlled InputFile filenames reach multipart headers with CR/LF intact (header injection) | open |
| B4R-06 | low | B4-review | replace_block marker search | Cannot find markers in CRLF checkout; no EOL pin (.gitattributes absent) for generated files | open |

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
