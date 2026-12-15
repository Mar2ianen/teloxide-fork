import Spec.AxiomAudit

namespace Teloxide.DispatcherWorker

/-- Independent terminal policy for one Dispatcher worker capability.
The first component is ownership retained by the caller; the second is a grant
for the external abort action. This specification has no Tokio scheduler. -/
def release {α : Type} (owned : Option α) (joinObserved : Bool) :
    Option α × Option α :=
  (none, if joinObserved then none else owned)

@[utf16_audit]
theorem release_clears_slot {α : Type} (owned : Option α) (joinObserved : Bool) :
    (release owned joinObserved).1 = none := rfl

@[utf16_audit]
theorem observed_join_does_not_abort {α : Type} (owned : Option α) :
    (release owned true).2 = none := rfl

@[utf16_audit]
theorem abandonment_preserves_capability {α : Type} (owned : Option α) :
    (release owned false).2 = owned := rfl

@[utf16_audit]
theorem repeated_release_does_not_abort {α : Type} (owned : Option α)
    (joinObserved nextJoinObserved : Bool) :
    release (release owned joinObserved).1 nextJoinObserved = (none, none) := by
  cases nextJoinObserved <;> rfl

/-- An abstract ownership-preserving handoff does not inspect, duplicate or
change the capability. Dispatcher map/pending-send/drain moves are checked in
Rust and in the actual workerd; their semantics are not extracted here. -/
abbrev Handoff {α : Type} (transfer : Option α → Option α) : Prop :=
  ∀ owned, transfer owned = owned

/-- The same terminal guarantee survives an arbitrary ownership-preserving
handoff. `release_after_handoff` assumes its `preserves : Handoff transfer`
hypothesis: the conclusion is conditional on that hypothesis, which is an
explicit embedding obligation, not a theorem that Rust's Dispatcher or a
Tokio channel implements it. No production handoff is proved here to satisfy
`Handoff`. -/
@[utf16_audit]
theorem release_after_handoff {α : Type} {transfer : Option α → Option α}
    (preserves : Handoff transfer) (owned : Option α) (joined : Bool) :
    release (transfer owned) joined = release owned joined := by
  rw [preserves owned]

end Teloxide.DispatcherWorker
