import Spec.MultipartOccurrence
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_keep_attachment_name.proof.refines :
    model_keep_attachment_name.obligation.refines := by
  intro hasCapacity alreadySeen
  cases hasCapacity <;> cases alreadySeen <;> rfl

end teloxide_utf16_verification
