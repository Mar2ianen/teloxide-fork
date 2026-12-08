import Aeneas
import Spec.AxiomAudit

namespace Teloxide.RendererTagOrder

open Aeneas Aeneas.Std

/-- At one opening coordinate, extent means interval length. At one closing
coordinate it means the start. Only identical intervals depend on input index. -/
def sharedEdgePrecedesNat
    (leftExtent rightExtent leftIndex rightIndex : Nat) (closing : Bool) : Bool :=
  decide (rightExtent < leftExtent ∨
    (leftExtent = rightExtent ∧
      (if closing then rightIndex < leftIndex else leftIndex < rightIndex)))

def sharedEdgePrecedes
    (leftExtent rightExtent leftIndex rightIndex : Usize) (closing : Bool) : Bool :=
  sharedEdgePrecedesNat leftExtent.val rightExtent.val leftIndex.val rightIndex.val closing

/-- If two proper nested ranges share a start, the outer opening precedes the
inner opening for every ordering of the source entities. -/
@[utf16_audit] theorem outer_opens_first
    (start innerEnd outerEnd outerIndex innerIndex : Nat)
    (innerValid : start ≤ innerEnd) (nested : innerEnd < outerEnd) :
    sharedEdgePrecedesNat (outerEnd - start) (innerEnd - start)
        outerIndex innerIndex false = true := by
  have h : innerEnd - start < outerEnd - start := by omega
  simp [sharedEdgePrecedesNat, h]

/-- At a shared end, the inner range closes first, independently of indices. -/
@[utf16_audit] theorem inner_closes_first
    (outerStart innerStart innerIndex outerIndex : Nat)
    (nested : outerStart < innerStart) :
    sharedEdgePrecedesNat innerStart outerStart innerIndex outerIndex true = true := by
  simp [sharedEdgePrecedesNat, nested]

/-- Equal spans nest by index and close in precisely the reverse order. -/
@[utf16_audit] theorem equal_span_reverses_close
    (length start outerIndex innerIndex : Nat) :
    sharedEdgePrecedesNat length length outerIndex innerIndex false =
      sharedEdgePrecedesNat start start innerIndex outerIndex true := by
  simp [sharedEdgePrecedesNat]

end Teloxide.RendererTagOrder
