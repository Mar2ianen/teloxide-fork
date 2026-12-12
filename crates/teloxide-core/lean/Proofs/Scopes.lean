import Spec.Scopes
import LeanRustGen.Obligation.teloxide_storage_verification

open Aeneas Aeneas.Std Aeneas.Data.Coinductive Result WP

namespace teloxide_storage_verification

/-! Semantic characterization axioms for the external std functions the
extracted `scope_is_valid` relies on. These are the explicit trust
boundary: std behavior of `str::as_bytes` (identity on byte slices),
`RangeInclusive::contains` (interval membership), and
`u8::is_ascii_alphanumeric` (ASCII ranges). Everything else is proved. -/

axiom as_bytes_spec (s : Str) :
    core.str.Str.as_bytes s = ok s

axiom contains_usize_spec (ri : core.ops.range.RangeInclusive Std.Usize)
    (x : Std.Usize) :
    core.ops.range.RangeInclusive.contains core.cmp.PartialOrdUsize
        core.cmp.PartialOrdUsize core.cmp.PartialOrdUsize ri x =
      ok (decide (ri.start.val ≤ x.val ∧ x.val ≤ ri.«end».val ∧ ¬ri.exhausted))

axiom is_ascii_alphanumeric_spec (b : Std.U8) :
    core.num.U8.is_ascii_alphanumeric b =
      ok (decide ((48 ≤ b.val ∧ b.val ≤ 57) ∨ (65 ≤ b.val ∧ b.val ≤ 90) ∨
        (97 ≤ b.val ∧ b.val ≤ 122)))

unseal Result in
private theorem exists_ok_of_spec {α : Type} {m : Result α} {P : α → Prop}
    (h : WP.spec m P) : ∃ x, m = ok x ∧ P x := by
  have h' : DWP effectWP m (fun result _ => P result) () := h
  exact DWP.induction
    (P := fun tree _ => ∃ x, tree = ITree.ret x ∧ P x)
    (fun result state hresult => ⟨result, rfl, hresult⟩)
    (fun effect k state hwp => by
      cases effect with
      | fail e => simp at hwp)
    h'

/-- The extracted per-byte allowance computation equals the spec
predicate for the same byte. -/
private theorem allowed_eq (b : Std.U8) :
    (if decide ((48 ≤ b.val ∧ b.val ≤ 57) ∨ (65 ≤ b.val ∧ b.val ≤ 90) ∨
          (97 ≤ b.val ∧ b.val ≤ 122)) = true
     then ok true
     else if b = 95#u8 then ok true
     else if b = 45#u8 then ok true
     else if b = 46#u8 then ok true
     else if b = 58#u8 then ok true
     else ok false) =
      ok (TeloxideAuth.Scopes.allowedScopeByte b) := by
  unfold TeloxideAuth.Scopes.allowedScopeByte
  by_cases h1 : (48 ≤ b.val ∧ b.val ≤ 57) ∨ (65 ≤ b.val ∧ b.val ≤ 90) ∨
      (97 ≤ b.val ∧ b.val ≤ 122)
  · rcases h1 with h|h|h <;> simp [h]
  · by_cases h95 : b.val = 95 <;>
    by_cases h45 : b.val = 45 <;>
    by_cases h46 : b.val = 46 <;>
    by_cases h58 : b.val = 58 <;>
    simp [h1, h95, h45, h46, h58, UScalar.eq_equiv, beq_iff_eq, decide_eq_true_eq,
      Bool.or_eq_true, Bool.and_eq_true] <;>
    refine ⟨fun h48 => by omega, fun h65 => by omega, fun h97 => by omega⟩

/-- The extracted punctuation-byte computation equals the spec predicate. -/
private theorem punct_eq (b : Std.U8) :
    v2.scope_punct_byte b = ok (TeloxideAuth.Scopes.punctByte b) := by
  unfold v2.scope_punct_byte TeloxideAuth.Scopes.punctByte
  by_cases h95 : b.val = 95 <;>
  by_cases h45 : b.val = 45 <;>
  by_cases h46 : b.val = 46 <;>
  by_cases h58 : b.val = 58 <;>
  simp [h95, h45, h46, h58, UScalar.eq_equiv, beq_iff_eq, decide_eq_true_eq,
    Bool.or_eq_true, Bool.and_eq_true]

/-- The extracted byte loop computes the spec allowance over the suffix. -/
private theorem scope_is_valid_loop_eq :
    ∀ (n : Nat) (bytes : Slice Std.U8) (i : Std.Usize),
      bytes.val.length - i.val = n → i.val ≤ bytes.val.length →
      v2.scope_is_valid_loop bytes i =
        ok ((bytes.val.drop i.val).all TeloxideAuth.Scopes.allowedScopeByte) := by
  intro n
  induction n with
  | zero =>
    intro bytes i hn hi
    have hdrop : bytes.val.drop i.val = [] := by
      rw [List.drop_eq_nil_iff]; omega
    unfold v2.scope_is_valid_loop
    have hnotlt : ¬(i < Slice.len bytes) := by
      intro hlt'
      have hlt := (UScalar.lt_equiv i (Slice.len bytes)).mp hlt'
      rw [Slice.len_val] at hlt
      have hlen_eq : bytes.length = bytes.val.length := by
        simp [Slice.length, Slice.val]
      omega
    rw [if_neg hnotlt, hdrop]
    rfl
  | succ n ih =>
    intro bytes i hn hi
    have hlt : i.val < bytes.val.length := by omega
    have hlt' : i < Slice.len bytes := by
      simpa [Slice.len_val] using hlt
    have hb : Slice.index_usize bytes i = ok (bytes.val[i.val]'hlt) := by
      simp [Slice.index_usize, List.getElem?_eq_getElem, hlt]
    have h1val : (1#usize).val = 1 := rfl
    have hmax : i.val + (1#usize).val ≤ Std.Usize.max := by
      rw [h1val]
      have hbound := Slice.property bytes
      omega
    obtain ⟨j, hj, hjval⟩ :=
      exists_ok_of_spec (Usize.add_spec (x := i) (y := 1#usize) hmax)
    rw [h1val] at hjval
    have hloop := ih bytes j (by omega) (by omega)
    unfold v2.scope_is_valid_loop
    rw [if_pos hlt', hb]
    simp only [is_ascii_alphanumeric_spec, bind_ok]
    by_cases hallowed :
        TeloxideAuth.Scopes.allowedScopeByte (bytes.val[i.val]'hlt) = true
    · rw [allowed_eq, hallowed, hj]
      simp only [bind_ok, if_true]
      rw [hloop]
      congr 1
      have hcons : (bytes.val[i.val]'hlt) :: bytes.val.drop (i.val + 1) =
          bytes.val.drop i.val :=
        List.getElem_cons_drop hlt
      have hdropj : bytes.val.drop j.val = bytes.val.drop (i.val + 1) := by
        rw [hjval]
      rw [hdropj, ← hcons, List.all_cons, hallowed, Bool.true_and]
    · have hfalse :
          TeloxideAuth.Scopes.allowedScopeByte (bytes.val[i.val]'hlt) = false := by
        cases h : TeloxideAuth.Scopes.allowedScopeByte (bytes.val[i.val]'hlt) with
        | false => rfl
        | true => exact absurd h hallowed
      rw [allowed_eq, hfalse]
      simp only [bind_ok, Bool.false_eq_true, ite_false]
      have hcons : (bytes.val[i.val]'hlt) :: bytes.val.drop (i.val + 1) =
          bytes.val.drop i.val :=
        List.getElem_cons_drop hlt
      rw [← hcons, List.all_cons, hfalse, Bool.false_and]

private theorem h1val0 : (1#usize).val = 1 := rfl

unseal Result in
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

private theorem as_bytes_wp (s : Str) :
    WP.spec (core.str.Str.as_bytes s) (fun r => r = s) := by
  rw [as_bytes_spec]
  exact (spec_ok s).mpr rfl

private theorem contains_wp (ri : core.ops.range.RangeInclusive Std.Usize)
    (x : Std.Usize) :
    WP.spec (core.ops.range.RangeInclusive.contains core.cmp.PartialOrdUsize
        core.cmp.PartialOrdUsize core.cmp.PartialOrdUsize ri x)
      (fun r => r = decide (ri.start.val ≤ x.val ∧ x.val ≤ ri.«end».val ∧
        ¬ri.exhausted)) := by
  rw [contains_usize_spec]
  exact (spec_ok _).mpr rfl

private theorem new_wp (a b : Std.Usize) :
    WP.spec (core.ops.range.RangeInclusive.new a b)
      (fun r => r = ⟨a, b, false⟩) := by
  simp [core.ops.range.RangeInclusive.new, spec_ok]

private theorem loop_wp (bytes : Slice Std.U8) (i : Std.Usize)
    (hi : i.val ≤ bytes.val.length) :
    WP.spec (v2.scope_is_valid_loop bytes i)
      (fun r => r = (bytes.val.drop i.val).all
        TeloxideAuth.Scopes.allowedScopeByte) := by
  rw [scope_is_valid_loop_eq (bytes.val.length - i.val) bytes i rfl hi]
  exact (spec_ok _).mpr rfl

theorem model_scope_valid.proof.refines :
    model_scope_valid.obligation.refines := by
  intro s
  have hwp : WP.spec (model_scope_valid s)
      (fun r => r = scope_spec.scope_valid s) := by
    unfold model_scope_valid v2.scope_is_valid
    let* ⟨bytes, hbytes⟩ ← as_bytes_wp s
    let* ⟨ri, hri⟩ ← new_wp 1#usize 128#usize
    let* ⟨valid_len, hvalid_len⟩ ← contains_wp ri (Slice.len bytes)
    let* ⟨valid_chars, hvalid_chars⟩ ← loop_wp bytes 0#usize (by simp)
    let* ⟨bempty, hbempty⟩ ← core.slice.Slice.is_empty_spec bytes
    by_cases hempty : s.val = []
    · simp [hbytes, hempty, hri, hvalid_len, hvalid_chars, hbempty,
        scope_spec.scope_valid, TeloxideAuth.Scopes.scopeValid,
        TeloxideAuth.Scopes.firstOk, TeloxideAuth.Scopes.lastOk,
        core.slice.Slice.is_empty, Slice.len_val]
    · have hlen : 1 ≤ s.val.length := List.length_pos_of_ne_nil hempty
      have hlen_eq : s.length = s.val.length := by
        simp [Slice.length, Slice.val]
      have h0 : s.val[0]'(by omega) = s.val.head hempty := by
        rw [List.head_eq_getElem]
      have hlast : s.val[s.val.length - 1]'(by omega) = s.val.getLast hempty := by
        rw [List.getLast_eq_getElem]
      have hidx0 : Slice.index_usize s 0#usize = ok (s.val[0]'(by omega)) := by
        obtain ⟨x0, hx, hx0⟩ := exists_ok_of_spec
          (Slice.index_usize_spec s 0#usize (by
            have h0v : (0#usize).val = 0 := rfl
            change (0#usize).val < s.length
            omega))
        rw [hx, hx0]
        exact rfl
      have hsub : ∃ j : Std.Usize, Slice.len s - 1#usize = ok j ∧
          j.val = s.val.length - 1 := by
        have h1v : ((1#usize : Std.Usize) : Nat) = 1 := rfl
        have hspec := Usize.sub_spec (x := Slice.len s) (y := 1#usize) (by
          have hlen2 : (Slice.len s).val = s.val.length := Slice.len_val s
          omega)
        obtain ⟨j, hj, hjval⟩ := exists_ok_of_spec hspec
        refine ⟨j, hj, ?_⟩
        obtain ⟨hjval_eq, _⟩ := hjval
        have hlen2 : (Slice.len s).val = s.val.length :=
          (Slice.len_val s).trans hlen_eq
        simp only [Slice.len_val, h1v] at hjval_eq
        omega
      obtain ⟨j, hjsub, hjval⟩ := hsub
      have hidxlast : Slice.index_usize s j =
          ok (s.val[s.val.length - 1]'(by omega)) := by
        obtain ⟨x1, hx, hx1⟩ := exists_ok_of_spec
          (Slice.index_usize_spec s j (by omega))
        have hget : (s.val[j.val]'(by omega)) = s.val[s.val.length - 1]'(by omega) := by
          congr 1
        rw [hx, hx1, hget]
      have hhead : s.val.head? = some (s.val.head hempty) :=
        List.head?_eq_head hempty
      have hgetlast : s.val.getLast? = some (s.val.getLast hempty) :=
        List.getLast?_eq_getLast hempty
      simp [hbytes, hri, hvalid_len, hvalid_chars, hbempty, hempty, h0, hlast,
        hidx0, hjsub, hidxlast, punct_eq, hhead, hgetlast, scope_spec.scope_valid,
        TeloxideAuth.Scopes.scopeValid, TeloxideAuth.Scopes.firstOk,
        TeloxideAuth.Scopes.lastOk, core.slice.Slice.is_empty, Slice.len_val,
        hlen_eq]
      by_cases hlen1 : 1 ≤ s.val.length <;>
      by_cases hlen128 : s.val.length ≤ 128 <;>
      cases hallb : s.val.all TeloxideAuth.Scopes.allowedScopeByte <;>
      cases hfirst : TeloxideAuth.Scopes.punctByte (s.val.head hempty) <;>
      cases hlast : TeloxideAuth.Scopes.punctByte (s.val.getLast hempty) <;>
      simp [hlen1, hlen128, hallb, hfirst, hlast, ← List.all_eq_true]
  have hresult := result_eq_ok_of_spec_eq hwp
  simpa [scope_spec.scope_valid] using hresult

end teloxide_storage_verification
