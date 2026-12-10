# Semantic mutation catalog (#377)

Reviewable, test-only mutation operators for historical defect classes.
This catalog starts with two already-caught error classes; it is not a
CI gate and defines no aggregate mutation-score target.

## Rules

- A mutant counts as **caught** only when the unmodified baseline passes
  and the mutant fails a specific semantic assertion (an unrelated
  failure is not detection).
- Categories are reported separately, never merged into one score:
  `caught`, `survived`, `compile-rejected`, `equivalent`, `timeout`,
  `not run`. Compile-rejected mutants are not evidence of test strength.
- Mutations are applied locally from the snippets below, exercised,
  and reverted. Production code is never committed in mutated form.
- Background (not scored here): historical run 48397480869
  (entity-ranges scope) generated 51 mutants — 19 caught, 32 unviable
  (compile-rejected), 0 missed, 0 timed out, baseline green. That set
  says little about semantic oracles; this catalog exists to pin
  *semantic* mutants instead.

## MUT-001: erased forwarding swaps same-typed chat fields

- **Class**: wrong field identity in generated adaptor forwarding
  (historical: wrong `chat_id` on an erased request, #507/#381).
- **Path**: `crates/teloxide-core/src/adaptors/erased.rs`,
  `ErasedRequester::forward_message`.
- **Mutation** (compilable: both fields are `Recipient`):

  ```diff
  -Requester::forward_message(self, chat_id, from_chat_id, message_id).erase()
  +Requester::forward_message(self, from_chat_id, chat_id, message_id).erase()
  ```

- **Oracle**: `erased_forward_message_preserves_distinct_chat_ids` in
  `crates/teloxide-core/tests/adaptor_forwarding_equivalence.rs`
  (direct vs erased wire bodies against independent expected JSON with
  distinct ids 7/9).
- **History**: the mutant **survived** the pre-existing equivalence
  suite (4 tests green — no `forward_message` coverage). After adding
  the oracle above it is **caught**: assertion fails with
  `{"chat_id": 9, "from_chat_id": 7, ...}` vs expected
  `{"chat_id": 7, "from_chat_id": 9, ...}`.
- **Reproduce**:
  `cargo test -p teloxide-core --features cache_me,erased --test adaptor_forwarding_equivalence`

## MUT-002: schema gate skips required-vs-optional check

- **Class**: field omission / required–optional confusion in the
  legacy-schema gate (historical: #250 schema-gate witnesses).
- **Path**: `crates/teloxide-core/src/codegen/schema_check/ron_check.rs`,
  `check_param` Option branch.
- **Mutation** (compilable):

  ```diff
  -        if param.required {
  +        if false && param.required { // MUTATION
               errors.push(ApiCheckError::ParamIsNotOptional { ... });
  ```

- **Oracle**: existing witness
  `bool_requiredness_mismatch_fails` (ron_check tests), which requires
  `ParamIsNotOptional` for an `Option` ron type against a required API
  argument.
- **History**: baseline green; mutant is **caught** — the witness
  fails at its `ParamIsNotOptional` assertion (`ron_check.rs` tests),
  and it is the only failure in the `ron_check` module (1 failed /
  6 passed under mutation; 7/7 green after revert).
- **Reproduce**:
  `cargo test -p teloxide-core --features cache_me --lib ron_check`

## Backlog classes (not run yet)

Planned operators, in the priority order of #377; each needs its own
baseline + assertion-specific failure evidence before being marked
caught. Do not treat this list as coverage.

- Numeric width/sign confusion in schema-gate range checks
  (`ParamIsTooRestrictive` witnesses already exist for u8/u32 ranges).
- Boundary-comparator flips in rolling-window expiry and lease
  eligibility (`ts + window > now` vs `>=`).
- Lost accounting/cleanup in scheduler and outbox transitions
  (debit without refund, claim counted as attempt, stale-generation
  completion accepted).
- Wrong window identity (global vs chat vs class scope) in admission.
- Symmetric requiredness omission in the generated-types checker
  (`rust_types_check_codegen.rs`), the sibling of MUT-002.

## Verification log

- Base: `next` at `e713df42` (2026-12-10 slice).
- MUT-001: baseline equivalence suite green under mutant (survived);
  after adding the pinning test, mutant fails the exact-value
  assertion above; reverted mutant → 9/9 tests in the file pass
  (with `cache_me,erased` features).
- MUT-002: baseline witness green; mutant fails only
  `bool_requiredness_mismatch_fails`; reverted → `ron_check` 7/7.
- No production code changed by this catalog slice except the added
  pinning test for MUT-001. No new CI job is introduced.
