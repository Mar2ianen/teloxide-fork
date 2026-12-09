import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_percentage_checked_value.proof.refines :
    model_percentage_checked_value.obligation.refines := by
  intro value
  simp [model_percentage_checked_value, percentage_policy.checked_value,
    percentage_policy.is_valid, percentage_spec.checked_value]
  split <;> rfl

end teloxide_utf16_verification