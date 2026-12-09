import LeanRustGen.Obligation.teloxide_utf16_verification
open Aeneas Aeneas.Std Result
namespace teloxide_utf16_verification
set_option maxHeartbeats 600000 in
unseal Result in
@[utf16_audit]
theorem model_sqlite_path.proof.refines :
    model_sqlite_path.obligation.refines := by
  intro path
  unfold model_sqlite_path sqlite_path_policy.classify_sqlite_path sqlite_path_spec.classify
  simp only [UScalar.eq_equiv, UScalar.le_equiv, Slice.len_val, Slice.length,
    Slice.index_usize, Slice.getElem?_Usize_eq]
  generalize h : path.val = bytes
  rcases bytes with _ | ⟨b0, _ | ⟨b1, _ | ⟨b2, _ | ⟨b3, _ | ⟨b4, _ | ⟨b5, _ | ⟨b6, _ | ⟨b7, _ | ⟨b8, rest⟩⟩⟩⟩⟩⟩⟩⟩⟩
  all_goals simp [UScalar.eq_equiv]
  all_goals repeat' (split <;> simp_all)
  all_goals by_cases h0 : b0.val = 58 <;> simp_all
  all_goals by_cases h0f : b0.val = 102 <;> simp_all
  all_goals repeat' (split <;> simp_all)
end teloxide_utf16_verification
