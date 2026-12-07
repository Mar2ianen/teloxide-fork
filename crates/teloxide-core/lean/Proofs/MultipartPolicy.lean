import Spec.Utf16
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_empty_json_object.proof.refines :
    model_empty_json_object.obligation.refines := by
  rfl

end teloxide_utf16_verification
