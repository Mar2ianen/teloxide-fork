/-
  Independent specification of the dialogue initialization store/return
  policy (audit RUN-06, revised after maintainer review).

  The production helper under verification is
  `crates/teloxide/src/dispatching/dialogue/get_or_default.rs::fresh_policy`
  (extracted through the source-linked symlink in `verification/utf16/`).

  The revised production shape classifies the stored dialogue with a plain
  `Option` match and calls `Default::default()` exactly once, only in the
  missing branch.  The policy under verification receives that single
  default value and decides what is persisted and what is returned.
  Laziness and the single-construction property are enforced by the
  production call site and pinned by the public regression tests
  (`tests/dialogue.rs`); they are outside this pure model.

  The central contract of this model (audit RUN-06): the policy puts the
  same single value into both of its result slots -- the persistence slot
  and the return slot.  Within this pure model that identity holds for
  every `α` and is all the model claims.  Mapping it to Rust persistence
  semantics for production dialogue types additionally assumes a
  well-behaved `Clone` (one that preserves semantic value); identity in the
  pointer sense and storage round-trip effects are outside the model, and
  the extraction pins the `u64` instance only.  Laziness and the
  single-construction property are enforced by the production call site and
  pinned by the public regression tests (`tests/dialogue.rs`); they are
  outside this pure model.
-/
import Std
import Aeneas
import Spec.AxiomAudit

namespace Teloxide.GetOrDefault

/-- The store/return policy for a freshly initialized dialogue: both result
slots (persistence, return) carry the same single generated default.  What
the slots mean for production `Clone` semantics is outside this model. -/
def freshPolicy {α : Type} (fresh : α) : α × α :=
  (fresh, fresh)

/-- Central RUN-06 contract, scoped to this pure policy: both result slots
carry the same single default.  This is a pair identity, type-agnostic by
construction; it is not a persistence theorem for arbitrary production
`D: Clone` (the extraction pins the `u64` instance). -/
@[utf16_audit]
theorem freshPolicy_stored_equals_returned {α : Type} (fresh : α) :
    freshPolicy fresh = (fresh, fresh) := rfl

end Teloxide.GetOrDefault
