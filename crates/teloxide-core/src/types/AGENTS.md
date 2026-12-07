# Telegram types and wire decoding

Inherit root and core instructions. Follow the [wire runbook](../../../../docs/development/wire.md).

- Own public Telegram value types, typed IDs, entity coordinates, discriminators, getters and canonical field ownership. Do not put handler or transport-recovery policy into value types.
- Derive standard traits when truthful; equality/hash must cover semantic data. Preserve documented numeric ranges, serialization names, presence/null semantics and feature-dependent behavior.
- Make known variant dispatch explicit and independent of field order. Handle conflicting discriminators, documented aliases, missing and duplicate keys; preserve unknown data to the extent promised by the contract. Do not silently reinterpret malformed data as a different known type.
- Reuse public Serde APIs. Do not depend on private markers or implement JSON grammar. Diagnose `flatten`, `untagged`, numeric buffering and Cargo feature unification against the release/PR baseline before changing architecture.
- Keep Telegram wire format separate from persistence/quarantine formats. Never claim lossless `Value` roundtrips for lexical JSON; raw byte preservation requires raw representation and tests at storage boundaries.
- Entity offsets must respect UTF-16 code units, Unicode scalar boundaries and existing checked conversions. No second UTF offset implementation in framework callers.
- Test discriminators, nested content, unknown and malformed input, Unicode edges, getters and serialization in relevant features. Historical corpus replay must compare observable semantics, including error categories and intentional rejection.
- Prove changed classification, field ownership, coordinate conversion and related pure invariants in Lean; document parser/string-mapping boundaries. No proofs against stale copies of production helpers.

- For newly introduced evolving types, consider constructibility, exhaustive matching, trait implementation commitments and future fields before publishing. Retrofitting `#[non_exhaustive]`, private fields or sealed traits can break users; review against release and obtain approval. Do not force a redesign of existing public types.
