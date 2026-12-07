import Spec.AxiomAudit
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_should_apply_default.proof.refines :
    model_should_apply_default.obligation.refines := by
  intro has_entities has_mode
  cases has_entities <;> cases has_mode <;> rfl

end teloxide_utf16_verification
