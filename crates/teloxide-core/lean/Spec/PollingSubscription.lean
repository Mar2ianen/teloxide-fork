import Spec.AxiomAudit

/- A model of the local pending-selection state, not of Telegram's remote
state, HTTP, or how the asynchronous stream is scheduled. -/
namespace Teloxide.PollingSubscription

def afterResponse (pending : Option α) (succeeded stopping : Bool) : Option α :=
  match succeeded, stopping with
  | true, false => none
  | _, _ => pending

@[utf16_audit]
theorem failed_preserves (pending : Option α) (stopping : Bool) :
    afterResponse pending false stopping = pending := by
  cases stopping <;> rfl

@[utf16_audit]
theorem shutdown_preserves (pending : Option α) (succeeded : Bool) :
    afterResponse pending succeeded true = pending := by
  cases succeeded <;> rfl

@[utf16_audit]
theorem acknowledged_clears (pending : Option α) :
    afterResponse pending true false = none := rfl

@[utf16_audit]
theorem cleared_stays_clear (succeeded stopping : Bool) :
    afterResponse (none : Option α) succeeded stopping = none := by
  cases succeeded <;> cases stopping <;> rfl

end Teloxide.PollingSubscription
