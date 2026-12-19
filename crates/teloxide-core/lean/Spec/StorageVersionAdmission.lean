import Std
import Spec.AxiomAudit

namespace Teloxide.StorageVersionAdmission

/-- Abstract authorization after the backend establishes key/instance identity.
A clean observation requires no transaction evidence; a provisional
observation stays with its active owner until acknowledged commit. -/
def admits (instanceMatches keyMatches provisional ownerMatches commitAcknowledged : Bool) :
    Bool :=
  if instanceMatches then
    if keyMatches then
      if provisional then ownerMatches || commitAcknowledged else true
    else false
  else false

@[utf16_audit]
theorem admits_iff (instanceMatches keyMatches provisional ownerMatches commitAcknowledged : Bool) :
    admits instanceMatches keyMatches provisional ownerMatches commitAcknowledged = true ↔
      instanceMatches = true ∧ keyMatches = true ∧
        (provisional = false ∨ ownerMatches = true ∨ commitAcknowledged = true) := by
  cases instanceMatches <;> cases keyMatches <;> cases provisional <;>
    cases ownerMatches <;> cases commitAcknowledged <;> decide

end Teloxide.StorageVersionAdmission
