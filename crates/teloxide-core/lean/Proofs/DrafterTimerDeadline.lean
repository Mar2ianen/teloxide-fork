import Spec.DrafterTimerDeadline
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_drafter_timer_deadline.proof.refines :
    model_drafter_timer_deadline.obligation.refines := by
  intro candidate roundingFits enclosing
  cases candidate <;> cases roundingFits <;>
    simp [model_drafter_timer_deadline, drafter_timer_deadline_policy.admit_deadline,
      drafter_timer_deadline_policy.enclosed_deadline, drafter_timer_deadline_spec.choose,
      Teloxide.DrafterTimerDeadline.choose, Aeneas.Std.bind_ok]

end teloxide_utf16_verification
