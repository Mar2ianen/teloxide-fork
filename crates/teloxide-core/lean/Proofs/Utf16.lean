import Spec.Utf16
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Aeneas.Data.Coinductive Result WP

namespace teloxide_utf16_verification

private def LowerInvariant (boundaries : Slice (Usize × Usize))
    (utf16 low : Usize) : Prop :=
  ∀ i, ∀ hi : i < boundaries.length, i < low.val →
    (boundaries.val[i]'hi).1.val < utf16.val

private def UpperInvariant (boundaries : Slice (Usize × Usize))
    (utf16 high : Usize) : Prop :=
  ∀ i, ∀ hi : i < boundaries.length, high.val ≤ i →
    utf16.val < (boundaries.val[i]'hi).1.val

@[utf16_audit]
private theorem coordinate_strict
    (boundaries : Slice (Usize × Usize)) (utf16 : Usize)
    (hsorted : Teloxide.Utf16.strictlyIncreasing boundaries utf16)
    {i j : Nat} (hi : i < boundaries.length) (hj : j < boundaries.length)
    (hij : i < j) :
    (boundaries.val[i]'hi).1.val < (boundaries.val[j]'hj).1.val := by
  exact List.Pairwise.rel_getElem_of_lt hi hj hsorted hij

@[utf16_audit]
private theorem byteOffset_eq_some_of_index
    (boundaries : Slice (Usize × Usize)) (utf16 : Usize)
    (hsorted : Teloxide.Utf16.strictlyIncreasing boundaries utf16)
    (i : Nat) (hi : i < boundaries.length)
    (hcoord : (boundaries.val[i]'hi).1.val = utf16.val) :
    Teloxide.Utf16.byteOffset boundaries utf16 =
      some (boundaries.val[i]'hi).2 := by
  have hfind :
      List.find? (fun entry => entry.1.val = utf16.val) boundaries.val =
        some boundaries.val[i] := by
    apply (List.find?_eq_some_iff_getElem).2
    refine ⟨by simp [hcoord], i, hi, rfl, ?_⟩
    intro j hj
    have hjlen : j < boundaries.length := Nat.lt_trans hj hi
    have hlt := coordinate_strict boundaries utf16 hsorted hjlen hi hj
    have hlt' : (boundaries.val[j]'hjlen).1.val < utf16.val := by
      rw [hcoord] at hlt
      exact hlt
    simp [ne_of_lt hlt']
  simp [Teloxide.Utf16.byteOffset, Teloxide.Utf16.byteOffsetAt, hfind]

@[utf16_audit]
private theorem byteOffset_eq_none_of_no_index
    (boundaries : Slice (Usize × Usize)) (utf16 : Usize)
    (hneq : ∀ i, ∀ hi : i < boundaries.length,
      (boundaries.val[i]'hi).1.val ≠ utf16.val) :
    Teloxide.Utf16.byteOffset boundaries utf16 = none := by
  have hfind :
      List.find? (fun entry => entry.1.val = utf16.val) boundaries.val = none := by
    apply (List.find?_eq_none).2
    intro entry hmem hpred
    obtain ⟨i, hi, hentry⟩ := List.mem_iff_getElem.mp hmem
    subst entry
    have hcoord : (boundaries.val[i]'hi).1.val = utf16.val :=
      of_decide_eq_true hpred
    exact hneq i hi hcoord
  simp [Teloxide.Utf16.byteOffset, Teloxide.Utf16.byteOffsetAt, hfind]

unseal Result in
@[utf16_audit]
private theorem result_eq_ok_of_spec_eq {α : Type} {m : Result α} {value : α}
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

@[step, utf16_audit]
theorem utf16_offset.byte_offset_in_loop.spec
    (boundaries : Slice (Usize × Usize)) (utf16 low high : Usize)
    (hsorted : Teloxide.Utf16.strictlyIncreasing boundaries utf16)
    (hlow : low.val ≤ high.val)
    (hhigh : high.val ≤ boundaries.length)
    (hbefore : LowerInvariant boundaries utf16 low)
    (hafter : UpperInvariant boundaries utf16 high) :
    utf16_offset.byte_offset_in_loop boundaries utf16 low high
      ⦃ result => result = Teloxide.Utf16.byteOffset boundaries utf16 ⦄ := by
  unfold utf16_offset.byte_offset_in_loop
  by_cases hlt : low < high
  · simp [hlt]
    let* ⟨i, i_post, i_post1⟩ ← Usize.sub_spec
    let* ⟨i1, i1_post⟩ ← Usize.div_spec
    let* ⟨middle, middle_post⟩ ← Usize.add_spec
    have hgap_pos : 0 < i.val := by
      rw [i_post]
      exact Nat.sub_pos_of_lt ((UScalar.lt_equiv low high).mp hlt)
    have hhalf_lt : i1.val < i.val := by
      rw [i1_post]
      exact Nat.div_lt_self hgap_pos (by decide)
    have hmiddle_lt : middle.val < high.val := by
      rw [middle_post]
      calc
        low.val + i1.val < low.val + i.val := Nat.add_lt_add_left hhalf_lt _
        _ = high.val := by
          rw [i_post]
          exact Nat.add_sub_of_le ((UScalar.le_equiv low high).mp hlow)
    have hmiddle_bound : middle.val < boundaries.length :=
      Nat.lt_of_lt_of_le hmiddle_lt hhigh
    let* ⟨p, p_post⟩ ← Slice.index_usize_spec boundaries middle hmiddle_bound
    cases p with
    | mk boundary byte =>
      have hentry : boundaries.val[middle.val] = (boundary, byte) := p_post.symm
      by_cases hleft : boundary.val < utf16.val
      · simp [hleft]
        let* ⟨low1, low1_post⟩ ← Usize.add_spec
        let* ⟨result, result_post⟩ ← spec
        · intro j hjlen hjlow1
          have hjle : j ≤ middle.val := by
            rw [low1_post] at hjlow1
            exact Nat.lt_succ_iff.mp hjlow1
          by_cases hjlow : j < low.val
          · exact hbefore j hjlen hjlow
          · have hlowlej : low.val ≤ j := Nat.le_of_not_gt hjlow
            by_cases hjmid : j = middle.val
            · subst j
              have hcoord : (boundaries.val[middle.val]'hmiddle_bound).1.val =
                  boundary.val :=
                congrArg (fun entry : Usize × Usize => entry.1.val) hentry
              rw [hcoord]
              exact hleft
            · have hjltmid : j < middle.val :=
                Nat.lt_of_le_of_ne hjle hjmid
              have hjltcoord := coordinate_strict boundaries utf16 hsorted
                hjlen hmiddle_bound hjltmid
              have hmidcoord :
                  (boundaries.val[middle.val]'hmiddle_bound).1.val =
                    boundary.val :=
                congrArg (fun entry : Usize × Usize => entry.1.val) hentry
              rw [hmidcoord] at hjltcoord
              exact lt_trans hjltcoord hleft
        · exact result_post
      · by_cases hright : utf16.val < boundary.val
        · simp [hleft, hright]
          let* ⟨result, result_post⟩ ← spec
          · intro j hjlen hjhigh
            by_cases hjmid : j = middle.val
            · subst j
              have hcoord : (boundaries.val[middle.val]'hmiddle_bound).1.val =
                  boundary.val :=
                congrArg (fun entry : Usize × Usize => entry.1.val) hentry
              rw [hcoord]
              exact hright
            · have hmidltj : middle.val < j :=
                Nat.lt_of_le_of_ne hjhigh (Ne.symm hjmid)
              have hmidcoord :
                  (boundaries.val[middle.val]'hmiddle_bound).1.val =
                    boundary.val :=
                congrArg (fun entry : Usize × Usize => entry.1.val) hentry
              have hcoordlt := coordinate_strict boundaries utf16 hsorted
                hmiddle_bound hjlen hmidltj
              rw [hmidcoord] at hcoordlt
              exact lt_trans hright hcoordlt
          · exact result_post
        · have heq : boundary.val = utf16.val :=
            Nat.le_antisymm (Nat.le_of_not_gt hright) (Nat.le_of_not_gt hleft)
          simp [heq]
          have hcoord : (boundaries.val[middle.val]'hmiddle_bound).1.val =
              utf16.val := by
            rw [hentry]
            exact heq
          have hlookup := byteOffset_eq_some_of_index
            boundaries utf16 hsorted middle.val hmiddle_bound hcoord
          rw [hentry] at hlookup
          exact hlookup.symm
  · simp [hlt]
    symm
    apply byteOffset_eq_none_of_no_index
    intro j hjlen
    have hhighlelow : high.val ≤ low.val := Nat.le_of_not_gt hlt
    by_cases hjlow : j < low.val
    · exact ne_of_lt (hbefore j hjlen hjlow)
    · have hhighlej : high.val ≤ j :=
        Nat.le_trans hhighlelow (Nat.le_of_not_gt hjlow)
      exact Ne.symm (ne_of_lt (hafter j hjlen hhighlej))
  termination_by high.val - low.val
  decreasing_by
    all_goals
      first
      | (rw [middle_post, Nat.add_sub_cancel_left, ← i_post]; exact hhalf_lt)
      | scalar_decr_tac

@[step, utf16_audit]
theorem utf16_offset.byte_offset_in.spec
    (boundaries : Slice (Usize × Usize)) (utf16 : Usize)
    (hsorted : Teloxide.Utf16.strictlyIncreasing boundaries utf16) :
    utf16_offset.byte_offset_in boundaries utf16
      ⦃ result => result = Teloxide.Utf16.byteOffset boundaries utf16 ⦄ := by
  unfold utf16_offset.byte_offset_in
  have hwp :
      WP.spec
        (have high := boundaries.len;
          utf16_offset.byte_offset_in_loop boundaries utf16 0#usize high)
        (fun result => result = Teloxide.Utf16.byteOffset boundaries utf16) := by
    refine utf16_offset.byte_offset_in_loop.spec boundaries utf16
      0#usize boundaries.len hsorted ?_ ?_ ?_ ?_
    · simp
    · simp
    · intro i hi hlow
      exact False.elim (Nat.not_lt_zero i hlow)
    · intro i hi hhigh
      have hindex : boundaries.length ≤ i := by
        simpa [Slice.len_val] using hhigh
      exact False.elim (Nat.not_lt_of_ge hindex hi)
  exact hwp

@[step, utf16_audit]
theorem utf16_offset.byte_range_in.spec
    (boundaries : Slice (Usize × Usize)) (offset length : Usize)
    (hsorted : Teloxide.Utf16.strictlyIncreasingRange boundaries offset length) :
    utf16_offset.byte_range_in boundaries offset length
      ⦃ result =>
        result = Teloxide.Utf16.byteRange boundaries offset length ⦄ := by
  unfold utf16_offset.byte_range_in
  step*
  · simp [Teloxide.Utf16.byteRange]
  · rename_i h_nonzero h_result
    have h_overflow : Usize.max < offset.val + length.val := by
      simpa [h_result] using o_post
    simp [Teloxide.Utf16.byteRange, h_nonzero, h_overflow]
  · simpa [Teloxide.Utf16.strictlyIncreasingRange, Teloxide.Utf16.strictlyIncreasing]
      using hsorted
  · rename_i h_nonzero h_add_marker h_end h_lookup_none
    have h_post : offset.val + length.val ≤ Usize.max ∧
        «end».val = offset.val + length.val ∧
        «end».bv = offset.bv + length.bv := by
      simpa [h_end] using o_post
    simp [Teloxide.Utf16.byteRange, h_nonzero,
      Nat.not_lt_of_ge h_post.1, ← o1_post, h_lookup_none]
  · simpa [Teloxide.Utf16.strictlyIncreasingRange, Teloxide.Utf16.strictlyIncreasing]
      using hsorted
  · rename_i h_nonzero h_add_marker h_end h_first_marker h_start h_stop
    have h_post : offset.val + length.val ≤ Usize.max ∧
        «end».val = offset.val + length.val ∧
        «end».bv = offset.bv + length.bv := by
      simpa [h_end] using o_post
    have h_lookup_end :
        Teloxide.Utf16.byteOffset boundaries «end» =
          Teloxide.Utf16.byteOffsetAt boundaries (offset.val + length.val) := by
      simp [Teloxide.Utf16.byteOffset, h_post.2.1]
    have h_first : Teloxide.Utf16.byteOffset boundaries offset = some start := by
      rw [← o1_post, h_start]
    have h_second_none :
        Teloxide.Utf16.byteOffsetAt boundaries (offset.val + length.val) = none := by
      rw [← h_lookup_end, ← o2_post, h_stop]
    simp [Teloxide.Utf16.byteRange, h_nonzero, Nat.not_lt_of_ge h_post.1,
      h_first, h_second_none]
  · rename_i h_nonzero h_add_marker h_end h_first_marker h_start h_stop
    have h_post : offset.val + length.val ≤ Usize.max ∧
        «end».val = offset.val + length.val ∧
        «end».bv = offset.bv + length.bv := by
      simpa [h_end] using o_post
    have h_lookup_end :
        Teloxide.Utf16.byteOffset boundaries «end» =
          Teloxide.Utf16.byteOffsetAt boundaries (offset.val + length.val) := by
      simp [Teloxide.Utf16.byteOffset, h_post.2.1]
    have h_first : Teloxide.Utf16.byteOffset boundaries offset = some start := by
      rw [← o1_post, h_start]
    have h_second : Teloxide.Utf16.byteOffsetAt boundaries (offset.val + length.val) =
        some stop := by
      rw [← h_lookup_end, ← o2_post, h_stop]
    simp [Teloxide.Utf16.byteRange, h_nonzero, Nat.not_lt_of_ge h_post.1,
      h_first, h_second]

-- Audit the Aeneas-generated theorem declarations as well as their source
-- specifications; they belong to this module's elaborated environment.
attribute [utf16_audit]
  utf16_offset.byte_offset_in_loop.spec.mvcgen_spec
  utf16_offset.byte_offset_in.spec.mvcgen_spec
  utf16_offset.byte_range_in.spec.mvcgen_spec

@[utf16_audit]
theorem model_byte_offset_in.proof.refines :
    model_byte_offset_in.obligation.refines := by
  intro boundaries utf16 hsorted
  unfold model_byte_offset_in utf16_offset.byte_offset_in
  have hwp :
      WP.spec
        (have high := boundaries.len;
          utf16_offset.byte_offset_in_loop boundaries utf16 0#usize high)
        (fun result => result = Teloxide.Utf16.byteOffset boundaries utf16) := by
    refine utf16_offset.byte_offset_in_loop.spec boundaries utf16
      0#usize boundaries.len hsorted ?_ ?_ ?_ ?_
    · simp
    · simp
    · intro i hi hlow
      exact False.elim (Nat.not_lt_zero i hlow)
    · intro i hi hhigh
      have hindex : boundaries.length ≤ i := by
        simpa [Slice.len_val] using hhigh
      exact False.elim (Nat.not_lt_of_ge hindex hi)
  have hresult := result_eq_ok_of_spec_eq hwp
  simpa [utf16_spec.byte_offset] using hresult

@[utf16_audit]
theorem model_byte_range_in.proof.refines :
    model_byte_range_in.obligation.refines := by
  intro boundaries offset length hsorted
  unfold model_byte_range_in
  have hwp :
      WP.spec
        (utf16_offset.byte_range_in boundaries offset length)
        (fun result => result = Teloxide.Utf16.byteRange boundaries offset length) :=
    utf16_offset.byte_range_in.spec boundaries offset length hsorted
  have hresult := result_eq_ok_of_spec_eq hwp
  simpa [utf16_spec.byte_range] using hresult

/-- The extracted range helper refines the mathematical scalar-boundary
    range contract. The representation predicate supplies the concrete
    Unicode boundary graph; all strict range errors are observed as `none`. -/
@[utf16_audit]
theorem model_byte_range_in.proof.refines_text
    (boundaries : Slice (Usize × Usize)) (offset length : Usize)
    (text : List Char)
    (hrepresented : Teloxide.Utf16.RepresentsTextBoundaries text boundaries) :
    model_byte_range_in boundaries offset length =
        ok (Teloxide.Utf16.byteRange boundaries offset length) ∧
      (Teloxide.Utf16.byteRange boundaries offset length).map
          (fun range => (range.1.val, range.2.val)) =
        Teloxide.Utf16.checkedRangeOption
          (Teloxide.Utf16.CheckedRange (Teloxide.Utf16.Boundaries text)
            Usize.max offset.val length.val) := by
  have hsorted := Teloxide.Utf16.representsTextBoundaries_strictlyIncreasing
    hrepresented
  constructor
  · exact model_byte_range_in.proof.refines boundaries offset length hsorted
  · rw [Teloxide.Utf16.byteRange_val_eq_checkedRangeOption, hrepresented]

/-- Compose the Aeneas refinement with the `Nat` representation bridge.

    `hrepresented` is deliberately explicit: Aeneas proves the lookup helper
    for arbitrary `Usize` tables, but does not prove that Rust's `str::chars`
    and `char::len_*` construction creates the Unicode boundary graph. -/
@[utf16_audit]
theorem model_byte_offset_in.proof.refines_text
    (boundaries : Slice (Usize × Usize)) (utf16 : Usize) (text : List Char)
    (hsorted : Teloxide.Utf16.strictlyIncreasing boundaries utf16)
    (hrepresented : Teloxide.Utf16.RepresentsTextBoundaries text boundaries) :
    model_byte_offset_in boundaries utf16 =
        ok (Teloxide.Utf16.byteOffset boundaries utf16) ∧
      (Teloxide.Utf16.byteOffset boundaries utf16).map
          (fun byte => byte.val) =
        Teloxide.Utf16.Lookup (Teloxide.Utf16.Boundaries text) utf16.val := by
  constructor
  · exact model_byte_offset_in.proof.refines boundaries utf16 hsorted
  · rw [Teloxide.Utf16.byteOffset_val_eq_lookup, hrepresented]

/-!
The actor policy is a small, pure portion of the Serde boundary. Aeneas
extracts the production selector and context-key function through the source
symlink; these refinements do not claim to prove Serde parsing or JSON output.
-/

unseal Result in
@[utf16_audit]
theorem model_select_actor_shape.proof.refines :
    model_select_actor_shape.obligation.refines := by
  intro user_present chat_present
  unfold teloxide_utf16_verification.model_select_actor_shape
  unfold teloxide_utf16_verification.wire_policy.select_actor_shape
  unfold nedobot_spec.actor_shape Handoff.NedoBotUnblock.actorShapeCode
  cases user_present <;> cases chat_present <;> simp

unseal Result in
@[utf16_audit]
theorem model_actor_wire_key.proof.refines :
    model_actor_wire_key.obligation.refines := by
  intro is_poll is_chat
  unfold teloxide_utf16_verification.model_actor_wire_key
  unfold teloxide_utf16_verification.wire_policy.actor_wire_key
  unfold nedobot_spec.actor_wire_key Handoff.NedoBotUnblock.actorWireKeyCode
  cases is_poll <;> cases is_chat <;> simp

end teloxide_utf16_verification
