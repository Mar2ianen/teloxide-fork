# B1-D21 fix review — commit 1de222a8 (manual Debug for UpdateKind)

Reviewer scope: adversarial check of `git show 1de222a8` against
`docs/audit/candidates.md` B1-D21 (`UpdateKind::Error(Value)` derived Debug
printed the full retained payload). All runs with
`TMPDIR=$PWD/target/tmp` in the audit worktree. Mutant touched only
`crates/teloxide-core/src/types/update.rs`; restored byte-identical
(sha256 `73df7060f48e88d38aded2f36e06fb7c89e88ce8896ce2057df0cc97f81fbc57`
before and after, `git diff HEAD` empty for the file).

## Verdict

**accept-with-notes.** The fix closes the B1-D21 leak: `Error` is summarized
by shape only, the other 30 variants keep the derived tuple format, and
completeness is compile-enforced (no wildcard). Notes below are non-blocking:
test-hardening gaps in the committed reproducer (reviewer probes covered
them) and the already-tracked B5-D05 residual Debug path for non-`Error`
updates, which is outside B1-D21 scope.

## Findings

### 1. Reproducer discriminates old vs new; mutant killed

- Committed test `error_kind_debug_redacts_payload` (update.rs:2131–2148)
  asserts the doctored secret values (`do-not-print-me`, `also-secret`) are
  absent and `2 fields` / `3 items` summaries are present.
- Mutant applied locally: `field(&summary)` → `field(value)` in the `Error`
  arm (i.e. print the retained value, the pre-fix derived behaviour). The
  test **FAILED** as required, panicking with the full payload printed
  verbatim:
  `Error(Object {"passport_data": Object {"secret": String("do-not-print-me")}, "payment": Object {"token": String("also-secret")}})`.
- File restored from backup; sha256 / `git diff HEAD` verify byte-identity.
  The mutant output is exactly what derived Debug produced pre-fix, so the
  test genuinely distinguishes old from new behaviour.

### 2. Non-regression of the other variants' format (byte-identical)

- Temporary differential probe (external test file, run, then deleted):
  a local `#[derive(Debug)]` mimic enum with the same variant names/payload
  types was compared against the manual impl for `Message`, `CallbackQuery`,
  `Poll` and `Malformed` payloads obtained by deserializing real updates.
  Output was **byte-identical for both `{:?}` and `{:#?}`** in all four
  cases; `Error` differed (intended). This matches how rustc implements
  derived tuple variants (via `debug_tuple`), which the manual arms mirror.
- Mechanical pairing check over the impl (update.rs:254–340): 31
  `Self::<Variant>(value)` arms, each paired with `debug_tuple("<Variant>")`
  of the same name (31/31 pairs match; name sets equal). No typo'd or
  swapped non-probed arm name.
- `Malformed` delegates to `QuarantinedUpdate`'s pre-existing redacted
  manual Debug (`id` + `raw_len_bytes` only, update.rs:389–397) — unchanged.

### 3. Completeness of the match (compile-enforced)

- Enum has **31 variants** (update.rs:97–246); the Debug match has **31
  arms** and **0 `_ =>` wildcards** in lines 254–340 (`grep -c` = 0).
  Adding a variant therefore breaks compilation until an arm is added —
  the exhaustiveness argument holds.
- The inner `Value` summary match is likewise wildcard-free over all six
  `serde_json::Value` shapes (Object/Array/String/Number/Bool/Null,
  update.rs:258–265).

### 4. Privacy of the summary; other print sites

- Reviewer probe asserted **exact** outputs for all shapes:
  `Error("<object: 0 fields>")`, `Error("<object: 1 fields>")` (for
  `{"SECRETKEY":"SECRETVAL"}`), `Error("<array: 0 items>")`,
  `Error("<array: 1 items>")`, `Error("<string>")`, `Error("<number>")`
  (for `987654321`), `Error("<bool>")`, `Error("<null>")` — no key, string,
  or number content appears, in plain or pretty (`{:#?}`) mode. Only shape
  cardinality (field/item counts) is disclosed, which is the stated design.
- Delegation verified by probe:
  - `Update` (derived Debug, update.rs:24) prints `kind` through the new
    impl: `Update { id: UpdateId(5), kind: Error("<object: 2 fields>") }`.
  - `StoredUpdate` (derived Debug, update.rs:406–413) is safe on both arms:
    `StoredUpdate(Update(Update { ... Error("<object: 2 fields>") }))` and
    `StoredUpdate(Quarantined { id: UpdateId(6), update: QuarantinedUpdate { id: UpdateId(6), raw_len_bytes: 45 } })` — no raw payload, no Error payload.
- Other sites audited: dispatcher `Error`/`Malformed` drop logs print only
  id + field/byte counts (dispatcher.rs:736–751); `summarize_unhandled_update`
  is tag-only. `WorkerError`'s `Display` is id-only, but its **derived
  Debug** (dispatcher.rs:1464) fed into `LoggingErrorHandler`'s `{:?}` log
  (error_handlers.rs:230) still prints a full `Update` for
  `UpdateUndeliverable` — for non-`Error` kinds this is the pre-existing
  B5-D05 residual (registry: "fixed (partially)"); for `Error` kind this
  fix incidentally redacts the payload there too. Out of B1-D21 scope.
- `Serialize for UpdateKind` still emits the retained value — that is the
  wire/persistence contract, not a Debug/log leak; unchanged and intended.
- Side benefit: Debug of a deeply nested retained value no longer recurses
  into it (O(1) summary), removing a potential stack-depth hazard on that
  formatting path.

### 5. Non-blocking notes

- The committed test pins secret *values* and counts for object/array, but
  not: keys-only leakage (a mutant printing only keys would pass), empty
  object/array, scalar shapes, pretty mode, or the other variants' format.
  All were covered by the reviewer probes above; recommend upstreaming the
  exact-shape assertions (six Value kinds) plus one derived-format pin as
  test hardening. Cosmetic: "1 fields" / "1 items" grammar.
- The summary allocates a `String` per Debug call (`format!` /
  `"<string>".to_string()`). Debug formatting is a cold path and this
  mirrors neighbouring redacted impls; acceptable.
- The commit also adds registry residual notes for B5-D05/B2-D13 in
  `docs/audit/defects.md`; these are documentation-only and consistent with
  the already-committed reviews of those fixes. No scope concern.
- Lean boundary unchanged from the fix commit: this is `fmt` string policy
  with no new proof claimed; runtime pins are the evidence.

## Test runs

All with `TMPDIR=$PWD/target/tmp`, worktree `/home/chechulin/Projects/teloxide-audit-wt`.

| Run | Command | Result |
|---|---|---|
| Baseline update suite | `cargo test -p teloxide-core --lib update` | PASS — 52 passed, 0 failed (before mutant and again after restore) |
| Reproducer under mutant | `cargo test -p teloxide-core --lib error_kind_debug_redacts_payload` with `field(value)` mutant | FAIL (expected) — full doctored payload printed; mutant killed |
| Restore check | `sha256sum` + `git diff HEAD` on `update.rs` | PASS — `73df7060…fbc57` identical, empty diff |
| Differential/format probe (temporary test, deleted after) | `cargo test -p teloxide-core --test b1d21_probe_tmp` | PASS — 3 passed: derived-equivalence (`{:?}`+`{:#?}`) for Message/CallbackQuery/Poll/Malformed, exact Error shapes, Update/StoredUpdate delegation |
| Completeness greps | variant/arm counts, `_ =>` count, name pairing | PASS — 31 variants, 31 arms, 0 wildcards in impl, 31/31 name pairings |
| Clippy | `cargo clippy -p teloxide-core --lib -- -D warnings` | PASS — clean |

**Final verdict: accept-with-notes.**
