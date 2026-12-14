# Bot API DOM lane

Frozen HTML → DOM → provider facts → neutral IR JSON → semantic checker →
golden comparison → scoped Rust-lowering spot-checks.

This lane is the canonical codegen input: `expected-ir.json` here is
byte-identical to `crates/teloxide-core/src/codegen/bot_api_ir.json`, the
`schema::get()` input consumed by the Rust generators. The legacy
`schema.ron` input was deleted; `custom_v2.json` (under `legacy/`) and the
Python audit in `docs/bot-api-10.5/audit.py` survive only as historical
snapshots for pinned drift comparisons. The legacy reader audit still
reports 196 pre-existing discrepancies against the same frozen HTML;
those are teloxide-mirror debt, listed in
`docs/bot-api-10.5/legacy-object-field-debt.json`, not parser findings.

## Components

- `provider/` — pinned snapshot of the first-party Rust DOM provider
  (html5ever DOM adapter + extractor/parser/semantics). Source of truth is
  [Mar2ianen/tba-schema](https://github.com/Mar2ianen/tba-schema) branch
  `fix/dom-heading-whitespace`, commit
  `f31b8eabb9a9567d05602d72538075d79defe79f`, directory
  `research/dom-provider/provider/`. See `PROVENANCE.md` in this directory
  for reconstruction from `teloxide/tba-parser@b28b23b9` plus the pinned
  first-party patches. This is a research snapshot; P0-07 in tba-schema is
  still open and no production-parser approval is implied.
- `ir-builder/` — builds the neutral IR (`tba-dom-ir/1`, no Teloxide type
  names), validates it semantically with diagnostic codes, compares it
  byte-for-byte against `expected-ir.json`, and spot-checks one real
  generation slice (`getMe`, `setMySettings`, `BotFullInfo.is_bot`).
- `legacy/custom_v2.json` — historical mirror snapshot (deleted from teloxide-core; pinned drift comparisons only).
- `expected-ir.json` — golden IR for the frozen 10.5 HTML
  (SHA-256 `2d8be93c…bcb1`, `docs/bot-api-10.5/source.json`).

## Run

```sh
gzip -dc docs/bot-api-10.5/api.html.gz > /tmp/api-10.5.html
cargo run --locked --manifest-path tools/bot-api-dom/ir-builder/Cargo.toml -- \
  check /tmp/api-10.5.html tools/bot-api-dom/expected-ir.json .
cargo test --locked --manifest-path tools/bot-api-dom/ir-builder/Cargo.toml
TBA_DOM_TEST_HTML=/tmp/api-10.5.html \
  cargo test --locked --manifest-path tools/bot-api-dom/ir-builder/Cargo.toml \
    --test full_document_heading -- --ignored
```

`check` builds the IR twice and requires byte-identical output, validates
references/duplicates/ranges/bool nodes, diffs against the golden file,
prints unsupported-form warnings, and (with a teloxide root argument)
runs the lowering spot-checks. Exit is non-zero on any `E_*` diagnostic.

Regenerate the golden only deliberately, then review the diff as a
contract change:

```sh
cargo run --locked --manifest-path tools/bot-api-dom/ir-builder/Cargo.toml -- \
  emit /tmp/api-10.5.html tools/bot-api-dom/expected-ir.json
```

## Bool representation (B012)

The provider merges a `True` type cell and a prose default into one
`Bool { default }`. The IR separates them: a `True` cell becomes
`{"kind":"bool","const":true}` (presence stays in `required`), a prose
default becomes `"default"`. The genuinely ambiguous combination is an
error (`E_BOOL_AMBIGUOUS`). Four trailing `…, defaults to X` clauses that
the provider's sentence patterns miss (`sendPoll.is_anonymous`,
`sendPoll.allows_multiple_answers`, `sendPoll.allows_revoting`,
`promoteChatMember.can_restrict_members`) are applied by one explicit
rule in the IR builder over provider-extracted descriptions; they are
enumerated in `COMPLETENESS.md`.

`REPLACEMENT-READINESS.md` records the full-coverage equivalence
evidence (DOM vs `custom_v2.json`: 196 pinned object entries and 69
pinned method entries; DOM vs `schema.ron`: 405 pinned entries), the
override tables a replacement generator still needs, and the ordered
cutover steps. `COMPLETENESS.md` is the measurement report for the lane
itself.

## Not in scope here

- The legacy `schema.ron` method-generation input and
  `test_rust_objects` (`custom_v2.json`) have already been replaced by
  this lane (see the intro above); their readers, inventoried in
  `COMPLETENESS.md`, survive only as historical snapshots.
- Full Rust lowering parity: only the three-fact slice above is checked.
- MSRV/toolchain changes, mass type edits, releases.
- #238 / #250 are not closed by this lane; see `COMPLETENESS.md`.
