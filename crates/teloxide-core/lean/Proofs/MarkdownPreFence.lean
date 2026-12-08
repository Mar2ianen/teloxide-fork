import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_pre_close.proof.refines : model_pre_close.obligation.refines := by
  change model_pre_close = ok _root_.pre_fence_spec.close_token
  unfold model_pre_close pre_fence.pre_close_bytes pre_fence_spec.close_token
  rfl

end teloxide_utf16_verification
