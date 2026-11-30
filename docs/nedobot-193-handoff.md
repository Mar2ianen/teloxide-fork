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
  dependency cutover. After this branch has an immutable commit SHA, NedoBot's
  main and fuzz dependency roots must both be tested against that exact Git
  revision. Keep the RC1 compatibility harness on its existing older core.

## NB-01…07 disposition

| Item | Disposition and evidence |
|---|---|
| NB-01 — Optional fields and adapters | **Closed in teloxide.** Missing, `null`, valid, and malformed MIME values are covered for Animation, Audio, Video, and Voice; `SuggestedPostInfo::send_date` covers missing, `null`, valid, and malformed values. The optional URL adapter distinguishes `null`/empty, valid, and malformed values. Regressions: `nb01_optional_media_mime_states`, `nb01_omitted_media_mime_survives_message_and_update_decoding`, and `nb01_optional_custom_adapters_have_omission_and_malformed_value_coverage` in `crates/teloxide-core/tests/nedobot_unblock.rs`, plus the URL adapter unit test in `crates/teloxide-core/src/types.rs`. |
| NB-02 — Reaction/poll actor wire shape | **Closed in teloxide.** Missing actors and malformed known actor values are errors, never panics or silently ignored siblings. Serialization uses the context-specific `user`/`actor_chat` and `user`/`voter_chat` wrappers; chat wrappers keep their established precedence if both are supplied. Regressions: `nb02_missing_reaction_actor_is_an_error_not_a_panic`, `nb02_reaction_actor_uses_contextual_wire_wrappers_and_roundtrips`, `nb02_poll_voter_uses_contextual_wire_wrappers_and_roundtrips`, and `nb02_malformed_known_actors_are_not_ignored_when_a_sibling_is_valid`. |
| NB-03 — Future, empty, and malformed message content | **Closed in teloxide.** Unknown content is retained as opaque JSON and does not become typed text/caption. An empty shell remains `MessageKind::Empty`; malformed known media remains an error (and a malformed known update is quarantined as `UpdateKind::Error`), not `Unknown`. Manual unknown values cannot serialize over known fields. Regressions: `nb03_unknown_message_content_is_preserved_without_becoming_typed_text` and `nb03_empty_shell_and_known_malformed_media_keep_distinct_states`. |
| NB-04 — Additive common fields, duplicate keys, and ownership | **Closed in teloxide.** Unrecognized top-level fields on common messages round-trip semantically through `MessageCommon::api_kwargs`; typed fields remain the sole owner of known keys, and extension insertion rejects collisions. Duplicate keys are rejected after escape decoding, including nested values and the `Update` entry point. Regression: `nb04_unknown_common_fields_are_preserved_with_known_text` and `nb04_duplicate_decoded_keys_are_rejected_at_the_message_boundary`. |
| NB-05 — Rich content and nested message roundtrips | **Closed in teloxide.** Expandable blockquotes (including nested blocks), rich content in a full message, and a nested reply retain typed semantics through a canonical serialize/deserialize roundtrip. If legacy `text` and canonical `blocks` coexist, typed `blocks` wins; the core does not claim to retain the application-owned legacy projection. Regression: `nb05_expandable_quotes_and_nested_messages_roundtrip_at_the_core_boundary`. |
| NB-06 — NedoBot no-default-features lane | **Mapped; pre-existing downstream blocker, not fixed here.** `--no-default-features` fails on the pristine #193 head at `catalog.rs:429,453`, independently of this candidate. Do not attribute this failure to the teloxide patch or claim the downstream no-default lane passes. |
| NB-07 — NedoBot PostgreSQL integration | **Mapped; downstream verification remains outstanding.** The downstream all-target test result includes 16 ignored tests; PostgreSQL integration tests were not run for this handoff. Run them separately against disposable test databases before claiming DB-backed validation. No production database was used or changed. |

## Compatibility and preservation contract

- `MessageKind::Unknown` stores a JSON object, not original JSON bytes. Its
  content is opaque; `Message::text()` and `caption()` return `None`. It is not
  a validation, authorization, or safe-forwarding decision.
- `MessageCommon::api_kwargs` preserves only unrecognized top-level fields on
  common messages. It does not retain unknown fields nested in media,
  service-message payloads, or message headers. Known Bot API fields cannot be
  inserted or serialized from the extension map.
- Message and update object duplicate keys are rejected after JSON escape
  decoding. Roundtrip guarantees are semantic JSON roundtrips, not byte-for-byte
  preservation.
- This adds a public `MessageKind` variant and `MessageCommon` field. Exhaustive
  matches and direct `MessageCommon` struct literals require migration; see
  `MIGRATION_GUIDE.md`. No package version bump is made on `next`; resolve the
  release version in the eventual versioned promotion.

## Verification and proof scope

- The focused `nedobot_unblock` integration suite passed: 12 tests.
- Stable and MSRV 1.85.0 workspace test runs passed previously; each included
  584 core tests and the 12 focused unblock tests. Formatting, Clippy, examples,
  no-default-features, rustdoc, workspace tests, UTF-16 differential/oracle
  checks, and bounded fuzz smoke also passed as recorded in the task evidence.
- `scripts/check_utf16_formal_gate.sh` was rerun with the locally provisioned
  Lean/Aeneas toolchain and passed, including the negative tests. The four
  extracted UTF-16/actor-policy obligations are proved; the kernel axiom audit
  and production-source-link checks passed. These proofs cover the extracted
  UTF-16 and actor-policy functions, **not** Serde/parser glue, which is covered
  by Rust tests.
- `scripts/check_utf16_package_preflight.sh` passed: the `teloxide-core`
  package archive contained 523 listed files and excluded Lean/Aeneas/UCD
  verification artifacts.
- The exact NedoBot #193 head previously passed downstream all-target check,
  Clippy, and tests with local-path patches (804 passed, 16 ignored). This is
  compatibility evidence only; immutable-SHA verification of the final
  candidate is still required.

## Required immutable-SHA cutover checks

1. Commit this candidate and record its full Git SHA in the draft PR.
2. In the disposable exact-head NedoBot checkout, point both the main workspace
   and standalone fuzz workspace at that same immutable teloxide Git SHA. Do
   not leave local-path patches in the handoff evidence.
3. Run locked metadata/tree checks, all-target check, Clippy, and tests in both
   dependency roots. Keep the RC1 compatibility harness on its old core.
4. Report the no-default-features baseline failure and ignored PostgreSQL tests
   separately; do not mask either with the candidate dependency patch.
5. Do not edit NedoBot, merge either PR, publish a crate, or make a deployment
   claim as part of this cutover.
