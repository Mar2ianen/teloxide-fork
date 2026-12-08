import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_message_link.proof.refines :
    model_message_link.obligation.refines := by
  intro id ephemeral receiver
  cases ephemeral <;> cases receiver <;>
    simp [model_message_link, message_link_policy.ordinary_link_markers,
      message_link_policy.positive_link_id, message_link_spec.ordinary]

end teloxide_utf16_verification
