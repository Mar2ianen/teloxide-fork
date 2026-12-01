# NedoBot #193 vendor delta audit

This records the 19 paths listed by handoff v7 in
`spec/NEDOBOT-VENDOR-DELTA.tsv`. The canonical comparison is
`teloxide-fork` `next` at `5d2723a8dce2806977373ddcd81019742281fdb2`; the vendored
comparison is NedoBot `162712486eeaac7f964c6c183e85c6e7218c502e`. Candidate blob
IDs are computed from the candidate worktree contents at audit time (HEAD
`1c21c6e6c2d52a5d3a634593090b04e3ee36ff31` plus the current re-review fixes
described in the handoff).

The IDs below are Git blob object IDs, not commit IDs. “Whitespace only” means
the canonical and vendored lines become identical after removing trailing
whitespace from each line. No vendor file was copied wholesale.

| Path (under `crates/teloxide-core/`) | Canonical blob | Vendor blob | Candidate blob | Audit finding and evidence |
|---|---|---|---|---|
| `CHANGELOG.md` | `d8b2003a70967e375687f35089180458feb5a53e` | `91b4d420172c2a9a17c996cb2009830830cfec02` | `94ad226cc55a91b4ff592ac82d90b1db4758d9ac` | Candidate keeps the RC3 release history and records opaque `Unknown`, common extras, duplicate-key rejection, and the paid-media caption fields. Vendor is on the older RC2 history; do not transplant it. |
| `Cargo.toml` | `c5c5271cdb6fa1b7357cc329f7b431e402672744` | `da906cb8a4d8e151e7427da3e80895bc233ff301` | `c5c5271cdb6fa1b7357cc329f7b431e402672744` | Candidate is byte-identical to canonical. Differences are RC3 version/workspace metadata, bench/dependency configuration, and package exclusion of Lean artifacts; retain canonical packaging. |
| `README.md` | `927425881af36f078abdfe89f11dbee00dbea12d` | `d2c7ad88efc70a7b56f98f1b3312199e466829ed` | `927425881af36f078abdfe89f11dbee00dbea12d` | Candidate is byte-identical to canonical RC3 documentation; vendor documents RC2. |
| `schema.ron` | `9a9e2ebbdc2ef665838ba3f35b87c9022fa0286c` | `47b95d5f67de1b39c303eab4376c602f39838229` | `9a9e2ebbdc2ef665838ba3f35b87c9022fa0286c` | Canonical and vendor differ only by trailing whitespace; candidate is canonical. `cargo test -p teloxide-core --features "full nightly" codegen -- --nocapture` passed (11 tests), including the RON schema consistency checks and regression coverage for arbitrary JSON object schemas. |
| `src/codegen/schema_check/rust_types_check_codegen.rs` | `21cd4c5b6fb41da63911367107b6da788fedbb99` | `fa118a5b8da6963165d44107dc7ac65af7735678` | `ccf0e5ec528d64ec9966d65bdf6e8e5f75210fcc` | Canonical and vendor differ only by trailing whitespace. Candidate adds an explicit `object` schema kind for the opaque JSON map and a focused regression; the codegen/schema suite passed (11 tests). |
| `src/lib.rs` | `528722a51bf432d4bbb6573552ef73e8f0e1525b` | `44668f71c21ef124383fcdb61640a8a5245dff18` | `528722a51bf432d4bbb6573552ef73e8f0e1525b` | Candidate is canonical. The vendor delta is the stale RC2 crate-version documentation; canonical records RC3. |
| `src/types.rs` | `78e93805b235acc2c09bd002f2bc92c8d4fd2ad5` | `d640f777097ac4dd4ad8941577df9d2d0265309c` | `6f43d5025bb12e1c44e42960335d09ba6b1ecf8c` | Candidate retains RC3 UTF-16 modules and adds `UniqueJsonValue`/wire-policy/message-policy module registration plus the NB-01 optional URL adapter behavior: missing, `null`, and empty string map to absent; malformed URL/type remains an error. Covered by `nb01_optional_custom_adapters_have_omission_and_malformed_value_coverage` and duplicate-key integration tests. |
| `src/types/animation.rs` | `e0cf5a0652c73ba29d9be21f1f811def8eac8651` | `6f805b71c3679de85cd9c52d98f6723ae8df0c4e` | `6f805b71c3679de85cd9c52d98f6723ae8df0c4e` | Candidate retains the vendor’s narrowly scoped `serde(default)` for optional MIME; malformed MIME still errors. Covered by `nb01_optional_media_mime_states` and full `Message`/`Update` omission tests. |
| `src/types/audio.rs` | `d959f0f18039f878321b8b23d6c21155b899e73e` | `8c8244d7f35424c350647708ec077df80bf28780` | `8c8244d7f35424c350647708ec077df80bf28780` | Same optional-MIME omission repair as Animation; malformed values remain errors. Covered by the NB-01 focused tests. |
| `src/types/business_messages_deleted.rs` | `bd0e0be711f062c0a0fad18d20dba0291c15474f` | `36a2a210e5e2cf7ac9ba2516677262e6ec18f1b7` | `bd0e0be711f062c0a0fad18d20dba0291c15474f` | Whitespace-only vendor delta; candidate is canonical. |
| `src/types/message.rs` | `c21a2c0a5d9bc53e19b5a9ee4c622028ec7eb9b9` | `4868cc4cc145851970879f4b106e692d9f0bc864` | `34f56aea2659050dc87e7d7871b45ef08dc828f1` | Candidate keeps unknown content opaque (no typed text/caption getters and redacted `Debug`), retains unknown common metadata semantically, rejects known-field ownership collisions and duplicate decoded keys, and classifies media discriminators explicitly. It gives paid media its Bot API caption fields/getters, leaves widget spoiler ownership off, and keeps known auxiliary fields opaque with future content. Only documented animation/document and venue/location pairs overlap; other conflicting discriminators error. Coverage: `nedobot_unblock` NB-03/NB-04 tests, `message_field_ownership_covers_the_complete_rust_schema`, the two semantic properties, and the complete 23-test focused integration suite. |
| `src/types/message_entity.rs` | `78df966fa9a11229032f71f7d9f78b4d1248780b` | `36325db91567dcc72cc01a1ee907039d231e3ae2` | `78df966fa9a11229032f71f7d9f78b4d1248780b` | Candidate is byte-identical to canonical RC3, not the vendor’s older UTF-16 implementation. It preserves the merged `Utf16OffsetMap`, checked parser, and legacy best-effort behavior. No UTF-16 implementation or specification changed; this PR's additional Aeneas models/proofs concern actor-policy and message-dispatch/field-ownership helpers. |
| `src/types/message_reaction_updated.rs` | `521265d877b2881ebc050cece0ef8297b1268dfd` | `b3664fa202c778e8c2f32e565c348c54074dbf48` | `ce3132ad17bacc5b2c7cfa92970e229266ad4b34` | Candidate replaces the missing-actor panic with a typed deserialization error and serializes context-specific `user`/`actor_chat` wrappers. Invalid supplied actors are not silently ignored; documented chat precedence is preserved. Covered by NB-02 missing, malformed, raw wire-shape, and roundtrip tests. |
| `src/types/parse_mode.rs` | `70b71308d4ba2d5d04cc4e8fe140871dc8c970d5` | `a7dab5675235ac3a791004ea6020d7da9fce7267` | `70b71308d4ba2d5d04cc4e8fe140871dc8c970d5` | Whitespace-only vendor delta; candidate is canonical. |
| `src/types/poll_answer.rs` | `4db57bbe11d3e0b960619892ed2e96667f5e7cfa` | `f92e4435fb87dfb5b1a9dad6caa65d4f303bae27` | `340b860b3261f77e862129bbd584f422a3e3f360` | Candidate serializes the voter with the poll-specific `user`/`voter_chat` wrapper and retains empty `option_ids` plus omission of empty `option_persistent_ids`. Missing/malformed voter and raw output/roundtrip behavior are covered by NB-02 tests. |
| `src/types/suggested_post_refunded.rs` | `d1ab194e08bd4a033512f1760db8e4a1c070643c` | `245dbd464d3f5373c3e6f670673e84a0a7b1c449` | `d1ab194e08bd4a033512f1760db8e4a1c070643c` | Whitespace-only vendor delta; candidate is canonical. |
| `src/types/update.rs` | `f2a8d1411a4f035dad00d418bd740b566df08b98` | `872ae5d236831fdabe639ec60b2770bc4553c1fe` | `1a43233712e9fe93c8d819f338afc5995cd3a4a2` | Beyond rustfmt changes and the `MessageCommon` fixture update, candidate uses `UniqueJsonValue` at the Update map boundary and rejects duplicate decoded keys before materializing a `Value`. Direct Message, nested Update, and nested-object duplicate tests pass. |
| `src/types/video.rs` | `cab631c063afa2a43fe84232ae97a22c50b53e3e` | `43d2058bfa89ae2fb582783ab7492031bb5f1913` | `43d2058bfa89ae2fb582783ab7492031bb5f1913` | Candidate retains the optional-MIME `serde(default)` repair; malformed values remain errors. Covered by NB-01 focused tests. |
| `src/types/voice.rs` | `0206dfa0b0233cad944cdced3fa7ff1c289dcc31` | `99bc2449376dee1bdcf834a1397760f2a3db6a01` | `99bc2449376dee1bdcf834a1397760f2a3db6a01` | Candidate retains the optional-MIME `serde(default)` repair; malformed values remain errors. Covered by NB-01 focused tests. |

## Overall disposition

- The four optional MIME fixes and the NB-02/NB-03/NB-04 runtime fixes are
  retained as narrow behavior changes, with raw-input Rust regressions.
- The RC3 package manifest and UTF-16 implementation remain canonical; the
  candidate changelog/handoff are RC3-aware rather than vendor copies. No RC2
  vendor copy is used.
- The five whitespace-only candidates (`schema.ron`, the codegen checker,
  `business_messages_deleted.rs`, `parse_mode.rs`, and
  `suggested_post_refunded.rs`) are semantically identical after trailing-space
  normalization and remain at canonical content.
- `schema.ron` and the schema checker are additionally exercised by the passing
  codegen/schema suite. The Rust/Serde/parser behavior is **TESTED**, not
  formally verified.
- The antispam candidate now pins `teloxide-url` to the same teloxide-fork SHA
  as its selected RC3 core; NedoBot's immutable dependency cutover remains
  unperformed. This source audit does not authorize changing NedoBot,
  publishing, tagging, or merging.
