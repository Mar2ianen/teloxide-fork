# Architecture audit: integration ledger

[Русская версия](README.ru.md)

The [original workspace audit (#778)](https://github.com/Mar2ianen/teloxide-fork/pull/778)
compared the workspace against `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`.
This ledger reconciles selected findings with `next@73c261a9` for 0.21.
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

## Follow-up, not implied by the merged slices

- [#778](https://github.com/Mar2ianen/teloxide-fork/pull/778) and
  [#792](https://github.com/Mar2ianen/teloxide-fork/pull/792): compare each remaining
  invariant against current code; do not merge the original sweeps wholesale.
- [#91](https://github.com/Mar2ianen/teloxide-fork/pull/91) and
  [#312](https://github.com/Mar2ianen/teloxide-fork/pull/312): keep nested inline
  Rich decoding separate from already integrated standalone Rich handling.
  The concrete Article JSON check in #859 does not fix generic tagged
  `Deserialize`; preserve JSON, RON, and CBOR compatibility.
- [#653](https://github.com/Mar2ianen/teloxide-fork/pull/653) and
  [#734](https://github.com/Mar2ianen/teloxide-fork/pull/734): ordinary reply-chain
  coverage, including the three-message Workerd fixture in #859, is not
  evidence for a portable native/WASM recursion limit.
- [#627](https://github.com/Mar2ianen/teloxide-fork/pull/627): keep executable
  differential evidence distinct from a proof linked to the Rust implementation.

Use the [0.21 API decisions](../releases/0.21-api-decisions.md) for compatibility
policy and the [evidence guide](../development/testing.md) for acceptance
criteria. No release sign-off is implied by this ledger.
