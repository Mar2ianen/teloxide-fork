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

For an exact replay of the December 2 Bot API 10.5 capture, pass
`--verify-pinned` to enforce the projection SHA-256 recorded alongside the
capture SHA-256 in the review manifest. Omit it when reviewing a new export.
Reconstruct the exporter from [tba-parser at `b28b23b9`][parser-pin]
using the pinned [typed-parser replay handoff][projection-handoff]. The
handoff records how to prepare the offline lock and apply the plain-text and
typed DOM patches in order. With the prepared exporter and local capture:

```sh
# In the prepared exporter workspace:
cargo +stable run --locked --offline -- "$TBA_DOCS_HTML" /tmp/tba-local-projection.json
# In the Teloxide workspace:
python3 scripts/check-mentioned-user-schema.py --verify-pinned /tmp/tba-local-projection.json
```

The handoff and original capture require access to the research inputs; this
repository does not redistribute the capture or the projection. A fresh download
of the live Bot API page is not guaranteed to match the pinned SHA-256.

[parser-pin]: https://github.com/teloxide/tba-parser/tree/b28b23b983ddd9ae616e699f2b3792c833bc9868
[projection-handoff]: https://github.com/Mar2ianen/tba-schema/blob/6b126f7c8db0829d4acfffab09fe0be028e9bda1/research/p0/docs/typed-parser-integration.md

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
