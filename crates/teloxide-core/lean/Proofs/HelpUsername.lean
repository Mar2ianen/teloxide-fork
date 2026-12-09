import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_replace_help_username.proof.refines :
    model_replace_help_username.obligation.refines := by
  intro previous from_me
  simp [model_replace_help_username, help_username.replace_help_username,
    help_username_spec.replace]

end teloxide_utf16_verification
