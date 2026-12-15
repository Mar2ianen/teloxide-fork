# Provider provenance (teloxide copy)

`provider/` in this directory is a byte copy of
`research/dom-provider/provider/` at
[Mar2ianen/tba-schema](https://github.com/Mar2ianen/tba-schema)
`feat/codegen-strict-ir-envelope@03477de92df1297c9a25dac544feccc6d50682b6`
(synced 2026-12-15; `src/` plus `Cargo.toml`/`Cargo.lock` and the
`bool_const_default`/`split_text_nodes` tests). The provider type now
separates bool const from default (`Type::Bool { const_value, default }`);
the previous sync point was `feat/cpp-provider@a1e776c`.

Previous snapshot: `fix/dom-heading-whitespace@09f643c1b655b458aa41efe49843263a2f2e7d22`
(provider Git tree `c5f6fe667b46aa4c1598a609ccbbf1e225d17274`),
whose canonical provenance record is `research/dom-provider/PROVENANCE.md`
in that commit: upstream base `teloxide/tba-parser@b28b23b9…` (archive
SHA-256 `e01c49a4…`), patches `tba-parser-projection` (`a8e42e98…`),
`tba-no-markdown` (`4feeba79…`), `tba-typed-permissive` (`ed4f504e…`),
heading-whitespace (`a999ed80…`), split-text-nodes (`2c4ca578…`), doc-links (`f6689272…`),
description-md (`d5940766…`),
reconstruction via `scripts/prepare_tba_parser_provider.sh`, final
`Cargo.lock` SHA-256 `4e4164bc…`.
Predecessors: `f31b8eab` (tree `4ff3c584…`), `312ab8f8` (tree `c00fdc89…`),
`be70b7b`.

Verified here (2026-12-10, previous snapshot) against the teloxide frozen
snapshot (`docs/bot-api-10.5/api.html.gz`, unpacked SHA-256
`2d8be93c…bcb1`): two runs of the provider binary produce byte-identical
summary JSON (SHA-256 `cee05859…`) — run-to-run determinism of the
provider over one pinned input. The same summary hash also results from
the pilot's Wayback snapshot (`f3539380…`, tba-schema PR #2), whose HTML
bytes differ — the projections coincide, the inputs are still recorded
separately and must not be conflated.

Verified here (2026-12-15, synced snapshot) against the same frozen
snapshot: `ir-builder check` builds the IR twice byte-identically and
passes validation and lowering spot-checks; the regenerated golden
(`expected-ir.json`, copied byte-identically to
`crates/teloxide-core/src/codegen/bot_api_ir.json`) has SHA-256
`30d052307b46c0056b4ceaa55d59c473d6a2d8ec21b0d5e1d747d05e5e339609`.
Semantic delta vs the `fix/dom-heading-whitespace` golden: string
`const` discriminators now carried as `const` instead of `default`
(184 fields, values unchanged), integer/string bounds and `one_of`
sets extracted in places the old provider missed, `RichText` union
gains its `String` and `Array<RichText>` elements, and
`MultipartReference` rules move with the synced `field_rules`.
Delta vs the intermediate `a1e776c` sync (golden `8489505c…`): bool
nodes are consumed from the provider's separate const/default slots
(no prose re-parsing in ir-builder), which removes two incorrect
unconditional defaults the old prose-substring rule produced —
`sendPoll.allows_revoting` and
`promoteChatMember.can_restrict_members` are *conditional* defaults
(provider diagnostic `unresolved-conditional`), so they now carry
no structured default. All other 597 bool nodes are unchanged.
All 26 teloxide-core codegen tests pass on the regenerated IR with
no generated-file churn, so the public Rust API is unchanged by the
source switch.

Toolchains observed: reconstruction `rustc 1.100.1` (+stable); this lane
also builds/runs on nightly `rustc 1.102.0`. The crate declares no
`rust-toolchain.toml` and no MSRV claim is made. The 2026-12-15 sync
was verified with rustc 1.85.1 (tba-schema pin) and the workspace
nightly-2026-04-01 for teloxide-core tests.
