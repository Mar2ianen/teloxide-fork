# Telegram Bot API and code generation

## Sources of truth

1. Official [Bot API documentation](https://core.telegram.org/bots/api) and [changelog](https://core.telegram.org/bots/api-changelog), using a frozen snapshot for the exact target version.
2. Archived documentation snapshot for that version.
3. `crates/teloxide-core/schema.ron` (method codegen source).
4. `crates/teloxide-core/custom_v2.json` (local consistency mirror).
5. Generated Rust files.

The local mirrors may agree and both be wrong. Do not claim full API coverage without independent external audit. Do not use a newer live schema as the sole authority for an older target. Current API and package versions come from actual release tags/manifests, not stale prose.

## Update procedure

Freeze the official sources. Inventory new, removed and renamed methods; changes to parameters, requiredness, types, numeric ranges and returns; object fields, renames, tagged unions, serialization names, multipart behavior and documentation-only semantic changes. Record the evidence and gaps. Separate work into reviewable API audit, leaf types/IDs, recursive rich-text types, rich blocks, media/multipart, methods, fixtures, renderers and final external comparison.

Update dependent types first, then both local method schemas when methods change. Modify source generators as necessary. Regenerate payloads, requester traits and every adaptor; inspect the full generated diff. Do not hand-edit generated files as the source of a change. A temporary diagnostic edit must not survive the final commit.

For method changes, verify required arguments, optional setters, exact serialized names, documented ranges, `Into`/collection behavior, return types, inline/non-inline siblings, adaptor fan-out and deterministic output. Avoid narrowing types just because examples are small.

Add representative and malformed wire fixtures, trace every newly introduced nested `InputFile`, add focused regressions and wire-level tests across transport boundaries. Run the existing full validation matrix and document remaining gaps. Do not combine an entire API update and renderer rewrite in one unreviewable commit.

## Generator commands

The standalone Telorite backend is the method generator. It emits payloads,
setters, requester methods, adaptor forwarding and the generated type-check
fixtures. It does not generate or replace source files under `src/types/`.

Use the formatter from this checkout's pinned Rust toolchain:

```sh
export RUSTFMT="$(rustup which rustfmt)"
cargo run --locked --manifest-path tools/tba-backend-parity/Cargo.toml -- --check
cargo run --locked --manifest-path tools/tba-backend-parity/Cargo.toml -- --stage /tmp/teloxide-methods-new
```

Check mode never changes the checkout. Stage mode writes only to a new directory;
review changes relative to `crates/teloxide-core/src` before applying them, and
remove obsolete generated payloads explicitly. Run the existing wire and CI
checks before merging. The in-crate generator stays available as an independent
comparison and rollback path during migration. The separate Cargo workspace
does not change Teloxide's normal dependency or feature graph.
