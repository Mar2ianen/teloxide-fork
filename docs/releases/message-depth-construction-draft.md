# Draft: constructing messages with a checked depth

Prototype only. The candidate uses nine typed nodes for wire and construction. This is not a release decision; it matches ordinary native fixture coverage and requires real Workerd validation.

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
let updated = Message::try_from_parts(parts)?;
let previous = current.try_replace_kind(next)?;
```

The error returns its rejected input via `into_value()`; failed replacement
does not alter the existing message. Depth counts typed Message nodes, not
outer wrappers, inaccessible leaves, or opaque extension values.
