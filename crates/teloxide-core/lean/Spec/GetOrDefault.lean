/-
  Independent specification of the dialogue lookup-or-initialize decision.

  The production helper under verification is
  `crates/teloxide/src/dispatching/dialogue/get_or_default.rs` (extracted
  through the source-linked symlink in `verification/utf16/`).  This file
  states the intended semantics on mathematical types; it does not import the
  extracted model and does not restate the implementation.

  The model is:

  * a dialogue lookup is `Option α`: `some a` when a dialogue state is stored,
    `none` when the dialogue is absent;
  * `fresh : α` is the value produced by one invocation of the state's
    `Default` implementation (which may be nondeterministic);
  * the outcome is either passing the stored state through unchanged, or
    adopting the generated default.

  The central contract (audit RUN-06): when the dialogue is absent, the
  generated default is both stored and returned, so the returned state always
  coincides with the persisted one, even when `Default` is nondeterministic.
-/
import Std
import Aeneas
import Spec.AxiomAudit

namespace Teloxide.GetOrDefault

/-- Outcome of resolving a dialogue lookup against a freshly generated
default. -/
inductive Lookup (α : Type) where
  | existing (a : α)
  | fresh (a : α)

/-- The decision: an existing dialogue state is passed through unchanged and
nothing is stored; an absent dialogue is replaced by the generated default,
which is both stored and returned. -/
def resolve {α : Type} (existing : Option α) (fresh : α) : Lookup α :=
  match existing with
  | some a => .existing a
  | none => .fresh fresh

/-- Pass-through: a stored dialogue state is returned as is; no state is
written. -/
@[utf16_audit]
theorem resolve_existing_passthrough {α : Type} (a fresh : α) :
    resolve (some a) fresh = Lookup.existing a :=
  rfl

/-- Initialization: on an empty dialogue the generated default is both stored
and returned -- the very same value, even when its generation is
nondeterministic. -/
@[utf16_audit]
theorem resolve_fresh_stored_and_returned {α : Type} (fresh : α) :
    resolve none fresh = Lookup.fresh fresh :=
  rfl

end Teloxide.GetOrDefault
