# Command header grammar

This specification covers header recognition by the plain helper and by a
generated `BotCommands` implementation, not Telegram command registration,
argument parsers, or authorization. The two public paths deliberately keep
their existing separator rules.

Let `W` be the Unicode White_Space class, `AT` be U+0040, and `fold` map the
ASCII uppercase interval to lowercase while leaving all other scalars
unchanged. A destination `D` is nonempty, lacks `AT`, and matches the configured
username under `fold`. No Unicode normalization or non-ASCII case folding takes
place.

## Plain helper

For configured literal prefix `P`, the accepted input has this form:

```text
P Leading Name [AT D] (W+ Word)* W*
Leading = W* if P is empty, otherwise empty
Name    = one or more scalars outside W and AT
Word    = one or more scalars outside W
```

In this mode `D` also excludes `W`. The output is the unchanged name slice and
unchanged argument word slices. The literal prefix is consumed before token
recognition and may itself contain whitespace or `AT`.

## Derived parser

The first occurrence of literal `command_separator` in the entire input
separates the header from the raw argument suffix. An absent separator gives
the entire input as header and an empty argument suffix. An empty separator
cuts at offset zero. In particular a separator may contain or be `AT`; this
split happens before recognizing the destination, and before command lookup.

Only the first `AT` in the header can introduce a destination. With no `AT`,
the key is the header. With a valid destination it is the unchanged text
before that `AT`. With any other destination return `WrongBotName` carrying
the entire suffix, even if the command key would not be known. Match the exact
prefixed canonical keys first, then prefixed aliases. Otherwise return
`UnknownCommand` carrying the key. Pass the original raw argument suffix to
the selected parser; argument parsing itself is not specified here.

Derivation rejects an enum when a canonical prefixed key or an alias equals a
different canonical key or alias in the same enum; the same unprefixed name
under different prefixes stays distinct. An alias equal to the variant's own
canonical key, and a repeated alias within one variant, are unreachable behind
the canonical arm and are dropped before validation and help rendering.

## Evidence boundary

The literal prefix and first separator/AT offsets are uniquely determined;
the disjoint whitespace and non-whitespace classes uniquely partition words.
The grammar tests construct inputs and expected observations independently,
and exercise the real helper and emitted derive. These bounded comparisons
do not establish a Rust refinement theorem or verify all procedural macro
expansions. Changes to required formal coverage need separate evidence.
