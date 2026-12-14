# Single-SHA re-verification pass (2026-12-14)

After the primary audit (batches B1–B9 at base `00e24f93`), the audit branch
was rebased onto current `origin/next` tip **`60ef6e74`** and candidate
evidence was re-checked on that single SHA with `scripts/audit_reverify.py`
(read-only string/file probes; a False for "absent" probes is noted per row).
Candidates not listed below were **not** re-verified on the new base — their
status remains "audited at `00e24f93`", which is **not** a claim of absence.

## Results (still present unless noted)

| Probe | Candidate | Result on `60ef6e74` |
|---|---|---|
| `BLOCKED_FOREVER_DELAY` 365d + one-head-per-tick promote | B3-D01 | present |
| 10 s sleep on 5xx; 17 s timeout | B3-D05, B3-D06 | present |
| webhook secret compare + constant-time FIXME | B6-D01, B6-D02 | present (identical lines) |
| shutdown re-dispatch panic text | B6-D08 / B5-D04 | present (`shutdown_token.rs`) |
| 29 `serde(tag)` files vs Unknown in 4 | B1-D01 | present (unchanged counts) |
| `tme_url` parse().unwrap() | B1-D05 | present |
| "timestump" typo | B1-D17 | present |
| ReplaceSticker = MultipartRequest | B2-D01 (half) | **fixed in origin/next** |
| EditEphemeralMessageMedia = JsonRequest | B2-D01 (half) | **still broken** → candidate narrowed |
| parse_mode `self.clone().send()` | B2-D02 | present |
| no `depth` in validation.rs | B2-D05 | present (no depth budget) |
| `for_each_concurrent(None)` dispatcher.rs:1176 | B5-D01 | present (multiline call; first probe missed it) |
| no `jitter` in backoff.rs | B5-D17 | present |
| raw `BEGIN IMMEDIATE` sqlite_v2 | B7-D01 | present |
| `Instant::now() + ttl` unchecked | B7-D02 | present |
| `&quot;` only in code_block_with_lang (html.rs:100); general escape() unchanged | B8-D28 | present (first probe too broad; line check confirms) |
| `ilog10` in tag.rs | B8-D30 | present |
| `pub enum TargetRef` | B8-D20 | present |
| unserializers undeclared, files still on disk | B4-D01 | present |
| CODEGEN_WRITE presence check | B4-D08 | present |
| MSRV `exit 0` step; ci-pass needs | B9-D07, B9-D02 | present |
| `missing_docs` commented out | DOC-01 | present |

## Deduplication findings

- **B1-D09 ≈ B4-D02 (shared-reader part)** and **B5-D04 ≈ B6-D08**
  (same ShutdownToken cancellation root): keep both IDs (discovered
  independently per batch) but treat as one fix unit each when approved.
  B4-D02 additionally covers multipart part limits beyond the reader path.
- **B2-D01 splits**: ReplaceStickerInSet fixed on origin/next (exclude that
  half); EditEphemeralMessageMedia remains the live candidate.
- No other candidate was found already-fixed on `60ef6e74` by these probes.
  Absence of a probe hit is not proof of a fix — full re-audit of remaining
  candidates on `60ef6e74` is still owed before any fix is proposed.

## Second probe set (`scripts/audit_reverify2.py`, same SHA)

| Probe | Candidate | Result |
|---|---|---|
| plain `serde_json::Value` dispatch in rich_message.rs | B1-D02 | present |
| `0..=100` enforcement in percentage.rs | B1-D04 | present (asymmetry stands) |
| no `MAX` cap in serde_multipart/mod.rs | B1-D09/B4-D02 | present |
| `InvalidateMeRequest` occurrences = 8 in cache_me.rs | B2-D03 | probe inconclusive alone; batch+review govern (log_out/close unwired) |
| no `ErasableRequester: Send` bound | B2-D06 | present |
| pinning test `bounded_model_reservation_succession_inverts_fifo` | B3-D02 | present (reviewer re-ran PASS) |
| `fn source` somewhere in adaptor.rs | B3-D07 | probe too broad; reviewer confirmation governs |
| no `DefaultBodyLimit` in axum.rs | B6-D03 | present |
| `fn classify` in sqlite_path_policy.rs | B7-D05 | present (mechanism per B7 review) |
| no `MAX` const in oidc.rs | B8-D01 | present |
| `FEATURES_V1` occurs exactly 1× (definition only) | B8-D36 | present (never consulted) |
| no dedup in serde_multipart/mod.rs | B4-D03 | present |
| `utf16AuditSourceModules` hard-coded list | B9-D08 | present |
| `Unknown` in message_entity.rs | B1-D11 | present (lossy round-trip stands) |
| `recover` in sqlite_storage.rs | B5-D11 | present (matrix per B5 review) |

Remaining unverified-by-probe candidates are covered by batch evidence +
independent reviewer re-checks on the same base (9/9 reviews); probes above
add direct coordinator evidence for the listed subset. No candidate outside
the excluded set (B5-D08, B6-D05, B7-D04, B1-D06, B1R-03, B2-D01-half) was
found fixed on `60ef6e74`.

## Classification note

TG-SILENT verdicts are **not** confirmations of defects, and absence of a
Lean proof is not a bug. Classes (BUG/SECURITY/SPEC_VIOLATION/PERFORMANCE/
ARCHITECTURE/CODE_SMELL/FEATURE_REQUEST/DOC/FALSE_POSITIVE) are assigned per
candidate in `candidates.md` dossiers as they are written.
