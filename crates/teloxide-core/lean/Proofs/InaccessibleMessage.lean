import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_inaccessible_message.proof.refines :
    model_inaccessible_message.obligation.refines := by
  intro timestamp
  simp [model_inaccessible_message, inaccessible_message_policy.is_inaccessible,
    inaccessible_message_policy.INACCESSIBLE_DATE, inaccessible_message_spec.is_inaccessible]

end teloxide_utf16_verification