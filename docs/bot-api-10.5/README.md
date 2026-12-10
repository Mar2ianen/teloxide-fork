# Bot API 10.5 audit — November 22, 2026

This audit covers the **10.4 → 10.5 delta** in Telegram's official Bot API.
It checks the API model and method changes against a frozen official HTML
snapshot; it does not certify live Telegram behavior or re-audit inherited API
coverage.

## Reproducible sources

- [`api.html.gz`](api.html.gz) is the official Bot API page retrieved on
  November 23, 2026. Its SHA-256 is recorded in [`source.json`](source.json).
- [`changelog.txt`](changelog.txt) records the 10.5 changelog summary; the
  [official changelog](https://core.telegram.org/bots/api-changelog#november-22-2026)
  is the source.
- Run `python3 docs/bot-api-10.5/audit.py` from the repository root. The script
  verifies the frozen source hash and compares changed/new object fields,
  requiredness, wire types, `setMySettings` parameters, and `getMe`'s return type
  with the legacy mirror snapshot (`tools/bot-api-dom/legacy/custom_v2.json`). The Rust schema/codegen checks validate generated
  payload and requester surfaces separately.

## Object-field drift guard

The required CI audit also compares the 387 official object field tables to
the legacy mirror snapshot, before Teloxide's Rust shape adjustments. It checks field
presence, requiredness and documented wire types. It uses the audit's existing
HTML reader; RON and the Rust generator are unchanged.

`legacy-object-field-debt.json` records the exact inherited discrepancies at the
listed immutable commit, bound to the HTML SHA-256. Entries are debt, not
exceptions asserting compatibility. New discrepancies fail CI; delete resolved
entries as fixes land. For example, the official table has optional
`ChecklistTask.completed_by_chat: Chat`, missing from the legacy mirror. The
strict audit (`--strict-object-coverage`) still fails until all recorded
discrepancies are reconciled.

The comparison is one-way: it walks the official tables, so fields present
only in the mirror are not reported. An entirely absent object is one shape
debt entry, not a separate entry for each of its fields.

Union listings and prose constraints are outside this comparison. A documented
field in a concrete object table, including a discriminator such as `type`, is
checked at the wire mirror; the separate Rust validator owns its explicitly
configured enum/flattening mappings. The audit does not prove that the mirror's
representation of literals, conditional constraints or transformations is
faithful. This is a migration guard, not a cutover to the new DOM generator.

Run the negative controls with:

```sh
python3 -B -m unittest discover -s docs/bot-api-10.5 -p 'test_*.py'
```

## Coverage checklist

| Official change | Implementation |
|---|---|
| Bot settings | Generated `set_my_settings` payload and `Requester` method with all 15 optional parameters; callback query mode is a typed enum. |
| Request adaptors | Forwarded through `Bot`, cache, parse-mode, trace, erased, throttle-compat and outbound requesters; global scheduler classification. |
| Bot identity | `get_me` returns `BotFullInfo`, including active usernames, inline placeholder/location and topic-sidebar state. `Me` remains a compatibility alias. |
| User model | Moved bot-configuration fields from `User` to `BotFullInfo`, matching the 10.5 split. |
| Invited users | Added optional `WriteAccessAllowed::inviter` for owner invitations. |
| Expandable quotes | Replaced quote `text` with rich `blocks` in incoming and input quote models; nested input blocks use existing recursive request validation. |

The Bot API 10.5 facade/core candidate is tagged as `v0.21.0-rc.2` and
`core-v0.17.0-rc.2`; its GitHub prerelease is separate from crates.io
availability. A core-only `0.17.0-rc.3` candidate adds checked UTF-16 entity
offset mapping. This audit verifies the frozen API contract snapshot, not live
Telegram behavior or complete coverage of the inherited API surface.
