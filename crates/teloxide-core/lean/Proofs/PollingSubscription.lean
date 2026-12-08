import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_polling_subscription.proof.refines : model_polling_subscription.obligation.refines := by
  intro pending succeeded stopping
  cases succeeded <;> cases stopping <;>
    simp [model_polling_subscription, polling_subscription.after_response,
      polling_subscription_spec.after_response, Teloxide.PollingSubscription.afterResponse]

end teloxide_utf16_verification
