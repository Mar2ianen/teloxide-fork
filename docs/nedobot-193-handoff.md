# NedoBot #193 teloxide-core handoff

## Scope and cutover boundary

- Candidate branch: `task/19-nedobot-unblock`, based on `next` at
  `5d2723a8dce2806977373ddcd81019742281fdb2`.
- Target: a focused draft PR to `next`; this is not a release, merge, or crate
  publication.
- Downstream reference: NedoBot PR #193 at
  `162712486eeaac7f964c6c183e85c6e7218c502e`. No NedoBot files, migrations,
  MCP handlers, SQL, or production data were changed. PR #80 and unrelated
  backlog work are untouched.
- Local-path Cargo patches established compatibility, but are not the final
  dependency cutover. The immutable-SHA attempt exposed a downstream dependency
  split described below; resolve that in a separate NedoBot/dependency change.
  Keep the RC1 compatibility harness on its existing older core.

## NB-01…07 disposition

| Item | Disposition and evidence |
|---|---|
| NB-01 — Optional fields and adapters | **Closed in teloxide.** Missing, `null`, valid, and malformed MIME values are covered for Animation, Audio, Video, and Voice; `SuggestedPostInfo::send_date` covers missing, `null`, valid, and malformed values. The optional URL adapter distinguishes `null`/empty, valid, and malformed values. Regressions: `nb01_optional_media_mime_states`, `nb01_omitted_media_mime_survives_message_and_update_decoding`, and `nb01_optional_custom_adapters_have_omission_and_malformed_value_coverage` in `crates/teloxide-core/tests/nedobot_unblock.rs`, plus the URL adapter unit test in `crates/teloxide-core/src/types.rs`. |
| NB-02 — Reaction/poll actor wire shape | **Closed in teloxide.** Missing actors and malformed known actor values are errors, never panics or silently ignored siblings. Serialization uses the context-specific `user`/`actor_chat` and `user`/`voter_chat` wrappers; chat wrappers keep their established precedence if both are supplied. Regressions: `nb02_missing_reaction_actor_is_an_error_not_a_panic`, `nb02_reaction_actor_uses_contextual_wire_wrappers_and_roundtrips`, `nb02_poll_voter_uses_contextual_wire_wrappers_and_roundtrips`, and `nb02_malformed_known_actors_are_not_ignored_when_a_sibling_is_valid`. |
| NB-03 — Future, empty, and malformed message content | **Closed in teloxide.** Unknown content is retained as opaque JSON and does not become typed text/caption. An empty shell remains `MessageKind::Empty`; malformed known media remains an error (and a malformed known update is quarantined as `UpdateKind::Error`), not `Unknown`. Manual unknown values cannot serialize over known fields. Regressions: `nb03_unknown_message_content_is_preserved_without_becoming_typed_text` and `nb03_empty_shell_and_known_malformed_media_keep_distinct_states`. |
| NB-04 — Additive common fields, duplicate keys, and ownership | **Closed in teloxide.** Unrecognized top-level fields on common messages round-trip semantically through `MessageCommon::api_kwargs`; typed fields remain the sole owner of known keys, and extension insertion rejects collisions. Duplicate keys are rejected after escape decoding, including nested values and the `Update` entry point. Regression: `nb04_unknown_common_fields_are_preserved_with_known_text` and `nb04_duplicate_decoded_keys_are_rejected_at_the_message_boundary`. |
| NB-05 — Rich content and nested message roundtrips | **Closed in teloxide.** Expandable blockquotes (including nested blocks), rich content in a full message, and a nested reply retain typed semantics through a canonical serialize/deserialize roundtrip. If legacy `text` and canonical `blocks` coexist, typed `blocks` wins; the core does not claim to retain the application-owned legacy projection. Regression: `nb05_expandable_quotes_and_nested_messages_roundtrip_at_the_core_boundary`. |
| NB-06 — Preserve RC3 UTF-16 owner/API | **Preserved; no new UTF-16 implementation.** The RC3 `src/types/message_entity.rs` implementation and UTF-16 specification are unchanged. This PR adds Aeneas obligations for the pure actor-policy selectors alongside the existing UTF-16 models; it does not change UTF-16 behavior or API. On PR head `66bad50`, pinned CI extracted and proved all four reviewed obligations and passed strict build, axiom, and source-link checks, but failed its final clean-checkout guard because extraction changed generated `LeanRustGen/Csimp.lean`; the EOF normalizer now includes that file. A separate local rerun previously stopped before proof checking on `cargo-lean-rust` generated-block resolution; it is not a theorem failure. New Serde/parser glue is not formally verified. |
| NB-07 — Immutable dependency/delta/release evidence | **19-file audit complete; immutable consumer cutover remains blocked.** See [`nedobot-vendor-delta-audit.md`](nedobot-vendor-delta-audit.md) for all canonical/vendor/candidate blob IDs, semantic classifications, and evidence. The immutable downstream graph still mixes RC2 and RC3 `teloxide-core` identities through `teloxide-url`; no NedoBot change or release action was made. |

## Compatibility and preservation contract

- `MessageKind::Unknown` stores a JSON object, not original JSON bytes. Its
  content is opaque; `Message::text()` and `caption()` return `None`. It is not
  a validation, authorization, or safe-forwarding decision. Its default
  `Debug` output redacts the payload. Common metadata accompanying unknown
  content remains opaque inside `Unknown`, rather than being reclassified into
  `MessageCommon::api_kwargs`.
- `MessageCommon::api_kwargs` preserves only unrecognized top-level fields on
  common messages. It does not retain unknown fields nested in media,
  service-message payloads, or message headers. Known Bot API fields cannot be
  inserted or serialized from the extension map; its default `Debug` output
  reveals only the number of retained fields.
- Media selection uses explicit discriminators. The documented
  `animation`/`document` and `venue`/`location` pairs are accepted with the
  first member selected; other conflicting media discriminators are rejected.
- Message and update object duplicate keys are rejected after JSON escape
  decoding. Roundtrip guarantees are semantic JSON roundtrips, not byte-for-byte
  preservation.
- This adds a public `MessageKind` variant and `MessageCommon` field. Exhaustive
  matches and direct `MessageCommon` struct literals require migration; see
  `MIGRATION_GUIDE.md`. No package version bump is made on `next`; resolve the
  release version in the eventual versioned promotion.

## Verification and proof scope

- The focused `nedobot_unblock` integration suite passed: 14 tests.
- The full workspace suite with `full nightly`, Clippy with warnings denied,
  formatting, examples, no-default-features, rustdoc, and the codegen/schema
  suite passed on the candidate worktree. The PR-head CI run on `66bad50`
  exposed a timing-sensitive pre-existing observer test under MSRV 1.85.0
  (1,000 scheduler yields did not allow its separate observer thread to deliver
  four events); the test now waits with a bounded timer instead. The complete
  MSRV unit/integration command passed locally with the CI-pinned `RUSTFMT`.
- The bounded `updates` libFuzzer smoke passed with the six sanitized P0 seeds
  in `fuzz/corpus/updates` (411,867 executions, no crash); it ran on a disposable
  copy and did not mutate the tracked corpus.
- The PR-head pinned formal CI run used `cargo-lean-rust 0.5.0`,
  `lean-rust 0.5.0`, and Lean 4.35.0. It extracted the four reviewed
  obligations; all four were proved, and strict extracted-code build, kernel
  axiom audit, and production-source-link checks passed. The job then failed
  its clean-checkout guard on generated `LeanRustGen/Csimp.lean`, before the
  executable-oracle and negative-mutation steps. The normalizer now covers that
  generated file; a full rerun is still required. The proofs cover the
  extracted UTF-16 and actor-policy functions, **not** Serde/parser glue, which
  is covered by Rust tests.
- `scripts/check_utf16_package_preflight.sh` passed: the `teloxide-core`
  package archive contained 523 listed files and excluded Lean/Aeneas/UCD
  verification artifacts.
- The exact NedoBot #193 head previously passed downstream all-target check,
  Clippy, and tests with local-path patches (804 passed, 16 ignored). This is
  compatibility evidence only; it does not establish an immutable Git
  dependency cutover.
- In a disposable exact-head checkout, locked Cargo metadata resolved
  `teloxide`, `teloxide-core`, and `teloxide-macros` from candidate commit
  `c9c2f55289415cf5556298725b1d8461cf260730` in both the main and fuzz roots.
  However, `cargo check --workspace --all-targets --locked` and
  `cargo check --manifest-path fuzz/Cargo.toml --locked --all-targets` failed:
  the candidate `teloxide` brings `teloxide-core 0.17.0-rc.3`, while the pinned
  `teloxide-url` from `teloxide-antispam` commit `c1e00f5` still depends on
  `teloxide` commit `76591fdf626974fac492f1f8eb411b3e4f4d7601` and its
  `teloxide-core 0.17.0-rc.2`. NedoBot call sites then pass the RC3
  `Message` to `teloxide-url`, which expects the distinct RC2 type. Clippy and
  downstream tests were not run against this immutable graph because it does
  not compile. Errors include `src/db/telegram.rs:371,433-434`,
  `src/db/url_evidence.rs:427,507`, `src/features/url_relations.rs:681`, and
  `src/telegram/url_targets.rs:7`. Aligning that transitive pin is outside this
  teloxide-only PR.
- The separate `testing/rc1-compat` manifest and lockfile were left unchanged;
  the harness still pins `teloxide-core 0.17.0-rc.1` at
  `84c3bc444676c94b29d4983cfc62621a974a818e`.
- A separate local attempt to rerun the formal gate stopped at
  `cargo lean-rust check` with “the lean! block `crate::utf16_spec` is not
  generated; build the crate (`cargo build`) first,” including after the
  pinned-flake extraction/build sequence. The generated cache contains a block
  module header split over lines, while the installed 0.5.0 resolver matches
  the module name on the first line. This is a cache-resolution blocker before
  proof checking, not evidence of a failed theorem. The RC3 UTF-16
  implementation/specification are unchanged; the added actor-policy proofs do
  not verify the Serde/parser boundary. Those changes remain **TESTED**, not
  formally verified.
- Downstream `--no-default-features` and PostgreSQL integration are separate
  observations, not NB-06/NB-07 criteria: the former failed on pristine #193 at
  `catalog.rs:429,453`; 16 downstream tests were ignored and PostgreSQL
  integration was not run. No production database was used. The candidate
  teloxide workspace's own no-default-features check passed.

## Remaining downstream cutover work

1. Coordinate a compatible `teloxide-url`/`teloxide` revision so NedoBot does
   not compile the same Telegram `Message` against both core RC2 and RC3.
2. In a separately authorized NedoBot dependency update, pin the main and fuzz
   roots to the same immutable candidate SHA and verify locked metadata/tree,
   all-target check, Clippy, and tests. Keep the RC1 compatibility harness on
   its older core.
3. Report the no-default-features baseline failure and ignored PostgreSQL tests
   separately; do not mask either with a local-path patch. They are not proof of
   NB-06 or NB-07 completion.
4. Do not edit NedoBot, merge either PR, publish a crate, or make a deployment
   claim as part of this teloxide PR.
