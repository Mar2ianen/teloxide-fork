import Spec.AxiomAudit

namespace Teloxide.DrafterPreviewAddress

inductive Route where
  | ordinary | business | ephemeral
  deriving DecidableEq

/-- Business context takes precedence for reporting errors. Without business
context, any explicit or legacy ephemeral marker makes the destination
incompatible with ordinary preview edit/delete. -/
def route (business : Bool) (ephemeralMarkers : List Bool) : Route :=
  match business with
  | true => .business
  | false => if true ∈ ephemeralMarkers then .ephemeral else .ordinary

@[utf16_audit]
theorem ordinary_iff_unaddressed (business : Bool) (markers : List Bool) :
    route business markers = .ordinary ↔ business = false ∧ true ∉ markers := by
  cases business <;> by_cases addressed : true ∈ markers <;> simp [route, addressed]

@[utf16_audit]
theorem business_diagnostic_wins (markers : List Bool) :
    route true markers = .business := rfl

@[utf16_audit]
theorem legacy_and_modern_rejected_without_business
    (modern receiver callback : Bool) (addressed : true ∈ [modern, receiver, callback]) :
    route false [modern, receiver, callback] = .ephemeral := by
  simp [route, addressed]

end Teloxide.DrafterPreviewAddress
