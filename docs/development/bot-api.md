# Telegram Bot API and code generation

## Sources of truth

1. Official [Bot API documentation](https://core.telegram.org/bots/api) and [changelog](https://core.telegram.org/bots/api-changelog), using a frozen snapshot for the exact target version.
2. The frozen HTML and source record under `docs/bot-api-10.5/`.
3. The neutral parser output `tools/bot-api-dom/expected-ir.json`, which must
   match `crates/teloxide-core/src/codegen/bot_api_ir.json` byte for byte.
4. The explicit Rust binding policy (`schema_overrides.json` and the pinned
   Telorite backend). It may adapt Rust types without redefining the protocol.
5. Generated Rust files. The historical RON and legacy mirror are comparison
   inputs, not independent sources of Bot API facts.

The local mirrors may agree and both be wrong. Do not claim full API coverage without independent external audit. Do not use a newer live schema as the sole authority for an older target. Current API and package versions come from actual release tags/manifests, not stale prose.

## Update procedure

Freeze the official sources. Inventory new, removed and renamed methods; changes to parameters, requiredness, types, numeric ranges and returns; object fields, renames, tagged unions, serialization names, multipart behavior and documentation-only semantic changes. Record the evidence and gaps. Separate work into reviewable API audit, leaf types/IDs, recursive rich-text types, rich blocks, media/multipart, methods, fixtures, renderers and final external comparison.

Update dependent types first. When the protocol contract changes, regenerate the
neutral IR with the pinned DOM parser from the frozen source, and keep both
copies of that IR byte-identical. Put Rust-specific choices in the explicit
binding policy or the pinned backend, not in the protocol facts. Regenerate
payloads, requester traits and every adaptor; inspect the full generated diff.
Do not hand-edit derived IR or generated Rust as the source of a change. A
temporary diagnostic edit must not survive the final commit.

For method changes, verify required arguments, optional setters, exact serialized names, documented ranges, `Into`/collection behavior, return types, inline/non-inline siblings, adaptor fan-out and deterministic output. Avoid narrowing types just because examples are small.

Add representative and malformed wire fixtures, trace every newly introduced nested `InputFile`, add focused regressions and wire-level tests across transport boundaries. Run the existing full validation matrix and document remaining gaps. Do not combine an entire API update and renderer rewrite in one unreviewable commit.

## Generator commands

The pinned public Telorite backend generates the checked-in method artifacts
and the supported type modules. The ordinary Teloxide workspace does not
depend on the tool. A clean checkout is required so the exact commit, IR and
compatibility overrides agree. For a work-in-progress API update, commit the
inputs in a scratch branch before generating.

Install the generator compiler once and use the formatter from this checkout:

```sh
rustup toolchain install 1.85.1 --profile minimal
tools/tba-full-codegen/run.sh --check
tools/tba-full-codegen/run.sh --stage /tmp/teloxide-generated-new
```

Check mode compares every emitted Rust artifact to the checkout; it does not
compare against its own output. Stage mode writes to a new directory only. It
does not overwrite checkout files or delete handwritten modules. Review the
staged diff relative to `crates/teloxide-core/src`, apply it and run the wire
tests and CI; review removed generated files explicitly. The isolated method
tool under `tools/tba-backend-parity` and the in-crate generator remain
independent comparison and rollback paths.

## Wire contract and Rust bindings

The frozen Bot API IR is the source for wire alternatives and whether Telegram
requires a field. Give a Rust name to a documented shape in the backend's
typed binding rules rather than repeating the same name as per-method
`param_ty` entries. The rules for `Recipient`, `BusinessConnectionId`,
`EffectId`, and `ParseMode` check the IR shape and preserve requiredness.
An explicit compatible override remains necessary when a method needs a
different public Rust contract. For example, the chat-only side of a split
chat/inline method requires its destination even though the unsplit HTTP
argument is optional.

Do not remove numeric bounds or infer protocol limits from a Rust type.
Record intentional API differences explicitly and add an independent
wire or compile test before changing a public signature.

## Local upload error boundaries

- A path-backed file that cannot be opened fails before the upload request is
  sent. A reader shared among `InputFile` clones may also be buffered before
  dispatch; a failure while preparing it is a local I/O error.
- A reader used directly by the native request body is polled as the upload
  streams. A read failure in this phase propagates through the HTTP transport;
  it is not evidence that the peer received no bytes. Do not retry the same
  reader automatically or convert this failure into success.
- The WASM Fetch transport rejects reader inputs before polling them. Use
  `InputFile::memory` when the caller already has the bytes.

For regression coverage, keep local preparation and body streaming separate.
A deterministic reader that yields one short chunk and then an I/O error
can verify propagation in an in-process body collector, with a matching
normal-EOF control. Neither case needs a live Telegram connection. If a
future change needs a different public error variant for in-stream reads,
specify it separately from retry and delivery semantics.
