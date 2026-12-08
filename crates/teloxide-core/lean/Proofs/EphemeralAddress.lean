import Spec.EphemeralAddress
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_ephemeral_address.proof.refines :
    model_ephemeral_address.obligation.refines := by
  intro address
  cases address with
  | none => simp [model_ephemeral_address, ephemeral_address_policy.EphemeralSendMode.from_address,
      ephemeral_address_spec.address_code, Teloxide.EphemeralAddress.code]
  | some address =>
    rcases address with ⟨receiver, callback⟩
    cases receiver <;> cases callback <;>
      simp [model_ephemeral_address, ephemeral_address_policy.EphemeralSendMode.from_address,
        ephemeral_address_spec.address_code, Teloxide.EphemeralAddress.code]

end teloxide_utf16_verification
