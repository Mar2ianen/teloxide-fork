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
number reconstruction is delegated to `serde_json::Number`. The current
pinned JSON text reader delivers a genuine arbitrary-precision number through
an owned string visit inside the number map. Textual object strings use
borrowed or temporary string visits, including escaped strings and reader input.
The duplicate-key buffer distinguishes those visits so literal singleton
objects stay objects on that path. Other formats and Serde intermediates may
present owned strings for both cases; this is not a general Serde guarantee.
Already-normalized JSON values cannot recover the original token shape.
The buffer does not parse or hard-code the private marker strings.

`Update::id` requires a `u32`-compatible number and rejects ordinary JSON
strings, floats, negative values, out-of-range integers, and objects matching
`serde_json`'s private `Number` representation. The typed wire decoder reads
the identifier with `next_value::<UpdateId>()`, so the marker-shaped object is
rejected in both the ordinary and `arbitrary_precision` configurations; the
decoder does not parse or special-case private marker strings.

The external-reply decoder also reads a top-level `message_id` as a typed
identifier. Extra reply fields read from JSON text use the duplicate-key buffer, including
the distinction above. A prior conversion to `Value` cannot recover the original
shape of the identifier.

This guarantee applies to the original JSON text, including polling responses.
An already-normalized `serde_json::Value` cannot recover the original wire
shape: with `arbitrary_precision`, `serde_json` normalizes
`{"$serde_json::private::Number":"42"}` to the number `42`, so
`serde_json::from_value::<Update>` cannot distinguish it from a genuine numeric
identifier. Decode from text (or construct a typed `UpdateId`) when the
original representation matters.

## Reading saved inline results from JSON

`InlineQueryResult` is an outgoing Bot API type. The four methods that accept
it do not return it, and neither webhook nor polling updates contain it.
There is no Telorite transport decoder to switch for this type.

If your application reads saved inline results and owns the original JSON
bytes, select the variant in a first pass, then deserialize those same bytes
into the concrete DTO. For the two affected outer coordinate variants:

```rust
use serde::Deserialize;
use teloxide_core::types::InlineQueryResult;

fn decode_saved_inline_result(bytes: &[u8]) -> serde_json::Result<InlineQueryResult> {
    #[derive(Deserialize)]
    struct Discriminator {
        #[serde(rename = "type")]
        kind: String,
    }

    match serde_json::from_slice::<Discriminator>(bytes)?.kind.as_str() {
        "location" => serde_json::from_slice(bytes).map(InlineQueryResult::Location),
        "venue" => serde_json::from_slice(bytes).map(InlineQueryResult::Venue),
        _ => serde_json::from_slice(bytes),
    }
}
```

This recipe does not require the tag to appear first. It rejects duplicate
tags, uses the concrete DTO's field validation, and leaves other variants on
their existing decode path. Do not insert a `serde_json::Value` conversion:
it cannot restore details of the original input. The recipe is JSON-only
and does not change standard `Deserialize`, the Telegram wire format, RON,
or CBOR. Telorite does not expose a second public decoder.

If decoding a concrete DTO works but the same valid input fails through an
internally tagged Serde enum, see [serde#1183](https://github.com/serde-rs/serde/issues/1183)
and add new information there instead of filing a duplicate Telorite issue.
If Telorite chooses the wrong variant, rejects valid Bot API input in a
concrete DTO, or changes the wire format, report that to Telorite.

## Baseline comparison

The full `teloxide-core` library tests were run on baseline
[`1c83f30f`](https://github.com/Mar2ianen/teloxide-fork/commit/1c83f30f) and
the C04 candidate with the same pinned nightly toolchain, `Cargo.lock`, and
features:

```sh
cargo test -p telorite-core \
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
