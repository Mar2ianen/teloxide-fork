# Unicode test data sources

This fixture is pinned to Unicode UCD 17.0.0 and Unicode Emoji 17.0. It does
not implement UAX #9, #15, #24, #29 or #51; their official test vectors are
used only as diverse scalar sequences for UTF-8/UTF-16 boundary mapping.

`sources.toml` records immutable versioned URLs and SHA-256 hashes for:

- `Scripts.txt` and `ScriptExtensions.txt` (script-aware scalar generation);
- `UnicodeData.txt` (general-category and range representatives);
- `GraphemeBreakTest.txt`, `NormalizationTest.txt` and
  `BidiCharacterTest.txt` (sequence fixtures);
- `emoji-test.txt` (qualified and unqualified emoji sequences); and
- the Unicode license text.

The downloaded source files are intentionally not committed. Regenerate the
checked-in compact fixture and fixed semantic cases with:

```sh
python3 scripts/generate_utf16_unicode_cases.py
python3 scripts/generate_utf16_unicode_cases.py --check
```

The generator downloads only the exact URLs in `sources.toml`, verifies every
SHA-256 before parsing, and stores downloads under `target/`. CI consumes the
committed generated fixture and does not access the network. The compact UCD
corpus is `crates/teloxide-core/tests/data/utf16_unicode_17_0_0.tsv`; handpicked
semantic regression cases are kept separately in
`crates/teloxide-core/tests/data/utf16_semantic_seeds.json`, outside fuzz
coverage minimization. `LICENSE.txt` contains the Unicode License V3 associated
with these source and derived data.
