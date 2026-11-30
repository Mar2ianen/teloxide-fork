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
| NB-03 — Future, empty, and malformed message content | **In progress; do not close yet.** The candidate preserves unknown content opaquely, stores recognized common metadata separately as typed data, keeps an empty shell distinct from unknown content, rejects malformed known content, and classifies service/media conflicts and compatibility aliases before decoding. An unknown content discriminator keeps accompanying known auxiliary fields opaque instead of promoting them to typed text or caption, while an auxiliary field with no content discriminator is still rejected. Ownership policy includes the typed paid-media and widget caption fields and rejects `has_media_spoiler` on widgets, which have no such field. Regressions include `nb03_unknown_message_content_is_preserved_without_becoming_typed_text`, `nb03_service_and_media_dispatch_rejects_mixed_discriminators_before_decode`, `nb03_known_fields_must_be_owned_by_the_selected_variant`, `nb03_future_content_with_known_auxiliary_fields_stays_opaque`, `nb03_auxiliary_field_ownership_matches_serde_roundtrip`, `nb03_compatibility_aliases_are_validated_in_both_directions`, `nb03_unknown_content_keeps_known_common_metadata_typed_and_observable`, and `nb03_empty_shell_and_known_malformed_media_keep_distinct_states`; `widget_message_captions_and_inline_contents_are_preserved` covers the widget wire shape. The pure production dispatch policy is source-linked and formally proved; Serde/parser glue remains Rust-tested, not Lean-verified. The immutable consumer cutover has not been performed; keep NB-03 open. |
| NB-04 — Additive common fields, duplicate keys, and ownership | **In progress; do not close yet.** The candidate preserves unrecognized top-level fields on known common messages through `MessageCommon::api_kwargs`, rejects collisions with schema-known fields, and rejects duplicate decoded keys at Message/Update boundaries. Regressions cover typed-text ownership, extension-map mutation rejection, all Message schema keys, duplicate escaped keys, and semantic roundtrips: `nb04_unknown_common_fields_are_preserved_with_known_text`, `nb04_extension_owner_rejects_every_message_schema_field`, and `nb04_duplicate_decoded_keys_are_rejected_at_the_message_boundary`. The field-ownership policy helper is source-linked and formally proved, but the Serde/duplicate-key boundary is runtime-tested only. Immutable consumer verification remains blocked; keep NB-04 open. |
| NB-05 — Rich content and nested message roundtrips | **Closed in teloxide.** Expandable blockquotes (including nested blocks), rich content in a full message, and a nested reply retain typed semantics through a canonical serialize/deserialize roundtrip. If legacy `text` and canonical `blocks` coexist, typed `blocks` wins; the core does not claim to retain the application-owned legacy projection. Regression: `nb05_expandable_quotes_and_nested_messages_roundtrip_at_the_core_boundary`. |
| NB-06 — Preserve RC3 UTF-16 owner/API | **Preserved; no new UTF-16 implementation.** The RC3 `src/types/message_entity.rs` implementation and UTF-16 specification are unchanged. The six Aeneas obligations cover the existing UTF-16 models plus source-linked actor/message-policy selectors. Extraction and `cargo lean-rust check` proved all six; strict build, 57-public-theorem axiom audit, source-link checks, and the full negative-mutation gate passed. The generated EOF normalizer now runs after `lean-rust check`, which otherwise reintroduces an extra blank line in `LeanRustGen/Csimp.lean`. New Serde/parser glue is not formally verified. |
| NB-07 — Immutable dependency/delta/release evidence | **19-file audit complete; immutable consumer cutover remains open.** See [`nedobot-vendor-delta-audit.md`](nedobot-vendor-delta-audit.md) for canonical/vendor/candidate blob IDs, semantic classifications, and evidence. Antispam revision [`5d5efce7f73dd107eca2381fe88a969616ff0112`](https://github.com/Mar2ianen/teloxide-antispam/commit/5d5efce7f73dd107eca2381fe88a969616ff0112) is pushed on `fix/teloxide-url-core-rc3`; it pins `teloxide-url 0.1.0` to teloxide-fork SHA `80f652aa037a5fd48ad7b0972b5b44a1d665d122`. The exact lock identities are `teloxide 0.21.0-rc.2` and `teloxide-core 0.17.0-rc.3`, both from that same SHA; RC3 is the core package version, not the `teloxide` package version. The antispam feature matrix, Clippy, fuzz-manifest check, Python tests, and GitHub CI run `46505269362` pass. NedoBot still points at antispam `c1e00f5`, so its immutable dependency graph has not been cut over. No NedoBot change or release action was made. |

The paid-media/widget ownership corrections were checked against the actual
Serde model structs and the official Bot API `Message` and `sendPaidMedia`
fields. The discriminator-by-auxiliary-field matrix is covered by
`field_ownership_matrix_is_explicit` and
`nb03_auxiliary_field_ownership_matches_serde_roundtrip`; the paid-media
caption getters have a separate regression.

## Compatibility and preservation contract

- `MessageKind::Unknown` stores opaque content as a JSON object, not original
  JSON bytes. Recognized common metadata accompanying that content is parsed
  separately into typed metadata and remains inside `Unknown`; metadata getters
  can observe it, while `Message::text()` and `caption()` return `None`. Unknown
  content is not a validation, authorization, or safe-forwarding decision. Its
  default `Debug` output redacts both payload and metadata.
- `MessageCommon::api_kwargs` preserves only unrecognized top-level fields on
  common messages. It does not retain unknown fields nested in media,
  service-message payloads, or message headers. Known Bot API fields cannot be
  inserted or serialized from the extension map; its default `Debug` output
  reveals only the number of retained fields.
- Media selection uses explicit discriminators. The documented
  `animation`/`document` and `venue`/`location` pairs are accepted with the
  first member selected; other conflicting media discriminators are rejected.
  A field that is not part of the known schema is treated as a possible future
  discriminator: known auxiliary fields that accompany it stay inside the
  opaque content, while an auxiliary field with no discriminator at all is an
  error.
- Message and update object duplicate keys are rejected after JSON escape
  decoding. Roundtrip guarantees are semantic JSON roundtrips, not byte-for-byte
  preservation.
- This adds a public `MessageKind` variant and `MessageCommon` field. Exhaustive
  matches and direct `MessageCommon` struct literals require migration; see
  `MIGRATION_GUIDE.md`. No package version bump is made on `next`; resolve the
  release version in the eventual versioned promotion.

## Verification and proof scope

- The focused `nedobot_unblock` integration suite passed: 23 tests, including
  the two semantic properties `property_unknown_content_roundtrips_semantically`
  and `property_conflicting_service_media_dispatch_is_order_invariant`. The
  separate unit regression
  `types::message::tests::empty_unknown_message_content_cannot_be_serialized`
  also passed and rejects an internally empty `Unknown`.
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
- The pinned formal workflow used `cargo-lean-rust 0.5.0`, `lean-rust 0.5.0`,
  and Lean 4.35.0. The current extraction has six reviewed obligations; all six
  are proved. The obligation manifest and three exact production-source links
  pass, as do the strict `LEAN_RUST_REQUIRE=proved` build and kernel audit
  (57 public declarations, eleven transitively covered private helpers; only
  `Classical.choice`, `Quot.sound`, and `propext`). The complete negative gate
  passed: each expected mutation was rejected and the restored final check,
  manifest, source links, strict build, and axiom audit all passed. The
  normalizer runs after `lean-rust check` to keep generated Lean output clean.
  The proofs cover the extracted UTF-16 and pure message-policy helpers, **not**
  Serde/parser glue, which is covered by Rust tests.
- The two message-policy obligations are exactly:
  `∀ discriminators, teloxide_utf16_verification.model_classify_message_discriminators discriminators = ok (_root_.message_policy_spec.classify_discriminators discriminators)`
  and
  `∀ selected field, teloxide_utf16_verification.model_message_field_is_owned selected field = ok (_root_.message_policy_spec.field_is_owned selected field)`.
  Their wrappers are in `verification/utf16/src/lib.rs`; Aeneas extracts the
  production helpers from `crates/teloxide-core/src/types/message_policy.rs`
  through the exact symlink `verification/utf16/src/message_policy.rs`. The
  first obligation proves the pure order-independent discriminator fold,
  including rejection of incompatible service/media selections and the two
  accepted alias pairs. The second proves the pure ownership table for selected
  variants and their auxiliary fields. A general theorem,
  `classifyDiscriminators_perm_of_valid`, proves that any permutation of a
  pairwise-compatible discriminator list classifies identically, rather than
  checking only the two documented alias orders. `message.rs` string-to-code
  mapping, JSON duplicate checking, alias payload validation, Serde decoding,
  and `MessageKind` dispatch glue are outside these obligations; they are
  covered by focused Rust regressions and semantic properties.
- The clean-checkout workflow does not use `git restore` or checkout to conceal
  generated changes. Its order is extract, `cargo lean-rust check`, normalize,
  verify manifests/source links/proofs, then fail if tracked or untracked
  checkout state is dirty. The normalizer only strips trailing newline bytes in
  four named generated Lean files, including `LeanRustGen/Csimp.lean`; it does
  not alter generated declarations or imports. The negative-mutation script's
  `restore_files` copies only its five saved proof/spec/lock/production inputs
  back and byte-compares them; this is separate from the CI clean-checkout
  assertion. The prior CI run on `4e8a43b4` repeatedly failed the clean-checkout
  check on `Csimp.lean` because `cargo lean-rust check` ran after normalization;
  this change moves normalization after that command. Re-running the full pinned
  negative gate in the Nix toolchain
  passed all baseline, mutation, and restored-final checks. Nix emitted a
  non-blocking HTTP 401 warning for the optional `tg-owt` Cachix cache; the
  required build and gate completed successfully. The exact clean-checkout
  workflow sequence was also run on committed candidate `3aa20775` and left no
  tracked or untracked changes. Its strict Lean build emits non-blocking
  `dead_code` warnings for shared message-policy constants not referenced by
  the smaller extraction harness.
- `scripts/check_utf16_package_preflight.sh` passed: the `teloxide-core`
  package archive contained 525 listed files and excluded Lean/Aeneas/UCD
  verification artifacts. Cargo also reported the existing locked
  `chacha20 v0.10.1` yanked-version warning; the package preflight succeeded
  without changing the lockfile.
- The exact NedoBot #193 head previously passed downstream all-target check,
  Clippy, and tests with local-path patches (804 passed, 16 ignored). This is
  compatibility evidence only; it does not establish an immutable Git
  dependency cutover.
- In a disposable exact-head checkout, locked Cargo metadata resolved
  `teloxide`, `teloxide-core`, and `teloxide-macros` from candidate commit
  `c9c2f55289415cf5556298725b1d8461cf260730` in both the main and fuzz roots.
   However, `cargo check --workspace --all-targets --locked` and
  `cargo check --manifest-path fuzz/Cargo.toml --locked --all-targets` failed:
   the candidate `teloxide` brings `teloxide-core 0.17.0-rc.3`, while NedoBot's
   then-pinned `teloxide-url` from antispam commit `c1e00f5` depends on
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
- Downstream `--no-default-features` and PostgreSQL integration are separate
  observations, not NB-06/NB-07 criteria: the former failed on pristine #193 at
  `catalog.rs:429,453`; 16 downstream tests were ignored and PostgreSQL
  integration was not run. No production database was used. The candidate
  teloxide workspace's own no-default-features check passed.

## Remaining downstream cutover work

1. Review the pushed antispam revision
   `5d5efce7f73dd107eca2381fe88a969616ff0112` on
   `fix/teloxide-url-core-rc3` and its exact Cargo identities above. It is
   committed and pushed, but is not merged, released, or published as a crate.
2. In a separately authorized NedoBot dependency update, pin the main and fuzz
   roots to that same immutable antispam revision and verify locked
   metadata/tree, all-target check, Clippy, and tests. Keep the RC1
   compatibility harness on its older core.
3. Report the no-default-features baseline failure and ignored PostgreSQL tests
   separately; do not mask either with a local-path patch. They are not proof of
   NB-06 or NB-07 completion.
4. Do not edit NedoBot, merge either PR, publish a crate, or make a deployment
   claim as part of this teloxide PR.
