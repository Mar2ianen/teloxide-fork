# Architecture audit: integration ledger

[Русская версия](README.ru.md)

The [original workspace audit (#778)](https://github.com/Mar2ianen/teloxide-fork/pull/778)
compared the workspace against `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`.
This ledger reconciles selected findings with `next@a8d6172d` for 0.21.
The original inventory describes its own snapshot; it is not the current
release checklist. The entries below cover verified slices, not entire PRs.

## In next

| Area | Integrated slice | Evidence |
| --- | --- | --- |
| Polling and dispatch | Polling owns the watermark and stop-token generations; dispatcher recovery retains buffered updates across worker termination. | [Polling](https://github.com/Mar2ianen/teloxide-fork/commit/384b0d8b), [dispatcher](https://github.com/Mar2ianen/teloxide-fork/commit/d24920bf) |
| Outbound scheduler | Regression coverage preserves in-flight debits when limits are rebuilt. | [Regression](https://github.com/Mar2ianen/teloxide-fork/commit/497cc585) |
| Storage V2 | SQLite, PostgreSQL and Turso fencing preserve monotonic tokens across rollback. The upstream Turso upgrade retains the 0.8.4 fixture. | [SQLite/PostgreSQL #848](https://github.com/Mar2ianen/teloxide-fork/pull/848), [Turso #849](https://github.com/Mar2ianen/teloxide-fork/pull/849), [upgrade #850](https://github.com/Mar2ianen/teloxide-fork/pull/850) |
| Legacy dialogue | PostgreSQL and Redis distinguish decoding failures from other reads. This is classification, not a new conditional recovery mechanism. | [Classification](https://github.com/Mar2ianen/teloxide-fork/commit/a2e3bc7f) |
| Formal | Lean proves refinement of the extracted Scope byte predicate. The executable oracle checks both constructors and compares ScopedKey admission against an independent Lean model, without proving refinement. | [Oracle](../../verification/storage/README.md) · [#874](https://github.com/Mar2ianen/teloxide-fork/pull/874), [#881](https://github.com/Mar2ianen/teloxide-fork/pull/881) |
| Multipart uploads | File-open failures return local I/O errors before dispatch; errors after streaming starts are unchanged. | [#858](https://github.com/Mar2ianen/teloxide-fork/pull/858) |
| OAuth rotation | A storage error while revoking superseded access stops minting the replacement pair. | [#857](https://github.com/Mar2ianen/teloxide-fork/pull/857) |
| Unknown message entities | Archives preserve the tag, extension fields, and UTF-16 range; typed JSON and multipart requests reject unrecognized entities before transport. | [#860](https://github.com/Mar2ianen/teloxide-fork/pull/860) |
| Legacy dialogue recovery | Initializing a missing PostgreSQL or Redis record preserves a value written concurrently. Existing undecodable records are not overwritten. | [#861](https://github.com/Mar2ianen/teloxide-fork/pull/861) |
| OAuth rotation | Known consumed token references are retired from the family index; token records used for replay detection are retained. | [#862](https://github.com/Mar2ianen/teloxide-fork/pull/862) |
| Inline Rich content | Tagged results can read HTML/Markdown, six referenced media forms, scalar blocks, quotes, captioned galleries, lists, tables, reference-only media, typed buttons and numeric text. | [#867](https://github.com/Mar2ianen/teloxide-fork/pull/867), [#868](https://github.com/Mar2ianen/teloxide-fork/pull/868), [#869](https://github.com/Mar2ianen/teloxide-fork/pull/869), [#870](https://github.com/Mar2ianen/teloxide-fork/pull/870), [#871](https://github.com/Mar2ianen/teloxide-fork/pull/871), [#875–#880](https://github.com/Mar2ianen/teloxide-fork/compare/4f47ba0c...f9750fd6) |
| Message lifecycle | An ordinary reply-to-pin chain is checked on native and Workerd; mentioned-user traversal processes replies iteratively. | [#866](https://github.com/Mar2ianen/teloxide-fork/pull/866), [#868](https://github.com/Mar2ianen/teloxide-fork/pull/868) |
| Ephemeral text edits | JSON-only text edits reject local uploads before HTTP. File IDs, URLs and direct multipart media edits are unchanged. | [#872](https://github.com/Mar2ianen/teloxide-fork/pull/872) |
| Poll option formatting | Tagged formatting keys are decoded explicitly; malformed values cannot be silently discarded. Valid JSON, RON and CBOR and existing egress are unchanged. | [#873](https://github.com/Mar2ianen/teloxide-fork/pull/873) |
| Dispatcher | Branch subscriptions are checked against runtime reachability. Verbose traces omit known credential-bearing request bodies. | [#882](https://github.com/Mar2ianen/teloxide-fork/pull/882), [#883](https://github.com/Mar2ianen/teloxide-fork/pull/883) |

## Remaining scope

- [#778](https://github.com/Telorite/telorite/pull/778) and
  [#792](https://github.com/Telorite/telorite/pull/792) are source audits,
  not atomic release patches. In addition to the slices listed above:
  - B7R-04/05/06 (PostgreSQL schema startup, SQLite recovery and Turso read
    classification) have [landed](https://github.com/Telorite/telorite/commit/fe21519b).
    [#891](https://github.com/Telorite/telorite/pull/891) aligned capability
    reports across built-in Storage V2 traits. Redis V2 reply handling (B7-D08)
    landed in [#894](https://github.com/Telorite/telorite/pull/894) at
    `next@8a320888`. The Redis implementation is identical to
    [#893](https://github.com/Telorite/telorite/pull/893), which closed without
    merging. Legacy dialogue fixes are separate.
    Rejecting unrepresentable lease TTLs [is intentional](https://github.com/Telorite/telorite/commit/71e87edd);
    do not replace that contract with the draft's saturation.
  - [#895](https://github.com/Telorite/telorite/pull/895) merged at `c496709c`.
    It clears retired scheduler reservation owners after either limit rebuild
    while preserving debits and refunds. The same batch adds iterative cloning
    over typed Message children, a private route classifier and ordinary
    Workerd fixtures. It does not impose a depth limit, change public types
    or complete BC-021-24.
  - Poll-description defaults and Markdown code escaping
    [landed](https://github.com/Telorite/telorite/commit/991275bc).
    The default dispatcher log already [omits update bodies](https://github.com/Telorite/telorite/commit/8c171014),
    and invalid dialogue configuration already [logs and skips](https://github.com/Telorite/telorite/commit/dad48f1f).
  - Do not bulk-import new moderation outcomes, first-wins multipart dedup
    or command-name rejection. They would change public results or accepted
    inputs, including the existing [command alias fixture](../../crates/teloxide/tests/bot_commands_alias.rs)
    and the [shared attachment identity contract](../../crates/teloxide-core/src/serde_multipart/integration_tests.rs).
    A fixed response-body cap, stricter UTF-8, forced dispatcher shutdown
    and a fallback for panicking custom backoff callbacks also need separate
    decisions. CI rollout for extra trigger events or RustSec audit is separate
    from the existing [Lean theorem inventory](https://github.com/Telorite/telorite/commit/619ba232).
- [#312](https://github.com/Telorite/telorite/pull/312) was closed as
  superseded without merging; its original branch remains at `44d0358c`.
  Its only distinct change beyond an earlier revision of #91 was a
  RON-specific follow-up already covered on
  `next`: shared identifier/string keys, standalone struct round trips,
  nested Article with either tag order, and duplicate-field rejection
  ([wire contracts](https://github.com/Telorite/telorite/commit/599ef100),
  [shared key visitor](https://github.com/Telorite/telorite/commit/a9cc6412),
  [duplicate coverage](https://github.com/Telorite/telorite/commit/8e50e2e1)).
  This does not mean the inherited generic dispatcher was integrated.
- [#91](https://github.com/Telorite/telorite/pull/91) remains separate:
  validate the generic typed dispatcher across formats, key orders and JSON
  `arbitrary_precision` before changing the decoder. [#891](https://github.com/Telorite/telorite/pull/891)
  preserves Venue shape with provider metadata and exercises the Article
  path; [#892](https://github.com/Telorite/telorite/pull/892) preserves the
  all-delegate evidence in a separate draft. The default matrix passes;
  local `arbitrary_precision` fails on an ordinary outer Location payload
  at its floating-point fields. The nightly CI fix in #894 is not a decoder
  fix and does not include that matrix.
- [#653](https://github.com/Telorite/telorite/pull/653) (`806abbeb`):
  closed without merging; the original branch is preserved. The fixed-cap
  proposal is excluded from 0.21, not shipped.
- [#734](https://github.com/Telorite/telorite/pull/734) (`b8be3aa2`):
  existing conversion stack growth
  ([b85f92ae](https://github.com/Telorite/telorite/commit/b85f92ae))
  and ordinary native/Workerd fixtures cover part of the intent. The draft's
  per-descent growth for generic JSON visitors is distinct and not integrated;
  it can be evaluated separately. Its stack-specific tests are out of release
  scope. #734 remains open for its distinct generic visitor work.
  Generic Serde and recursive Drop retain existing behavior. No common bound
  or unlimited nesting is claimed.
- [#627](https://github.com/Mar2ianen/teloxide-fork/pull/627):
  closed without merging. #874 does not prove refinement of the string wrapper
  or ScopedKey. #881
  compares ScopedKey admission with an independent Lean oracle; it is not an
  extracted refinement proof.
- [#818](https://github.com/Mar2ianen/teloxide-fork/pull/818) is intended for the
  0.21.1 line, outside the 0.21 audit.

Use the [0.21 API decisions](../releases/0.21-api-decisions.md) for compatibility
policy and the [evidence guide](../development/testing.md) for acceptance
criteria. No release sign-off is implied by this ledger.
