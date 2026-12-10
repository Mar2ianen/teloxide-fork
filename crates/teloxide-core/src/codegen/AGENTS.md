# Bot API code generation

Inherit root and core instructions. Follow the [Bot API runbook](../../../../docs/development/bot-api.md).

- Own schema interpretation, validation and deterministic generation. generation input is the canonical JSON IR (`src/codegen/bot_api_ir.json`, reproduced by the DOM lane in `tools/bot-api-dom/`) and must be checked against the exact target-version official API; agreement between local mirrors is not an independent audit.
- Change canonical inputs/generator rather than generated payload/requester/adaptor files alone. Preserve generated fan-out, names, required/optional arguments, numeric domains, features, documentation and multipart traversal.
- Avoid introducing a new IR, generator, parser or schema source without approval. Reuse existing generation tools; keep build-time tooling out of runtime dependencies.
- Generate deterministically with no network/time-dependent output. Run regeneration and a second clean check, inspect the diff and distinguish generated churn from intentional contract changes.
- Test schema edge cases and actual generated API/wire behavior. Compare public generated API against the released crate, including feature combinations and downstream compilation; generated code that compiles may still be semantically wrong.
- For changed semantic mapping or validation rules provide source-linked Lean evidence and identify generation/toolchain assumptions; test the emitted Rust and wire behavior separately. Do not prove a separate hand-written mapping in place of production generation.
