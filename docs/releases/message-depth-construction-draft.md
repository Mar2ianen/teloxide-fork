# Draft: constructing messages with a checked depth

Prototype only. The explicit limit below is a caller-provided test parameter,
not a release default. A common wire and construction limit is not yet selected.

Read `&message.kind` as `message.kind()`. Use `message.into_kind()` to consume
only the kind, or `message.into_parts()` to keep all owned fields. Unrelated
fields such as `message.chat` remain public and independently movable.

Before:

```rust,ignore
let updated = Message { kind: proposed, ..old };
let previous = std::mem::replace(&mut current.kind, next);
```

Construction prototype:

```rust,ignore
let mut parts = old.into_parts();
parts.kind = proposed;
let updated = Message::try_from_parts_with_limit(parts, limit)?;
let previous = current.try_replace_kind_with_limit(next, limit)?;
```

The error returns its rejected input via `into_value()`; failed replacement
does not alter the existing message. Depth counts typed Message nodes, not
outer wrappers, inaccessible leaves, or opaque extension values.
