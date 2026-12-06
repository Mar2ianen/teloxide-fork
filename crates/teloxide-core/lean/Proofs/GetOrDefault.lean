import Spec.GetOrDefault
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

/-! The spec-block wrapper `get_or_default_spec.freshPolicy` bridges the
independent `Teloxide.GetOrDefault` store/return policy to the extracted u64
model representation.  The bridge is proved, not assumed. -/

@[utf16_audit]
theorem get_or_default_spec.fresh_policy.bridge :
    ∀ fresh : Std.U64,
      get_or_default_spec.freshPolicy fresh = (fresh, fresh) := by
  intro fresh; rfl

/-! At the `u64` extraction instance, the extracted production
`get_or_default::fresh_policy` computes the bridged independent
specification: both result slots carry the same single default.  This pins
the pair identity of the policy only; persistence semantics for arbitrary
production dialogue types (well-behaved `Clone`, storage round-trip
effects) remain outside the proved domain. -/

unseal Result in
@[utf16_audit]
theorem model_fresh_policy_u64.proof.refines :
    model_fresh_policy_u64.obligation.refines := by
  intro default
  unfold model_fresh_policy_u64 get_or_default.fresh_policy
    get_or_default_spec.freshPolicy
  simp

end teloxide_utf16_verification
