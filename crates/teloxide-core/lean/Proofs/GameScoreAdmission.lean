import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_game_score_admission.proof.refines :
    model_game_score_admission.obligation.refines := by
  intro score
  have nonnegative_iff : (0#i32 ≤ score) ↔ (0 : Int) ≤ score.val :=
    IScalar.le_equiv _ _
  by_cases nonnegative : (0 : Int) ≤ score.val <;>
    simp [model_game_score_admission, game_score_policy.admissible_game_score,
      game_score_spec.admissible, Bind.bind, Aeneas.Std.bind_ok, nonnegative_iff, nonnegative]

end teloxide_utf16_verification
