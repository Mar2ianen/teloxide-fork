# Closed-state review

If a set of states is closed and known at compile time, represent it with types
and let the compiler enforce exhaustive handling where adding a state requires
a decision. This does not imply replacing focused getters, open extension
traits, or independent flags wholesale. Review the invariant before choosing
an enum; keep public API and behavior unchanged in refactors.

Compatibility applies to contracts that users and the protocol actually
depend on, not every intermediate implementation choice. A temporary adapter
introduced in this fork is not a permanent constraint. When a single clear
implementation can replace parallel paths, remove the adapter after testing
the affected public and wire contracts. If a necessary fix changes an
observable contract, review that change separately from a refactor.

## Message user traversal

An exhaustive Rust match checks variants. The separate schema check catches
new wire field paths, including fields added to an existing relevant variant.
Run it against the optional JSON projection from the existing typed TBA parser:

```sh
python3 scripts/check-mentioned-user-schema.py /path/to/typed-tba-projection.json
```

For the historical December 2 Bot API 10.5 review, the manifest records both
the capture SHA-256 and the projection SHA-256. If you already have the
archived projection, pass `--verify-pinned` to enforce its hash:

```sh
python3 scripts/check-mentioned-user-schema.py --verify-pinned /path/to/archived-projection.json
```

The exact historical exporter variant, original capture, and projection are
not distributed with Teloxide. This is a checksum check of an existing
artifact, not a reconstruction recipe. For a new export, use the
[existing TBA parser][parser-pin] with a compatible type projection and omit
`--verify-pinned`; a fresh export is not expected to match the archival hash.

[parser-pin]: https://github.com/teloxide/tba-parser/tree/b28b23b983ddd9ae616e699f2b3792c833bc9868

Run the self-contained regression fixture with
`python3 -m unittest discover -s scripts -p 'test_mentioned_user_schema.py'`.

The checker validates references from `Message` before filtering the graph
for relevance. It rejects unresolved references and unknown reachable shapes
unless the pinned documentation explicitly identifies the object as empty
and its name appears in `reviewed_unknown_leaves`. A resolved shape for one
of those names is traversed normally. The input is a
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
