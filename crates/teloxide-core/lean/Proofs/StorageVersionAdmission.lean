import Spec.StorageVersionAdmission
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_storage_version_admission.proof.refines :
    model_storage_version_admission.obligation.refines := by
  intro instanceMatches keyMatches provisional ownerMatches commitAcknowledged
  cases instanceMatches <;> cases keyMatches <;> cases provisional <;>
    cases ownerMatches <;> cases commitAcknowledged <;> rfl

end teloxide_utf16_verification
