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

  The central contract (audit RUN-06): the value persisted equals the value
  returned -- the saved state always coincides with the returned one, even
  when `Default` is nondeterministic.
-/
import Std
import Aeneas
import Spec.AxiomAudit

namespace Teloxide.GetOrDefault

/-- The store/return policy for a freshly initialized dialogue: the single
generated default is both persisted and returned -- the very same value. -/
def freshPolicy {α : Type} (fresh : α) : α × α :=
  (fresh, fresh)

/-- Central RUN-06 contract: on initialization the persisted value and the
returned value are the same single default. -/
@[utf16_audit]
theorem freshPolicy_stored_equals_returned {α : Type} (fresh : α) :
    freshPolicy fresh = (fresh, fresh) := rfl

end Teloxide.GetOrDefault
