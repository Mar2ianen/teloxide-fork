import Spec.GetOrDefault
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

/-! The spec-block wrapper `get_or_default_spec.resolve` bridges the
independent `Teloxide.GetOrDefault` semantics to the extracted u64 model
representation.  The bridge is proved, not assumed. -/

@[utf16_audit]
theorem get_or_default_spec.resolve.bridge :
    (∀ a fresh : Std.U64,
        get_or_default_spec.resolve (some a) fresh = Decision.Existing a) ∧
      (∀ fresh : Std.U64,
        get_or_default_spec.resolve none fresh = Decision.Fresh fresh) := by
  constructor
  · intro a fresh; rfl
  · intro fresh; rfl

/-! The extracted production `get_or_default::decide` computes the bridged
independent specification. -/

unseal Result in
@[utf16_audit]
theorem model_decide_u64.proof.refines :
    model_decide_u64.obligation.refines := by
  intro existing fresh
  unfold model_decide_u64 get_or_default.decide get_or_default_spec.resolve
  cases existing <;> simp

end teloxide_utf16_verification
