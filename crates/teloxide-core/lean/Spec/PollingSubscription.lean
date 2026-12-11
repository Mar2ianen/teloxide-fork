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

/- A local permission (true = consumed), not a claim about what the server
did. Uncertain completion or cancellation supplies no explicit rejection. -/
def afterDropAttempt (consumed initialDrop explicitlyRejected : Bool) : Bool :=
  match initialDrop, explicitlyRejected with
  | true, true => false
  | true, false => true
  | false, _ => consumed

@[utf16_audit]
theorem drop_dispatch_consumes (consumed : Bool) :
    afterDropAttempt consumed true false = true := rfl

@[utf16_audit]
theorem drop_no_rejection_cannot_rearm (initialDrop : Bool) :
    afterDropAttempt true initialDrop false = true := by
  cases initialDrop <;> rfl

@[utf16_audit]
theorem drop_rejection_rearms (consumed : Bool) :
    afterDropAttempt consumed true true = false := rfl

@[utf16_audit]
theorem ordinary_request_preserves_drop_permission (consumed explicitlyRejected : Bool) :
    afterDropAttempt consumed false explicitlyRejected = consumed := by
  cases explicitlyRejected <;> rfl

end Teloxide.PollingSubscription
