import Spec.OutboundScheduler
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_outbound_shifted_sequence.proof.refines :
    model_outbound_shifted_sequence.obligation.refines := by
  intro sequence minimum
  unfold model_outbound_shifted_sequence outbound_scheduler_policy.shifted_sequence
    outbound_scheduler_spec.shiftedSequence
  have hseq := sequence.bv.isLt
  have hfit : sequence.val - minimum.val < 2 ^ 64 := by
    change sequence.val < 2 ^ 64 at hseq
    omega
  rw [dite_eq_left hfit]
  have hsub := U64.checked_sub_bv_spec sequence minimum
  cases hs : U64.checked_sub sequence minimum with
  | none =>
    rw [hs] at hsub
    rw [ite_eq_right (by omega : ¬ minimum.val ≤ sequence.val)]
  | some shifted =>
    rw [hs] at hsub
    rw [ite_eq_left hsub.1]
    congr 2
    apply UScalar.eq_of_val_eq
    rw [U64.ofNatCore_val_eq]
    exact hsub.2.1

unseal Result in
@[utf16_audit]
theorem model_outbound_retire_lane.proof.refines :
    model_outbound_retire_lane.obligation.refines := by
  intro pendingEmpty activePermits
  have hzero : (activePermits = 0#usize) ↔ activePermits.val = 0 := by
    constructor
    · intro h
      rw [h]
      rfl
    · intro h
      apply UScalar.eq_of_val_eq
      simpa using h
  cases pendingEmpty <;> by_cases h : activePermits.val = 0 <;>
    simp [model_outbound_retire_lane, outbound_scheduler_policy.retire_lane,
      outbound_scheduler_spec.retireLane, Teloxide.OutboundScheduler.laneRetirable,
      hzero, h, show (0 < activePermits.val) ↔
        activePermits.val ≠ 0 by omega]

unseal Result in
@[utf16_audit]
theorem model_outbound_retire_window.proof.refines :
    model_outbound_retire_window.obligation.refines := by
  intro remainingDebits
  have hzero : (remainingDebits = 0#usize) ↔ remainingDebits.val = 0 := by
    constructor
    · intro h
      rw [h]
      rfl
    · intro h
      apply UScalar.eq_of_val_eq
      simpa using h
  simp [model_outbound_retire_window, outbound_scheduler_policy.retire_window,
    outbound_scheduler_spec.retireWindow, Teloxide.OutboundScheduler.windowRetirable,
    hzero, show (¬ 0 < remainingDebits.val) ↔ remainingDebits.val = 0 by omega]

unseal Result in
/-- Equal-priority live keys keep their strict order after the actual Rust
subtraction produces offsets. The heap/live-lookup adapter is tested in Rust. -/
@[utf16_audit]
theorem model_outbound_shift_preserves_fifo (x y minimum sx sy : U64)
    (hx : model_outbound_shifted_sequence x minimum = ok (some sx))
    (hy : model_outbound_shifted_sequence y minimum = ok (some sy)) :
    sx.val < sy.val ↔ x.val < y.val := by
  change ok (U64.checked_sub x minimum) = ok (some sx) at hx
  change ok (U64.checked_sub y minimum) = ok (some sy) at hy
  simp only [Result.ok.injEq] at hx hy
  have xShift := U64.checked_sub_bv_spec x minimum
  have yShift := U64.checked_sub_bv_spec y minimum
  rw [hx] at xShift
  rw [hy] at yShift
  rw [xShift.2.1, yShift.2.1]
  exact Teloxide.OutboundScheduler.shift_preserves_fifo _ _ _ xShift.1 yShift.1

unseal Result in
@[utf16_audit]
theorem model_outbound_active_lane_retained (pendingEmpty : Bool) (activePermits : Usize)
    (active : 0 < activePermits.val) :
    model_outbound_retire_lane pendingEmpty activePermits = ok false := by
  have h := model_outbound_retire_lane.proof.refines pendingEmpty activePermits
  simpa [outbound_scheduler_spec.retireLane,
    Teloxide.OutboundScheduler.active_lane_never_retires pendingEmpty _ active] using h

unseal Result in
@[utf16_audit]
theorem model_outbound_live_window_retained (remainingDebits : Usize)
    (live : 0 < remainingDebits.val) :
    model_outbound_retire_window remainingDebits = ok false := by
  have h := model_outbound_retire_window.proof.refines remainingDebits
  simpa [outbound_scheduler_spec.retireWindow,
    Teloxide.OutboundScheduler.windowRetirable, live] using h

end teloxide_utf16_verification
