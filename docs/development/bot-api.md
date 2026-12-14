# Telegram Bot API and code generation

## Sources of truth

1. Official [Bot API documentation](https://core.telegram.org/bots/api) and [changelog](https://core.telegram.org/bots/api-changelog), using a frozen snapshot for the exact target version.
2. Archived documentation snapshot for that version.
3. Canonical JSON IR `crates/teloxide-core/src/codegen/bot_api_ir.json`, reproduced byte-for-byte by the DOM lane in `tools/bot-api-dom/` from the frozen HTML snapshot, plus `crates/teloxide-core/src/codegen/schema_overrides.json`. (The legacy `schema.ron` input no longer exists; `custom_v2.json` survives only as a historical snapshot under `tools/bot-api-dom/legacy/` for pinned drift comparisons.)
4. Generated Rust files (produced by the `#[cfg(test)]` generators in `crates/teloxide-core/src/codegen/`; check-only by default).

The local mirrors may agree and both be wrong. Do not claim full API coverage without independent external audit. Do not use a newer live schema as the sole authority for an older target. Current API and package versions come from actual release tags/manifests, not stale prose.

## Update procedure

Freeze the official sources. Inventory new, removed and renamed methods; changes to parameters, requiredness, types, numeric ranges and returns; object fields, renames, tagged unions, serialization names, multipart behavior and documentation-only semantic changes. Record the evidence and gaps. Separate work into reviewable API audit, leaf types/IDs, recursive rich-text types, rich blocks, media/multipart, methods, fixtures, renderers and final external comparison.

Update dependent types first, then both local method schemas when methods change. Modify source generators as necessary. Regenerate payloads, requester traits and every adaptor; inspect the full generated diff. Do not hand-edit generated files as the source of a change. A temporary diagnostic edit must not survive the final commit.

For method changes, verify required arguments, optional setters, exact serialized names, documented ranges, `Into`/collection behavior, return types, inline/non-inline siblings, adaptor fan-out and deterministic output. Avoid narrowing types just because examples are small.

Add representative and malformed wire fixtures, trace every newly introduced nested `InputFile`, add focused regressions and wire-level tests across transport boundaries. Run the existing full validation matrix and document remaining gaps. Do not combine an entire API update and renderer rewrite in one unreviewable commit.

## Generator commands

Use the existing pinned workflow and [testing documentation](../testing.md). The repository distinguishes generation/write mode from checks. Inspect the active generator first; use the documented `TELOXIDE_CODEGEN_WRITE=1` mode when necessary, then run:

```sh
cargo test -p teloxide-core --features "full nightly" codegen -- --nocapture
cargo fmt --all
git diff --check
git status --short
```

A first run that generates a diff is not a pass. Inspect and rerun checks on intended final output. Compare the exact target API independently of codegen. See [repository map](repository-map.md) and [wire rules](wire.md).
