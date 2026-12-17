# Architecture audit: integration ledger

[Русская версия](README.ru.md)

The [original workspace audit (#778)](https://github.com/Mar2ianen/teloxide-fork/pull/778)
compared the workspace against `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`.
This ledger reconciles selected findings with `next@59f71c2d` for 0.21.
The original inventory describes its own snapshot; it is not the current
release checklist. The entries below cover verified slices, not entire PRs.

## In next

| Area | Integrated slice | Evidence |
| --- | --- | --- |
| Polling and dispatch | Polling owns the watermark and stop-token generations; dispatcher recovery retains buffered updates across worker termination. | [Polling](https://github.com/Mar2ianen/teloxide-fork/commit/384b0d8b), [dispatcher](https://github.com/Mar2ianen/teloxide-fork/commit/d24920bf) |
| Outbound scheduler | Regression coverage preserves in-flight debits when limits are rebuilt. | [Regression](https://github.com/Mar2ianen/teloxide-fork/commit/497cc585) |
| Storage V2 | SQLite, PostgreSQL and Turso fencing preserve monotonic tokens across rollback. The upstream Turso upgrade retains the 0.8.4 fixture. | [SQLite/PostgreSQL #848](https://github.com/Mar2ianen/teloxide-fork/pull/848), [Turso #849](https://github.com/Mar2ianen/teloxide-fork/pull/849), [upgrade #850](https://github.com/Mar2ianen/teloxide-fork/pull/850) |
| Legacy dialogue | PostgreSQL and Redis distinguish decoding failures from other reads. This is classification, not a new conditional recovery mechanism. | [Classification](https://github.com/Mar2ianen/teloxide-fork/commit/a2e3bc7f) |
| Formal | The independent Lean oracle checks Rust `Scope::new` over the documented test domain. The standalone extraction entry point shares the production predicate; neither is a refinement proof or a `ScopedKey` oracle. | [Oracle boundary](../../verification/storage/README.md) · [#859](https://github.com/Mar2ianen/teloxide-fork/pull/859) |
| Multipart uploads | File-open failures return local I/O errors before dispatch; errors after streaming starts are unchanged. | [#858](https://github.com/Mar2ianen/teloxide-fork/pull/858) |
| OAuth rotation | A storage error while revoking superseded access stops minting the replacement pair. | [#857](https://github.com/Mar2ianen/teloxide-fork/pull/857) |
| Unknown message entities | Archives preserve the tag, extension fields, and UTF-16 range; typed JSON and multipart requests reject unrecognized entities before transport. | [#860](https://github.com/Mar2ianen/teloxide-fork/pull/860) |
| Legacy dialogue recovery | Initializing a missing PostgreSQL or Redis record preserves a value written concurrently. Existing undecodable records are not overwritten. | [#861](https://github.com/Mar2ianen/teloxide-fork/pull/861) |
| OAuth rotation | Known consumed token references are retired from the family index; token records used for replay detection are retained. | [#862](https://github.com/Mar2ianen/teloxide-fork/pull/862) |
| Inline Rich content | Tagged results can read HTML/Markdown, six referenced media forms, selected scalar blocks and quotes with basic text styles. | [#867](https://github.com/Mar2ianen/teloxide-fork/pull/867), [#868](https://github.com/Mar2ianen/teloxide-fork/pull/868), [#869](https://github.com/Mar2ianen/teloxide-fork/pull/869), [#870](https://github.com/Mar2ianen/teloxide-fork/pull/870), [#871](https://github.com/Mar2ianen/teloxide-fork/pull/871) |
| Message lifecycle | An ordinary reply-to-pin chain is checked on native and Workerd; mentioned-user traversal processes replies iteratively. | [#866](https://github.com/Mar2ianen/teloxide-fork/pull/866), [#868](https://github.com/Mar2ianen/teloxide-fork/pull/868) |
| Ephemeral text edits | JSON-only text edits reject local uploads before HTTP. File IDs, URLs and direct multipart media edits are unchanged. | [#872](https://github.com/Mar2ianen/teloxide-fork/pull/872) |
| Poll option formatting | Tagged formatting keys are decoded explicitly; malformed values cannot be silently discarded. Valid JSON, RON and CBOR and existing egress are unchanged. | [#873](https://github.com/Mar2ianen/teloxide-fork/pull/873) |

## Remaining scope

- [#778](https://github.com/Mar2ianen/teloxide-fork/pull/778) and
  [#792](https://github.com/Mar2ianen/teloxide-fork/pull/792): transfer any
  still-needed compatible fixes individually. Public moderation outcome
  changes need a separate decision.
- [#91](https://github.com/Mar2ianen/teloxide-fork/pull/91) and
  [#312](https://github.com/Mar2ianen/teloxide-fork/pull/312): coordinate-bearing
  blocks and unsupported tagged shapes remain outside the supported Rich subset
  above. Existing outgoing serialization is separate from this residual.
- [#653](https://github.com/Mar2ianen/teloxide-fork/pull/653) and
  [#734](https://github.com/Mar2ianen/teloxide-fork/pull/734): the native and Workerd
  fixtures do not establish a shared limit covering decode, clone, serialization
  and destruction of all recursive message variants.
- [#627](https://github.com/Mar2ianen/teloxide-fork/pull/627) and
  [#865](https://github.com/Mar2ianen/teloxide-fork/pull/865): keep the landed
  executable oracle distinct from a refinement proof. #865 targets the
  production byte predicate only, not the string wrapper or ScopedKey.
- [#818](https://github.com/Mar2ianen/teloxide-fork/pull/818) is intended for the
  0.21.1 line, outside the 0.21 audit.

Use the [0.21 API decisions](../releases/0.21-api-decisions.md) for compatibility
policy and the [evidence guide](../development/testing.md) for acceptance
criteria. No release sign-off is implied by this ledger.
