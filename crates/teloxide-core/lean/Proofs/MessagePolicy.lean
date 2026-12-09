import Spec.MessagePolicy
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Aeneas.Data.Coinductive Result WP

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
private theorem result_eq_ok_of_message_policy_spec {α : Type} {m : Result α} {value : α}
    (h : WP.spec m (fun result => result = value)) : m = ok value := by
  have h' : DWP effectWP m (fun result _ => result = value) () := h
  exact DWP.induction
    (P := fun tree _ => tree = ITree.ret value)
    (fun result state hresult => by
      cases hresult
      rfl)
    (fun effect k state hwp => by
      cases effect with
      | fail e => simp at hwp)
    h'

unseal Result in
@[step, utf16_audit]
theorem message_policy.classify_candidate.spec
    (selected : U8) (conflicting : Bool) (candidate : U8) :
    message_policy.classify_candidate selected conflicting candidate
      ⦃ result => result = Teloxide.MessagePolicy.classifyStep
          (selected, conflicting) candidate ⦄ := by
  unfold message_policy.classify_candidate Teloxide.MessagePolicy.classifyStep
    Teloxide.MessagePolicy.animationDocumentPair
    Teloxide.MessagePolicy.venueLocationPair
    Teloxide.MessagePolicy.photoLivePhotoPair
  step* <;> simp_all [message_policy.NO_DISCRIMINATOR, message_policy.ANIMATION,
    message_policy.DOCUMENT, message_policy.VENUE, message_policy.LOCATION,
    message_policy.PHOTO, message_policy.LIVE_PHOTO,
    Teloxide.MessagePolicy.animation, Teloxide.MessagePolicy.document,
    Teloxide.MessagePolicy.venue, Teloxide.MessagePolicy.location,
    Teloxide.MessagePolicy.photo, Teloxide.MessagePolicy.livePhoto]

-- The extracted match over owned-field pairs has one arm per discriminator/field
-- pair; `step*` needs more than the default heartbeat budget to split it.
set_option maxHeartbeats 300000 in
unseal Result in
@[step, utf16_audit]
theorem message_policy.field_is_owned.spec
    (selected field : U8) :
    message_policy.field_is_owned selected field
      ⦃ result => result = Teloxide.MessagePolicy.fieldIsOwned selected field ⦄ := by
  unfold message_policy.field_is_owned Teloxide.MessagePolicy.fieldIsOwned
    Teloxide.MessagePolicy.aliasPair
  step*
  all_goals
    simp_all [beq_iff_eq, message_policy.TEXT]
    aesop

unseal Result in
@[step, utf16_audit]
theorem message_policy.classify_discriminators_loop.spec
    (discriminators : Slice U8) (selected : U8) (conflicting : Bool)
    (index : Usize) (hindex : index.val ≤ discriminators.length) :
    message_policy.classify_discriminators_loop discriminators selected
        conflicting index
      ⦃ result =>
        result =
          List.foldl Teloxide.MessagePolicy.classifyStep (selected, conflicting)
            (discriminators.val.drop index.val) ⦄ := by
  unfold message_policy.classify_discriminators_loop
  by_cases hlt : index < Slice.len discriminators
  · simp [hlt]
    let* ⟨candidate, candidate_post⟩ ← Slice.index_usize_spec discriminators
      index (by simpa [Slice.len_val] using (UScalar.lt_equiv index (Slice.len discriminators)).mp hlt)
    let* ⟨selected1, conflicting1⟩ ← message_policy.classify_candidate.spec
      selected conflicting candidate
    let* ⟨index1, index1_post⟩ ← Usize.add_spec
    let* ⟨result, result_post⟩ ← message_policy.classify_discriminators_loop.spec
      discriminators selected1 conflicting1 index1
      (by
        rw [index1_post]
        have hltNat :
            index.val < discriminators.length := by
          simpa [Slice.len_val] using
            (UScalar.lt_equiv index (Slice.len discriminators)).mp hlt
        exact Nat.succ_le_of_lt hltNat)
    have hdrop :
        discriminators.val.drop index.val =
          discriminators.val[index.val] ::
            discriminators.val.drop (index.val + 1) := by
      exact List.drop_eq_getElem_cons
        (by simpa [Slice.len_val] using
          (UScalar.lt_equiv index (Slice.len discriminators)).mp hlt)
    have hstate : (selected1, conflicting1) =
        Teloxide.MessagePolicy.classifyStep (selected, conflicting) candidate := by
      assumption
    simp [candidate_post, hdrop, index1_post, result_post, hstate]; rfl
  · simp [hlt]
    have hindex_eq : index.val = discriminators.length := by
      apply Nat.le_antisymm hindex
      apply Nat.le_of_not_gt
      intro hltNat
      exact hlt ((UScalar.lt_equiv index (Slice.len discriminators)).mpr
        (by simpa [Slice.len_val] using hltNat))
    simp [hindex_eq]
termination_by discriminators.length - index.val
decreasing_by
  scalar_decr_tac

unseal Result in
@[utf16_audit]
private theorem input_content_shape_code_match (index : Nat) :
    (match index with
     | 0 => ok 1#u8
     | 1 => ok 2#u8
     | 2 => ok 3#u8
     | 3 => ok 4#u8
     | 4 => ok 5#u8
     | 5 => ok 6#u8
      | 6 => ok 7#u8
      | 7 => ok 8#u8
      | _ => ok message_policy.CONFLICTING_DISCRIMINATORS)
      ⦃ result =>
        result = Teloxide.MessagePolicy.inputContentShapeCode index ⦄ := by
  have hmax : core.num.U8.MAX = 255#u8 := by decide
  have hmatch :
      (match index with
       | 0 => ok 1#u8
       | 1 => ok 2#u8
       | 2 => ok 3#u8
       | 3 => ok 4#u8
       | 4 => ok 5#u8
       | 5 => ok 6#u8
       | 6 => ok 7#u8
       | 7 => ok 8#u8
       | _ => ok message_policy.CONFLICTING_DISCRIMINATORS) =
        ok (Teloxide.MessagePolicy.inputContentShapeCode index) := by
    unfold Teloxide.MessagePolicy.inputContentShapeCode
    unfold message_policy.CONFLICTING_DISCRIMINATORS
    rw [hmax]
    split <;> simp_all
  rw [hmatch]
  simp only [WP.spec_ok]

unseal Result in
@[step, utf16_audit]
theorem message_policy.select_input_content_shape_loop.spec
    (shapes : Slice Bool) (selected : U8) (index : Usize)
    (hindex : index.val ≤ shapes.length) :
    message_policy.select_input_content_shape_loop shapes selected index
      ⦃ result =>
        result = Teloxide.MessagePolicy.selectInputContentShapeLoopSpec
          (shapes.val.drop index.val) selected index.val ⦄ := by
  unfold message_policy.select_input_content_shape_loop
  by_cases hlt : index < Slice.len shapes
  · simp [hlt]
    let* ⟨present, present_post⟩ ← Slice.index_usize_spec shapes index
      (by
        simpa [Slice.len_val] using
          (UScalar.lt_equiv index (Slice.len shapes)).mp hlt)
    have hltNat : index.val < shapes.length := by
      simpa [Slice.len_val] using
        (UScalar.lt_equiv index (Slice.len shapes)).mp hlt
    have hdrop :
        shapes.val.drop index.val =
          shapes.val[index.val] :: shapes.val.drop (index.val + 1) :=
      List.drop_eq_getElem_cons hltNat
    have hmax : core.num.U8.MAX = 255#u8 := by decide
    cases present
    · have hpresent : shapes.val[index.val] = false := by
        simpa using present_post.symm
      simp
      let* ⟨index1, index1_post⟩ ← Usize.add_spec
      let* ⟨result, result_post⟩ ←
        message_policy.select_input_content_shape_loop.spec shapes selected index1
          (by
            rw [index1_post]
            exact Nat.succ_le_of_lt hltNat)
      rw [result_post]
      rw [hdrop, hpresent]
      rw [Teloxide.MessagePolicy.selectInputContentShapeLoopSpec_cons_false]
      simp [index1_post]
    · have hpresent : shapes.val[index.val] = true := by
        simpa using present_post.symm
      simp
      by_cases hselected : selected = message_policy.NO_DISCRIMINATOR
      · simp [hselected, message_policy.NO_DISCRIMINATOR]
        apply WP.spec_bind
          (Pₘ := fun selected1 =>
            selected1 = Teloxide.MessagePolicy.inputContentShapeCode index.val)
        · exact input_content_shape_code_match index.val
        · intro selected1 selected1_post
          let* ⟨index1, index1_post⟩ ← Usize.add_spec
          let* ⟨result, result_post⟩ ←
            message_policy.select_input_content_shape_loop.spec shapes
              selected1 index1
              (by
                rw [index1_post]
                exact Nat.succ_le_of_lt hltNat)
          rw [result_post]
          rw [hdrop, hpresent]
          rw [selected1_post, index1_post]
          rw [← Teloxide.MessagePolicy.selectInputContentShapeLoopSpec_cons_true_from_zero]
      · have hselected0 : selected ≠ 0#u8 := by
          simpa [message_policy.NO_DISCRIMINATOR] using hselected
        have hselectedVal : selected.val ≠ 0 := by
          intro hvalue
          apply hselected0
          apply UScalar.eq_of_val_eq
          simpa using hvalue
        simp [hselectedVal, message_policy.NO_DISCRIMINATOR,
          message_policy.CONFLICTING_DISCRIMINATORS, hmax]
        rw [hdrop, hpresent]
        rw [Teloxide.MessagePolicy.selectInputContentShapeLoopSpec_cons_true]
        simp [hselected0]
  · have hindex_eq : index.val = shapes.length := by
      apply Nat.le_antisymm hindex
      apply Nat.le_of_not_gt
      intro hltNat
      exact hlt ((UScalar.lt_equiv index (Slice.len shapes)).mpr
        (by simpa [Slice.len_val] using hltNat))
    have hdrop_nil : shapes.val.drop index.val = [] := by
      rw [hindex_eq]
      simp
    simp [hlt, hindex_eq,
      Teloxide.MessagePolicy.selectInputContentShapeLoopSpec,
      Teloxide.MessagePolicy.inputContentShapeIndices]
termination_by shapes.length - index.val
decreasing_by
  · rw [index1_post]
    exact Nat.sub_lt_sub_left hltNat (by simp)
  · rw [index1_post]
    exact Nat.sub_lt_sub_left hltNat (by simp)

-- Audit the Aeneas-generated statements alongside their source-level specs.
attribute [utf16_audit]
  message_policy.classify_candidate.spec.mvcgen_spec
  message_policy.field_is_owned.spec.mvcgen_spec
  message_policy.classify_discriminators_loop.spec.mvcgen_spec
  message_policy.select_input_content_shape_loop.spec.mvcgen_spec

unseal Result in
@[utf16_audit]
theorem model_classify_message_discriminators.proof.refines :
    model_classify_message_discriminators.obligation.refines := by
  intro discriminators
  unfold model_classify_message_discriminators
    message_policy.classify_discriminators
  have hloop :
      WP.spec
        (message_policy.classify_discriminators_loop discriminators
          message_policy.NO_DISCRIMINATOR false 0#usize)
        (fun result => result =
          List.foldl Teloxide.MessagePolicy.classifyStep
            (message_policy.NO_DISCRIMINATOR, false) discriminators.val) :=
    message_policy.classify_discriminators_loop.spec
      discriminators message_policy.NO_DISCRIMINATOR false 0#usize (by simp)
  have hrun := result_eq_ok_of_message_policy_spec hloop
  cases hfold : List.foldl Teloxide.MessagePolicy.classifyStep
      (0#u8, false) discriminators.val with
  | mk selected conflicting =>
    rw [hrun]
    change
      (ok (List.foldl Teloxide.MessagePolicy.classifyStep
          (message_policy.NO_DISCRIMINATOR, false) discriminators.val) >>= fun p =>
        let (selected, conflicting) := p
        if conflicting = true then ok message_policy.CONFLICTING_DISCRIMINATORS
        else if selected = message_policy.CONFLICTING_DISCRIMINATORS then
          ok message_policy.CONFLICTING_DISCRIMINATORS
        else ok selected) =
        ok (message_policy_spec.classify_discriminators discriminators)
    rw [show ok (List.foldl Teloxide.MessagePolicy.classifyStep
          (message_policy.NO_DISCRIMINATOR, false) discriminators.val) =
        (pure (List.foldl Teloxide.MessagePolicy.classifyStep
          (message_policy.NO_DISCRIMINATOR, false) discriminators.val) :
          Result (U8 × Bool)) by rfl]
    rw [LawfulMonad.pure_bind]
    have hmax : core.num.U8.MAX = 255#u8 := by decide
    simp [message_policy_spec.classify_discriminators,
      Teloxide.MessagePolicy.classifyDiscriminators,
      Teloxide.MessagePolicy.classifyList, message_policy.NO_DISCRIMINATOR,
      message_policy.CONFLICTING_DISCRIMINATORS, hmax, hfold]
    split_ifs <;> rfl

unseal Result in
@[utf16_audit]
theorem model_message_field_is_owned.proof.refines :
    model_message_field_is_owned.obligation.refines := by
  intro selected field
  have hspec := message_policy.field_is_owned.spec selected field
  have hrun := result_eq_ok_of_message_policy_spec hspec
  simpa [model_message_field_is_owned, message_policy_spec.field_is_owned] using hrun

unseal Result in
@[utf16_audit]
theorem model_select_input_content_shape.proof.refines :
    model_select_input_content_shape.obligation.refines := by
  intro shapes
  unfold model_select_input_content_shape
    message_policy.select_input_content_shape
  by_cases hlen : Slice.len shapes = 8#usize
  · have hlenNat : shapes.length = 8 := by
      have hlenVal := congrArg (fun size : Usize => size.val) hlen
      simpa [Slice.len_val] using hlenVal
    have hloop :
        WP.spec
          (message_policy.select_input_content_shape_loop shapes
            message_policy.NO_DISCRIMINATOR 0#usize)
          (fun result =>
            result = Teloxide.MessagePolicy.selectInputContentShapeLoopSpec
              shapes.val message_policy.NO_DISCRIMINATOR 0) := by
      simpa [message_policy.NO_DISCRIMINATOR] using
        message_policy.select_input_content_shape_loop.spec shapes
          message_policy.NO_DISCRIMINATOR 0#usize (by simp)
    have hrun := result_eq_ok_of_message_policy_spec hloop
    have hrun0 :
        message_policy.select_input_content_shape_loop shapes
            0#u8 0#usize =
          ok (Teloxide.MessagePolicy.selectInputContentShapeLoopSpec
            shapes.val 0#u8 0) := by
      simpa [message_policy.NO_DISCRIMINATOR] using hrun
    simp [hlen, message_policy.NO_DISCRIMINATOR]
    rw [hrun0]
    simp [hlenNat, message_policy_spec.input_content_shape,
      Teloxide.MessagePolicy.selectInputContentShape,
      Teloxide.MessagePolicy.selectInputContentShapeLoopSpec]
  · have hlenNat : shapes.length ≠ 8 := by
      intro hlength
      apply hlen
      apply UScalar.eq_of_val_eq
      simpa [Slice.len_val] using hlength
    have hmax : core.num.U8.MAX = 255#u8 := by decide
    simp [hlen, hlenNat, message_policy_spec.input_content_shape,
      Teloxide.MessagePolicy.selectInputContentShape,
      message_policy.CONFLICTING_DISCRIMINATORS, hmax]

unseal Result in
@[utf16_audit]
theorem model_json_number_reconstruction.proof.refines :
    model_json_number_reconstruction.obligation.refines := by
  intro human_readable member_count
  cases human_readable <;>
    simp [model_json_number_reconstruction,
      message_policy.should_attempt_json_number_reconstruction,
      message_policy_spec.json_number_reconstruction,
      Teloxide.MessagePolicy.shouldAttemptJsonNumberReconstruction]

end teloxide_utf16_verification
