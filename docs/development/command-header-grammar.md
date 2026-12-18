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
the entire input as header and an empty argument suffix. The derive rejects
an empty separator. In particular a separator may contain or be `AT`; this
split happens before recognizing the destination, and before command lookup.

Only the first `AT` in the header can introduce a destination. With no `AT`,
the key is the header. With a valid destination it is the unchanged text
before that `AT`. With any other destination return `WrongBotName` carrying
the entire suffix, even if the command key would not be known. Match the exact
prefixed canonical keys first, then prefixed aliases. Otherwise return
`UnknownCommand` carrying the key unless an overlapping literal route
qualifies below. Pass the original raw argument suffix to the selected
parser; argument parsing itself is not specified here.

If the regular lookup has no command, consider only configured prefixed
names and aliases that contain the separator but not `AT`. Consume each
such name or alias literally and require the remainder to be empty, to
begin with the separator, or to begin with a destination. Run the same
separator-before-destination rule on that remainder. Exactly one literal
route must match: zero or multiple matches preserve the original
`UnknownCommand`. A malformed destination on the unique route returns
`WrongBotName`. A regular recognized command always keeps its precedence,
even if parsing its arguments fails; a regular `WrongBotName` error does not
try the literal routes.

## Evidence boundary

The derive emits the [canonical route selection source](../../crates/teloxide-macros/src/command_route_policy.rs)
into its local selection block. The policy handles already recognized routes
and already matched fallback candidates, retaining their argument payload
as-is. It does not tokenize input, check bot names, parse arguments, or
construct a command variant. The emitted parser invokes the selected
variant only after selection finishes.

The literal prefix and first separator/AT offsets are uniquely determined;
the disjoint whitespace and non-whitespace classes uniquely partition words.
The grammar tests construct inputs and expected observations independently,
and exercise the real helper and emitted derive. These bounded comparisons
do not establish a Rust refinement theorem or verify all procedural macro
expansions. Changes to required formal coverage need separate evidence.
