import Spec.DrafterPreviewAddress
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_drafter_preview_address.proof.refines :
    model_drafter_preview_address.obligation.refines := by
  intro business modern receiver callback
  cases business <;> cases modern <;> cases receiver <;> cases callback <;>
    simp [model_drafter_preview_address, drafter_preview_address_policy.classify_preview_address,
      drafter_preview_address_spec.routeCode, Teloxide.DrafterPreviewAddress.route,
      Aeneas.Std.bind_ok]

end teloxide_utf16_verification
