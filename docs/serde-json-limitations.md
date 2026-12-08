# Serde JSON compatibility limits

`serde_json` features are unified across the complete Cargo dependency graph.
If any dependency enables `serde_json/arbitrary_precision`, that feature is
active for this crate too; a downstream crate cannot turn it back off. The
wire decoder therefore tests both the ordinary configuration and a build with
`arbitrary_precision`.

With that feature enabled, `serde_json` represents arbitrary-precision numbers
through a private Serde map protocol. Serde-derived internally tagged and
untagged types may buffer input in Serde's private `Content` representation
before the final field type is known. A buffered arbitrary-precision number
can consequently reach a field deserializer as a map rather than as an `f64`.
This is an upstream interaction, not a Telegram wire-format error. Private
`Number` and `RawValue` markers are implementation details, can collide with
user object keys, and are not a supported grammar for application code.

The duplicate-key visitor builds JSON values directly from Serde's public
visitor API so unknown content containing marker-like keys is not fed back
through `serde_json::Value`'s private `RawValue` handling. Arbitrary-precision
number reconstruction is delegated to `serde_json::Number`; this necessarily
inherits its feature-dependent treatment of a singleton object matching the
private `Number` representation. The implementation does not parse or
hard-code private marker strings. If exact preservation of such an object is
required, existing Serde/serde_json APIs do not provide a stable distinction
from the arbitrary-precision number representation.

`Update::id` requires a `u32`-compatible number and rejects ordinary JSON
strings, floats, negative values, out-of-range integers, and objects matching
`serde_json`'s private `Number` representation. The typed wire decoder reads
the identifier with `next_value::<UpdateId>()`, so the marker-shaped object is
rejected in both the ordinary and `arbitrary_precision` configurations; the
decoder does not parse or special-case private marker strings.

`ExternalReplyInfo::message_id` follows the same owning-decoder rule: the
top-level wire visitor reads it with `next_value::<Option<i32>>()` before any
unknown field is buffered as `Value`, so an object matching the private
`Number` representation is rejected in both feature configurations. Unknown
reply extensions are not typed fields; they are preserved with the public
`serde_json::Value` semantics documented above, including the feature-dependent
singleton-object treatment. They are never coerced into `message_id` or another
typed reply field.

This guarantee applies to the original JSON text, including polling responses.
An already-normalized `serde_json::Value` cannot recover the original wire
shape: with `arbitrary_precision`, `serde_json` normalizes
`{"$serde_json::private::Number":"42"}` to the number `42`, so
`serde_json::from_value::<Update>` or
`serde_json::from_value::<ExternalReplyInfo>` cannot distinguish it from a
genuine numeric identifier. Decode from text (or construct typed identifiers)
when the original representation matters.

## Baseline comparison

The full `teloxide-core` library tests were run on baseline
[`1c83f30f`](https://github.com/Mar2ianen/teloxide-fork/commit/1c83f30f) and
the C04 candidate with the same pinned nightly toolchain, `Cargo.lock`, and
features:

```sh
cargo test -p teloxide-core \
  --features "full nightly serde_json/arbitrary_precision" \
  --lib
```

The comparison used `rustc 1.89.0-nightly (e703dff8f 2025-06-11)` and the
`Cargo.lock` whose SHA-256 is
`8c3f9c7c8607396d0dc16f7f96d48a58043b78be37a38c434e70db799466878a`.

The baseline had six failures: the four `inline_query_result` location/venue
tests, `sticker::tests::mask_serde`, and `message::tests::issue_481`. The C04
candidate had the same five location/venue and sticker failures;
`message::tests::issue_481` passed. The five remaining failures report
`invalid type: map, expected f64`. They are retained as upstream technical
debt: tests and assertions are not disabled or weakened, and
`arbitrary_precision` is not forcibly disabled.

Related upstream reports:

- [serde#1183](https://github.com/serde-rs/serde/issues/1183)
- [serde#1463](https://github.com/serde-rs/serde/issues/1463)
- [json#505](https://github.com/serde-rs/json/issues/505)
- [json#1108](https://github.com/serde-rs/json/issues/1108)
