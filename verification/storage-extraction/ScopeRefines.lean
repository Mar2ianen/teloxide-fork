import LeanRustGen.Obligation.teloxide_storage_verification

open Aeneas Aeneas.Std Aeneas.Data.Coinductive Result WP

namespace teloxide_storage_verification
open production.scope_validity scope_spec

unseal Result in
private theorem exists_ok_scope {α : Type} {m : Result α} {P : α → Prop}
    (h : WP.spec m P) : ∃ x, m = ok x ∧ P x := by
  have h' : DWP effectWP m (fun result _ => P result) () := h
  exact DWP.induction
    (P := fun tree _ => ∃ x, tree = ITree.ret x ∧ P x)
    (fun result state hresult => ⟨result, rfl, hresult⟩)
    (fun effect k state hwp => by cases effect with | fail e => simp at hwp) h'

private theorem ascii_eq (b : U8) : ascii_alphanumeric b = ok (asciiAlnum b) := by
  unfold ascii_alphanumeric asciiAlnum
  have c48 : (48#u8).val = 48 := rfl
  have c57 : (57#u8).val = 57 := rfl
  have c65 : (65#u8).val = 65 := rfl
  have c90 : (90#u8).val = 90 := rfl
  have c97 : (97#u8).val = 97 := rfl
  have c122 : (122#u8).val = 122 := rfl
  simp only [UScalar.le_equiv, c48, c57, c65, c90, c97, c122]
  repeat' first | split
  all_goals
    congr 1
    apply Bool.eq_iff_iff.mpr
    simp
    omega

@[local simp] private theorem byte_45_val : (UScalar.mk (45#8) : U8).val = 45 := rfl
@[local simp] private theorem byte_46_val : (UScalar.mk (46#8) : U8).val = 46 := rfl
@[local simp] private theorem byte_58_val : (UScalar.mk (58#8) : U8).val = 58 := rfl
@[local simp] private theorem byte_95_val : (UScalar.mk (95#8) : U8).val = 95 := rfl

private theorem scope_loop_eq :
    ∀ (n : Nat) (bytes : Slice U8) (i : Usize),
      bytes.val.length - i.val = n → i.val ≤ bytes.val.length →
      scope_bytes_are_valid_loop bytes (Slice.len bytes) i =
        ok ((bytes.val.drop i.val).all (fun b => asciiAlnum b || punctuation b)) := by
  intro n
  induction n with
  | zero =>
    intro bytes i hn hi
    have hdrop : bytes.val.drop i.val = [] := by rw [List.drop_eq_nil_iff]; omega
    unfold scope_bytes_are_valid_loop
    have hnotlt : ¬(i < Slice.len bytes) := by
      simp only [UScalar.lt_equiv, Slice.len_val, Slice.length]; omega
    rw [ite_eq_right hnotlt, hdrop]
    rfl
  | succ n ih =>
    intro bytes i hn hi
    have hlt : i.val < bytes.val.length := by omega
    have hlt' : i < Slice.len bytes := by simpa [UScalar.lt_equiv, Slice.len_val] using hlt
    have hb : Slice.index_usize bytes i = ok (bytes.val[i.val]'hlt) := by
      simp [Slice.index_usize, hlt]
    have h1val : (1#usize).val = 1 := rfl
    have hmax : i.val + (1#usize).val ≤ Usize.max := by
      rw [h1val]
      have hbound := Slice.length_ineq bytes
      omega
    obtain ⟨j, hj, hjval⟩ :=
      exists_ok_scope (Usize.add_spec (x := i) (y := 1#usize) hmax)
    rw [h1val] at hjval
    have hloop := ih bytes j (by omega) (by omega)
    have hcons : (bytes.val[i.val]'hlt) :: bytes.val.drop (i.val + 1) =
        bytes.val.drop i.val := List.getElem_cons_drop hlt
    unfold scope_bytes_are_valid_loop
    rw [ite_eq_left hlt', hb]
    simp only [bind_ok, ascii_eq]
    rw [← hcons, List.all_cons, ← hjval]
    cases ha : asciiAlnum (bytes.val[i.val]'hlt)
    · simp only [Bool.false_eq_true, ite_false, Bool.false_or]
      split <;> simp_all [punctuation, List.contains_eq_mem, UScalar.eq_equiv]
    · simp [hj, hloop]

/-- The kernel checks the exact Aeneas obligation for the shipped bytes predicate. -/
theorem model_scope_bytes_valid.proof.refines :
    model_scope_bytes_valid.obligation.refines := by
  intro bytes
  unfold model_scope_bytes_valid production.model_scope_bytes_valid scope_bytes_are_valid scope_valid
  have hlen := Slice.len_val bytes
  have hzero : (0#usize).val = 0 := rfl
  have h128 : (128#usize).val = 128 := rfl
  have hone : (1#usize).val = 1 := rfl
  simp only [UScalar.eq_equiv, UScalar.lt_equiv, hlen, hzero, h128]
  by_cases hempty : bytes.val.length = 0
  · simp [hempty]
  by_cases hlarge : 128 < bytes.val.length
  · have hnot : ¬bytes.val.length ≤ 128 := by omega
    simp [hempty, hlarge, hnot]
  have hlow : 1 ≤ bytes.val.length := by omega
  have hhigh : bytes.val.length ≤ 128 := by omega
  have hfirst : 0 < bytes.val.length := by omega
  have hb : Slice.index_usize bytes 0#usize = ok (bytes.val[0]'hfirst) := by
    simp [Slice.index_usize, hzero, hfirst]
  have hsub : (1#usize).val ≤ (Slice.len bytes).val := by simpa [hlen, hone] using hlow
  obtain ⟨j, hj, hjval⟩ :=
    exists_ok_scope (Usize.sub_spec (x := Slice.len bytes) (y := 1#usize) hsub)
  have hjv := hjval.1
  rw [hlen, hone] at hjv
  have hlast : bytes.val.length - 1 < bytes.val.length := by omega
  have hc : Slice.index_usize bytes j = ok (bytes.val[bytes.val.length - 1]'hlast) := by
    simp [Slice.index_usize, hjv, hlast]
  have hloop := scope_loop_eq bytes.val.length bytes 0#usize (by simp [hzero]) (by simp [hzero])
  rw [hzero, List.drop_zero] at hloop
  simp only [ite_eq_right hempty, ite_eq_right hlarge, hb, bind_ok, ascii_eq,
    List.head?_eq_getElem?, List.getLast?_eq_getElem?,
    List.getElem?_eq_getElem hfirst, List.getElem?_eq_getElem hlast, Option.any_some]
  cases ha : asciiAlnum (bytes.val[0]'hfirst) <;>
    cases hc' : asciiAlnum (bytes.val[bytes.val.length - 1]'hlast) <;>
    simp [hj, hc, hc', bind_ok, hloop, hlow, hhigh]

#print axioms model_scope_bytes_valid.proof.refines

end teloxide_storage_verification
