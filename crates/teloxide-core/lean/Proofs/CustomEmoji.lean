import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_custom_emoji_open.proof.refines :
    model_custom_emoji_open.obligation.refines := by
  change model_custom_emoji_open = ok _root_.custom_emoji_spec.open_token
  unfold model_custom_emoji_open custom_emoji_policy.CUSTOM_EMOJI_OPEN_BYTES
    custom_emoji_spec.open_token
  rfl

end teloxide_utf16_verification
