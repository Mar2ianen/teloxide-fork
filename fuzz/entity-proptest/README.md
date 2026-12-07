# telegram-entity-proptest

Test-only generator for Telegram Bot API formatting entities, as a first step
toward #149. Uses the existing public `teloxide-core` types and Proptest 1.11.0
(the version in the main workspace lockfile). It is an isolated workspace,
not a new published crate or a dependency of any production crate.

## Use

```rust
use proptest::prelude::*;
use telegram_entity_proptest::formatted_text;

proptest! {
    #[test]
    fn render_roundtrip(case in formatted_text()) {
        // Pass case.text and case.entities to the renderer and compare the
        // independently parsed semantic output with this original fixture.
        prop_assert!(!case.text.is_empty());
    }
}
```

From the repository root:

```sh
cargo +1.85.1 test --manifest-path fuzz/entity-proptest/Cargo.toml
cargo +1.85.1 fmt --manifest-path fuzz/entity-proptest/Cargo.toml -- --check
```

The standalone lockfile must be resolved and checked before integration.
The main workspace lockfile and existing CI gates are untouched.

## Domain

Based on the [Bot API nesting rules](https://core.telegram.org/bots/api#formatting-options):

- Nonempty spans with scalar-aligned UTF-16 offsets; offsets are computed from
  the generated text, not from teloxide's range mapper.
- A bounded tree of five styles, links, custom emoji and date/time leaves.
  Distinct styles can have identical boundaries or be nested over subranges.
- Code and pre are isolated blocks; quotes are top-level and contain only plain
  text and styles. No crossings, nested quotes, nested same-kind styles or
  overlapping code/pre.
- Unicode fragments include astral emoji, combining marks, ZWJ sequences and
  Markdown/HTML metacharacters.
- Shrinking operates on the tree and recomputes every range. No rejection
  sampling or independently shrinking integer offsets.

This is a conservative structural grammar, **not an authoritative validator**
or a complete generator of all Telegram entities. It does not claim that a
particular TDLib version, account or bot can send every generated payload.
TextMention, detected/passthrough entities, adjacent same-kind entities,
arbitrary input ordering, malformed shapes and richer quote combinations are
not covered yet. Custom emoji uses a fixed synthetic test fixture from the
public Telegram formatting example; date/time support must be checked against
the pinned oracle. Parser normalization (including trimming and merging) must
be explicitly specified before comparing round trips.

## Next steps

Pin and integrate the independent TDLib parser (see #149); establish a
normalization contract and add minimized regressions for #141, #142, #147,
and #148. Wire the generator into an opt-in differential harness only after
its own tests pass. No changes to Renderer, parser, formal assumptions, or
existing CI gates are made by this prototype.
