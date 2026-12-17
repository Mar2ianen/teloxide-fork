# URL and plain-text entities against pinned TDLib

This pre-release lane compares URL-leaf `find` against the independently
built TDLib `find_entities` oracle, for the common URL, email, mention,
hashtag, cashtag and bot-command contract. Both entity records and their
multiplicity are compared, including UTF-16 offsets and lengths. A bounded
seeded corpus varies wrapping punctuation, Unicode prefixes, separators,
the type of each of two tokens, and the ending punctuation. All addresses
are synthetic; only parsing is exercised.

Build `dump_find` from the exact candidate and `render-oracle` with
`fuzz/entity-proptest/tdlib-oracle/build.sh` and its pinned TDLib source;
an older renderer-only oracle is deliberately rejected.

```sh
python3 scripts/reference-campaign/url-entities.py \
  --candidate /path/to/dump_find --oracle /path/to/render-oracle \
  --cases 100000 --seed 156159 --out /path/to/new-results
```

The result includes SHA-256 of both executables and the complete corpus;
the first mismatch records both sides to replay. Use a different empty
output directory for each seed. The script checks row counts and ordering
and fails on an unknown kind rather than silently discarding it.

This gate is not a claim of exact parity for glued or truncated token
streams. Such intentional limits are documented separately in
`crates/teloxide-url/SPEC.md`; out-of-scope kinds (e.g. bank card or media
timestamp) are not generated or silently omitted from the comparison.
Typed Telegram routes are checked separately via the Rust test against
the documented grammar, not this TDLib oracle.
