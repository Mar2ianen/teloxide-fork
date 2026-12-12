# Rich-text rendering

Inherit root and framework instructions. Consult [rich-text documentation](../../../../../docs/RICH_TEXT.md) and the [wire runbook](../../../../../docs/development/wire.md).

- Own shared semantic rich-text rendering to supported formats. Keep Telegram wire types and UTF-16/entity coordinates canonical in core; do not duplicate coordinate or parser logic. Related `html.rs` and `markdown.rs` in this crate's root, `teloxide`'s `utils/rich_text.rs`, and time-rendering callers must follow this policy when changing rendering semantics.
- Preserve supported formatting, legal nesting, ranges, escaping, optional attributes and Unicode handling. Explicitly document/report lossy fallback where a target format cannot express the input.
- Reuse existing semantic pipeline rather than per-format copies of shared policy. Do not invent a general-purpose HTML/Markdown parser or add dependencies outside scope.
- Test semantic output, nested entities, empty/boundary ranges, Unicode, invalid overlaps, escaping and lossy behavior for each supported target. Compare historical outputs semantically while retaining exact bytes where documented (such as escaping contracts).
- Prove changed pure rendering/range/escaping invariants in Lean, including relevant preconditions; external Telegram parser interpretation remains an integration boundary. Measure allocations and repeated traversal on large inputs.
