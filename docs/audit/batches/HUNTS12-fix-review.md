# HUNTS12 fix review — commit `edd60943` (serde hunt S01/S02)

Independent adversarial review of `edd60943fb0a64ae0b8d7f271b08249d5a0b7054`
("fix(core): hunt S01/S02 — duplicate-key rejection in MessageApiKwargs +
manual InputPollOption visitor") at HEAD `edd60943` in worktree
`teloxide-audit-wt`, against `docs/audit/batches/HUNT-renderer-serde.md`
§S01/S02. Diff scope verified with `git show edd60943`: only
`crates/teloxide-core/src/types/{input_poll_option,message}.rs`, the
HUNTR review file, and two rows in `docs/audit/defects.md`. No source
file was left modified by this review (probe/mutant restores verified by
sha256 below; unrelated parallel-session edits elsewhere in the shared
tree were not touched).

## Verdict

**accept-with-notes** — both fixes are correct. S01 standalone
`MessageApiKwargs` now rejects duplicate decoded keys top-level, nested,
in arrays, and `\uXXXX`-decoded, with the exact
`duplicate decoded JSON object key` error; the flattened
`Message`/`MessageCommon` paths are unbroken. The S01 seen-check mutant
is killed by the shipped pin. S02's manual visitor rejects duplicate
`text` (`duplicate_field`), duplicate/conflicting formatting keys in
either order, and propagates malformed-entity errors instead of
degrading to `formatting = None`; media rejection and unknown-key
ignoring are preserved, and valid payloads round-trip byte-identically.
Notes are non-blocking: the shipped S01 pin repeats one payload instead
of pinning the `\uXXXX` case (probed here, passes), S02's null-first
ordering forgives a duplicate formatting key (null ≡ absent), standalone
S01 still discards duplicates inside discarded known-field subtrees,
and binary dispatch in flattened contexts remains the pre-existing
B1-D08 surface.

## Findings

### S01 — `MessageApiKwargs` duplicate rejection: correct

- Site: `message.rs:945-964` — a `HashSet` seen-set over decoded `String`
  keys inserted before the known-field branch, plus values captured via
  `UniqueJsonValue`/`UniqueBinaryJsonValue` selected by
  `deserializer.is_human_readable()` captured at `message.rs:974`.
  Both wrapper types expose `.0: Value` (`unique_json_value.rs:14,123`),
  so both arms type-check identically (the binary arm compiles by types;
  `teloxide-core` has no binary-format dev-dependency for a runtime
  probe, and the dispatch mirrors `rich_message.rs:19-23`).
- Probe (all error sentences contain `duplicate decoded JSON object key`):
  top-level `{"x_ext":1,"x_ext":2}`; nested `{"x_ext":{"a":1,"a":2}}`;
  in-array `{"x_ext":[{"a":1,"a":2}]}`; decoded
  `{"x_ext":1,"\u0078_ext":2}`, `{"x_ext":{"a":1,"\u0061":2}}` and the
  array variant — all rejected. Decoded-key equality falls out of
  `String` keys (`serde_json` unescapes before the seen-set insert; the
  nested check is `UniqueJsonValue`'s decoded `contains_key`).
- Flattened path intact (probe): a valid text `Message` carrying
  `"x_ext":42` deserializes with `api_kwargs.get("x_ext") = 42` through
  both `Message` and direct `MessageCommon`; duplicate `"x_ext"` and
  nested-duplicate `"x_ext"` payloads error at the boundary. This is
  expected by construction: `MessageKind` (`message.rs:296`) and
  `MediaKind` (`message.rs:1399`) pre-check the whole buffered object
  with `UniqueJsonValue` before the flattened map is consumed, so the
  new seen-set is a second, standalone-only line of defence. The full
  existing message test set passes (480 types tests, below).
- Known-field duplicates standalone: `{"message_id":1,"message_id":2}`
  and `{"date":1,"date":2}` are now rejected by the seen-set. This
  corresponds to the contract: known fields are discarded, not retained,
  but a duplicate decoded key is a malformed object regardless of
  ownership, and every `UniqueJsonValue` path (including the flattened
  boundary above) already rejects it — standalone now matches flattened
  behaviour. It is a tightening for any caller feeding duplicate known
  keys to the standalone entry point; no legitimate payload is affected.
- Note (scope, non-blocking): duplicates *inside* a discarded known
  subtree are still silently consumed — probed
  `{"message_id":{"a":1,"a":2},"x_ext":1}` → Ok with `x_ext` retained.
  The hunt's expected behaviour was rejection for retained keys and
  nested values inside retained `Value`s, which is met; nothing is
  retained from the known subtree, so no retained data is collapsed.
  Through `Message` the same payload is stricter (boundary pre-check).
- Note (binary, pre-existing): standalone binary input dispatches
  correctly (`is_human_readable()` on the real deserializer), but in
  flattened contexts the visitor receives serde's `FlatMapDeserializer`,
  which never overrides `is_human_readable` (default `true`), so the
  flattened binary path takes the `UniqueJsonValue` arm. That is the
  already-filed open B1-D08 surface (hunt §S03), unchanged by this
  commit and not a regression.
- Note (pin, non-blocking): the shipped pin's payload array
  (`message.rs:3834`) lists `{"x_ext":1,"x_ext":2}` twice; the intended
  `\uXXXX`-decoded case is not pinned in-tree. The behaviour is correct
  (probed above) — suggest swapping the duplicated entry for
  `{"x_ext":1,"\u0078_ext":2}` in a follow-up.

### S02 — `InputPollOption` manual visitor: correct

- Site: `input_poll_option.rs:48-103`, mirroring the `KeyboardButton`
  pattern (`keyboard_button.rs:48-50`: "A flattened Option would discard
  malformed requests"). The visitor covers every wire key: `text`,
  both `InputPollOptionFormatting` variants (`text_parse_mode` /
  `text_entities`, `rename_all = "snake_case"` at
  `input_poll_option.rs:111-122`), `media`, and unknown keys.
- Duplicate `text` → `duplicate field \`text\`` (`:57-58`). Duplicate
  `text_entities`, duplicate `text_parse_mode`, and both-keys-present in
  either order → `text_parse_mode and text_entities are mutually
  exclusive and may not be repeated` (probed all four combinations;
  empty `[]` entities count as present). Missing `text` →
  `missing field \`text\``.
- Malformed entities propagate, never degrade to `None` (probed):
  duplicate `"offset"` inside an entity → ``duplicate field `offset` ``;
  missing `"length"` → ``missing field `length` ``; string `"offset"` →
  invalid-type error; bogus `"text_parse_mode":"BogusMode"` → unknown
  variant error. All are `Err`, where the old flattened `Option`
  returned `Ok` with `formatting = None`.
- Media rejection preserved verbatim (`:87-92`,
  `deserializing InputPollOption media is not supported`), probed for
  both `"media":{}` and `"media":null`; the two pre-existing media
  tests pass. Unknown keys (including duplicated unknown keys) are
  ignored via `IgnoredAny`, as before.
- Null semantics (probed): `text_parse_mode: null` alone and
  `text_entities: null` alone → Ok, `formatting = None` (null ≡ absent,
  and serialization never emits these keys null). The guard tests
  `formatting.is_some()` before reading the value, so ordering is
  asymmetric: valid-then-null (same key or cross-key) → mutual-exclusion
  error, while null-then-valid → Ok with the valid value kept. Semantically
  reasonable — a leading null carries no formatting information, so
  nothing is silently lost — but strictly a duplicate *key* with a null
  first occurrence is forgiven. Non-blocking; if strict duplicate-key
  rejection regardless of null is wanted, track a separate
  seen-formatting-key flag in a follow-up.
- Nothing lost for valid payloads (probed round-trips, byte-identical
  re-serialization): no formatting, `text_parse_mode`, empty
  `text_entities: []`, and a bold entity. Existing `serialize_*` pins
  pass unchanged.

### Bookkeeping notes

- `docs/audit/defects.md` records HUNT-S01 as severity "medium"; the
  hunt rates it low-medium. Cosmetic, no code impact.
- The commit message contains literal `\n` escape sequences instead of
  line breaks. Cosmetic only.

## Test runs

All runs in `/home/chechulin/Projects/teloxide-audit-wt` with
`TMPDIR=$PWD/target/tmp`.

| Command | Result |
|---|---|
| `git show edd60943` | diff inspected; scope as in Verdict |
| `cargo test -p teloxide-core --lib types` (baseline, at HEAD) | PASS — 480 passed, 0 failed, 1 ignored |
| Temporary probe test `audit_probe_hunts12` injected into `input_poll_option.rs` tests via `target/tmp/inject_hunts12_probe.py` (read-before-write: backup + sha256 in `target/tmp/`), covering all S01/S02 cases in Findings with hard asserts + `eprintln!` records | PASS — 1 passed; every probed outcome as reported above |
| Probe restore (`inject_hunts12_probe.py restore`) | sha256 `3601c8e4…f7f` identical before/after; `git diff --exit-code` clean on `input_poll_option.rs` |
| S01 mutant via `target/tmp/mutant_hunts12_s01.py`: seen-check replaced by `let _ = seen.insert(...)`, then `cargo test -p teloxide-core --lib types::message::tests::message_api_kwargs_direct_deserialize_rejects_duplicates` | FAIL as required — panicked at `message.rs:3835` (`{"x_ext":1,"x_ext":2}` deserialized Ok, `field_count: 1`); mutant killed by the shipped pin |
| Mutant restore (`mutant_hunts12_s01.py restore`) | sha256 `13315d43…f13f3` identical before/after; `git diff --exit-code` clean on `message.rs` and `input_poll_option.rs` |
| `cargo test -p teloxide-core --lib types` (after restores) | PASS — 480 passed, 0 failed, 1 ignored |
| `cargo test -p teloxide-core --lib types::input_poll_option` | PASS — 6 passed (incl. both media tests and `serialize_*`) |
| `cargo clippy -p teloxide-core --all-targets -- -D warnings` | PASS — clean, no warnings |

No Lean evidence was produced by this review (review-only task; the
formal gate for merge remains the maintainer's per repo `AGENTS.md`).

**Final: accept-with-notes.**
