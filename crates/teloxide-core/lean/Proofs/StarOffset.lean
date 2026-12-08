import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_star_offset.proof.refines : model_star_offset.obligation.refines := by
  intro offset pageLen
  unfold model_star_offset star_offset.advance_star_transaction_offset star_offset_spec.advance
  unfold core.convert.num.ptr_try_from_impls.TryFromU32Usize.try_from
    core.num.tryFromUScalar
  by_cases hlen : pageLen.val ≤ UScalar.max .U32
  · rw [ite_eq_left hlen]
    simp only [Std.bind_ok]
    let len := UScalar.cast .U32 pageLen
    have hcast : len.val = pageLen.val := by
      have h := UScalar.cast_inBounds_spec (src_ty := .Usize) (tgt_ty := .U32) pageLen hlen
      simpa only [lift, WP.spec_ok] using h
    change ok (U32.checked_add offset len) =
      ok (if h : offset.val + pageLen.val < 2 ^ 32 then
        some (U32.ofNatCore (offset.val + pageLen.val) h) else none)
    have hadd := U32.checked_add_bv_spec offset len
    cases hr : U32.checked_add offset len with
    | none =>
      rw [hr] at hadd
      rw [U32.max_eq] at hadd
      have h : ¬ offset.val + pageLen.val < 2 ^ 32 := by rw [hcast] at hadd; omega
      rw [dite_eq_right h]
    | some result =>
      rw [hr] at hadd
      have hbound := hadd.1
      rw [U32.max_eq] at hbound
      have h : offset.val + pageLen.val < 2 ^ 32 := by rw [hcast] at hbound; omega
      rw [dite_eq_left h]
      congr 2
      apply UScalar.eq_of_val_eq
      rw [U32.ofNatCore_val_eq]
      simpa only [hcast] using hadd.2.1
  · rw [ite_eq_right hlen]
    simp only [Std.bind_ok]
    rw [UScalar.max_UScalarTy_U32_eq, U32.max_eq] at hlen
    have h : ¬ offset.val + pageLen.val < 2 ^ 32 := by omega
    rw [dite_eq_right h]

end teloxide_utf16_verification
