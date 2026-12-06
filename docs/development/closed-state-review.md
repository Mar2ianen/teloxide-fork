# Closed-state review

If a set of states is closed and known at compile time, represent it with types
and let the compiler enforce exhaustive handling where adding a state requires
a decision. This does not imply replacing focused getters, open extension
traits, or independent flags wholesale. Review the invariant before choosing
an enum; keep public API and behavior unchanged in refactors.

## Message user traversal

An exhaustive Rust match checks variants. The separate schema check catches
new wire field paths, including fields added to an existing relevant variant.
Run it against the optional JSON projection from the existing typed TBA parser:

```sh
python3 scripts/check-mentioned-user-schema.py /path/to/typed-tba-projection.json
```

The review is anchored to the quoted capture in the manifest. The input is a
local diagnostic artifact, not checked into this repository or consumed by the
Rust generator. The check compares a type-level graph, following fields that
can reach `User` or `Message`. It stops inside `User` and deduplicates cyclic
edges. It detects additions and removals to this graph; it does not claim that
every graph edge should be visited by the Rust helper or that Rust traversal
matches the recorded decisions. Any diff requires a review rather than
blindly refreshing the file.

In particular, `pinned_message` can expose the author of an accessible nested
message but is not traversed today. The business sender and ephemeral
recipient are other explicit scope decisions. Keep changes to any of these
out of the behavior-preserving refactor.
