# Provider provenance (teloxide copy)

`provider/` in this directory is a byte copy of
`research/dom-provider/provider/` at
[Mar2ianen/tba-schema](https://github.com/Mar2ianen/tba-schema)
`fix/dom-heading-whitespace@312ab8f85fb63c1f086d7b57d018033735b58dec`.

The canonical provenance record is `research/dom-provider/PROVENANCE.md`
in that commit: upstream base `teloxide/tba-parser@b28b23b9…` (archive
SHA-256 `e01c49a4…`), patches `tba-parser-projection` (`a8e42e98…`),
`tba-no-markdown` (`4feeba79…`), `tba-typed-permissive` (`ed4f504e…`),
heading-whitespace (`a999ed80…`), reconstruction via
`scripts/prepare_tba_parser_provider.sh`, final `Cargo.lock` SHA-256
`4e4164bc…`. Provider Git tree `c00fdc897a71f17b769b719e337acc9bbab6902e`
is identical in both repos. The predecessor snapshot was `be70b7b`.

Verified here (2026-12-10) against the teloxide frozen snapshot
(`docs/bot-api-10.5/api.html.gz`, unpacked SHA-256 `2d8be93c…bcb1`):
two runs of the provider binary produce byte-identical summary JSON
(SHA-256 `cee05859…`). What matched is exactly that: run-to-run
determinism of the provider over one pinned input. The same summary hash
also results from the pilot's Wayback snapshot (`f3539380…`, tba-schema
PR #2), whose HTML bytes differ — the projections coincide, the inputs
are still recorded separately and must not be conflated.

Toolchains observed: reconstruction `rustc 1.100.1` (+stable); this lane
also builds/runs on nightly `rustc 1.102.0`. The crate declares no
`rust-toolchain.toml` and no MSRV claim is made.

Later local `semantics.rs` variants (setMySettings word-sequence actions,
2026-12-06 staging copies) are **not** in this snapshot; see tba-schema
`PROVENANCE.md`. `field_rules`/`literal` are identical across variants.
