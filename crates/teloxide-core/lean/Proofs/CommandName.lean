import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_registration_name.proof.refines :
    model_registration_name.obligation.refines := by
  intro pfx nm
  simp [model_registration_name, command_name.registration_name,
    command_name_spec.registration_name]

end teloxide_utf16_verification
