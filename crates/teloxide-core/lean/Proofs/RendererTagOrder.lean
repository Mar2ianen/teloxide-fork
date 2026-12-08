import Spec.RendererTagOrder
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_renderer_shared_edge_precedes.proof.refines :
    model_renderer_shared_edge_precedes.obligation.refines := by
  intro le re li ri closing
  unfold model_renderer_shared_edge_precedes renderer_tag_order.shared_edge_order
    renderer_tag_order_spec.shared_edge_precedes
    Teloxide.RendererTagOrder.sharedEdgePrecedes Teloxide.RendererTagOrder.sharedEdgePrecedesNat
  have ltr := UScalar.lt_equiv le re
  have rtl := UScalar.lt_equiv re le
  have iltr := UScalar.lt_equiv li ri
  have irtl := UScalar.lt_equiv ri li
  by_cases a : re < le
  · have an := rtl.mp a
    simp [a, an]
  · have an : ¬ re.val < le.val := fun h => a (rtl.mpr h)
    by_cases b : le < re
    · have bn := ltr.mp b
      have ne : le.val ≠ re.val := by omega
      simp [a, b, an, ne]
    · have bn : ¬ le.val < re.val := fun h => b (ltr.mpr h)
      have same : le.val = re.val := by omega
      cases closing
      · by_cases i : li < ri
        · have inn := iltr.mp i
          simp [a, b, an, same, i, inn]
        · have inn : ¬ li.val < ri.val := fun h => i (iltr.mpr h)
          by_cases j : ri.val < li.val <;> simp [a, b, an, same, i, inn, j]
      · by_cases i : ri < li
        · have inn := irtl.mp i
          simp [a, b, an, same, i, inn]
        · have inn : ¬ ri.val < li.val := fun h => i (irtl.mpr h)
          by_cases j : li.val < ri.val <;> simp [a, b, an, same, i, inn, j]

unseal Result in
/-- For well-formed ranges that share a start, the actual Rust comparison
places the outer opening first, with no restriction on the source indices. -/
@[utf16_audit]
theorem model_renderer_outer_opens_first
    (outerLength innerLength outerIndex innerIndex : Usize)
    (nested : innerLength.val < outerLength.val) :
    model_renderer_shared_edge_precedes outerLength innerLength outerIndex innerIndex false =
      ok true := by
  have h := model_renderer_shared_edge_precedes.proof.refines
    outerLength innerLength outerIndex innerIndex false
  simpa [renderer_tag_order_spec.shared_edge_precedes,
    Teloxide.RendererTagOrder.sharedEdgePrecedes,
    Teloxide.RendererTagOrder.sharedEdgePrecedesNat, nested] using h

unseal Result in
/-- At a shared end, the actual Rust comparison puts the inner close first. -/
@[utf16_audit]
theorem model_renderer_inner_closes_first
    (outerStart innerStart innerIndex outerIndex : Usize)
    (nested : outerStart.val < innerStart.val) :
    model_renderer_shared_edge_precedes innerStart outerStart innerIndex outerIndex true =
      ok true := by
  have h := model_renderer_shared_edge_precedes.proof.refines
    innerStart outerStart innerIndex outerIndex true
  simpa [renderer_tag_order_spec.shared_edge_precedes,
    Teloxide.RendererTagOrder.sharedEdgePrecedes,
    Teloxide.RendererTagOrder.sharedEdgePrecedesNat, nested] using h

end teloxide_utf16_verification
