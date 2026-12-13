import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_inmem_lease_admission.proof.refines :
    model_inmem_lease_admission.obligation.refines := by
  intro wasm unknown
  cases wasm <;> cases unknown <;> rfl

end teloxide_utf16_verification
