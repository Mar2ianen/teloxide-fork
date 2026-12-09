import Spec.MarkdownSeparator
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Aeneas.Data.Coinductive Result WP

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_markdown_italic_needs_separator.proof.refines :
    model_markdown_italic_needs_separator.obligation.refines := by
  intro bytes
  unfold model_markdown_italic_needs_separator markdown_separator_policy.italic_needs_separator
    markdown_separator_spec.italic_needs_separator Teloxide.MarkdownSeparator.italicNeedsSeparator
  generalize he : bytes.val = input
  have hlen : (Slice.len bytes).val = input.length := by simpa [Slice.length] using congrArg List.length he
  cases input with
  | nil => simp [UScalar.le_equiv, hlen]
  | cons first tail =>
    cases tail with
    | nil => simp [UScalar.le_equiv, hlen]
    | cons second tail =>
      by_cases hfirst : first = 95#u8 <;>
        by_cases hsecond : second = 95#u8 <;>
        simp [Slice.index_usize, UScalar.le_equiv, he, hlen, hfirst, hsecond]


unseal Result in
@[utf16_audit]
private theorem result_eq_ok_of_separator_spec {α : Type} {m : Result α} {value : α}
    (h : WP.spec m (fun result => result = value)) : m = ok value := by
  have h' : DWP effectWP m (fun result _ => result = value) () := h
  exact DWP.induction
    (P := fun tree _ => tree = ITree.ret value)
    (fun result _ hresult => by cases hresult; rfl)
    (fun effect _ _ hwp => by cases effect with | fail e => simp at hwp)
    h'

@[utf16_audit]
private theorem reverse_take_succ {l : List U8} {n : Nat} (h : n < l.length) :
    (l.take (n + 1)).reverse = l[n] :: (l.take n).reverse := by
  induction n generalizing l with
  | zero =>
    cases l with
    | nil => simp at h
    | cons x l => simp
  | succ n ih =>
    cases l with
    | nil => simp at h
    | cons x l =>
      have h' : n < l.length := by simpa using h
      simpa [List.reverse_cons] using congrArg (· ++ [x]) (ih h')

private def oddSlashes (rev : List U8) : Bool :=
  (rev.takeWhile (· == 92#u8)).length % 2 == 1

@[utf16_audit]
private theorem odd_slash_cons (xs : List U8) :
    oddSlashes (92#u8 :: xs) = !oddSlashes xs := by
  unfold oddSlashes
  simp only [List.takeWhile_cons, beq_self_eq_true, ite_true, List.length_cons]
  let n := (xs.takeWhile (· == 92#u8)).length
  change ((n + 1) % 2 == 1) = !(n % 2 == 1)
  have h : (n + 1) % 2 = 1 - n % 2 := by omega
  rw [h]
  have hmod : n % 2 = 0 ∨ n % 2 = 1 := by omega
  rcases hmod with h | h <;> simp [h]

@[utf16_audit]
private theorem odd_non_slash_cons (xs : List U8) (byte : U8) (h : byte ≠ 92#u8) :
    oddSlashes (byte :: xs) = false := by
  simp [oddSlashes, h]

unseal Result in
@[step, utf16_audit]
theorem markdown_separator_policy.underline_needs_separator_loop.spec
    (bytes : Slice U8) (odd : Bool) (remaining : Usize)
    (hbound : remaining.val ≤ bytes.length) :
    markdown_separator_policy.underline_needs_separator_loop bytes odd remaining
      ⦃ result => result = (Bool.xor odd (oddSlashes (bytes.val.take remaining.val).reverse)) ⦄ := by
  unfold markdown_separator_policy.underline_needs_separator_loop
  by_cases hrem : remaining > 0#usize
  · simp [hrem]
    let* ⟨index, hindex, _⟩ ← Usize.sub_spec
    have hpos : 0 < remaining.val := (UScalar.lt_equiv _ _).mp hrem
    have hsucc : index.val + 1 = remaining.val := by rw [hindex]; omega
    have hidxBound : index.val < bytes.length := by omega
    let* ⟨byte, hbyte⟩ ← Slice.index_usize_spec bytes index hidxBound
    have hrev : (bytes.val.take remaining.val).reverse =
        byte :: (bytes.val.take index.val).reverse := by
      rw [← hsucc, reverse_take_succ hidxBound, ← hbyte]
    by_cases hslash : byte = 92#u8
    · simp [hslash]
      let* ⟨result, hresult⟩ ← markdown_separator_policy.underline_needs_separator_loop.spec
        bytes (!odd) index (by omega)
      rw [hresult, hrev, hslash, odd_slash_cons]
      cases odd <;> cases oddSlashes (bytes.val.take index.val).reverse <;> rfl
    · simp [hslash, hrev, odd_non_slash_cons _ _ hslash]
  · have hzero : remaining.val = 0 := by
      apply Nat.eq_zero_of_not_pos
      intro hp
      exact hrem ((UScalar.lt_equiv _ _).mpr hp)
    simp [hrem, hzero, oddSlashes]
termination_by remaining.val
decreasing_by scalar_decr_tac

attribute [utf16_audit]
  markdown_separator_policy.underline_needs_separator_loop.spec.mvcgen_spec

unseal Result in
@[utf16_audit]
theorem model_markdown_underline_needs_separator.proof.refines :
    model_markdown_underline_needs_separator.obligation.refines := by
  intro bytes
  apply result_eq_ok_of_separator_spec
  unfold model_markdown_underline_needs_separator markdown_separator_policy.underline_needs_separator
  by_cases hlen : Slice.len bytes = 0#usize
  · have hzero : bytes.val.length = 0 := by
      simpa [Slice.length] using congrArg UScalar.val hlen
    have hn : bytes.val = [] := List.eq_nil_of_length_eq_zero hzero
    simp [hlen, hn, markdown_separator_spec.underline_needs_separator,
      Teloxide.MarkdownSeparator.underlineNeedsSeparator]
  · have hpos : 0 < bytes.length := by
      apply Nat.pos_of_ne_zero
      intro hn
      apply hlen
      apply UScalar.eq_of_val_eq
      simpa using hn
    simp [hlen]
    let* ⟨index, hindex, _⟩ ← Usize.sub_spec
    have hsucc : index.val + 1 = bytes.length := by rw [hindex, Slice.len_val]; omega
    have hidxBound : index.val < bytes.length := by omega
    let* ⟨byte, hbyte⟩ ← Slice.index_usize_spec bytes index hidxBound
    have hrev : bytes.val.reverse = byte :: (bytes.val.take index.val).reverse := by
      calc
        bytes.val.reverse = (bytes.val.take (index.val + 1)).reverse := by
          rw [hsucc]; simp [Slice.length]
        _ = _ := by rw [reverse_take_succ hidxBound, ← hbyte]
    by_cases hunder : byte = 95#u8
    · simp [hunder]
      let* ⟨odd, hodd⟩ ← markdown_separator_policy.underline_needs_separator_loop.spec
        bytes false index (by omega)
      simp [hodd, hrev, hunder, markdown_separator_spec.underline_needs_separator,
        Teloxide.MarkdownSeparator.underlineNeedsSeparator, oddSlashes]
      let n := ((bytes.val.take index.val).reverse.takeWhile (· == 92#u8)).length
      change (n % 2 == 1) = (!(n % 2 == 0))
      have hmod : n % 2 = 0 ∨ n % 2 = 1 := by omega
      rcases hmod with h | h <;> simp [h]
    · have hval : byte.val ≠ 95 := by
        intro h
        apply hunder
        apply UScalar.eq_of_val_eq
        simpa using h
      have hbool : (byte == 95#u8) = false := beq_eq_false_iff_ne.mpr hunder
      simp [hval, hbool, hrev, markdown_separator_spec.underline_needs_separator,
        Teloxide.MarkdownSeparator.underlineNeedsSeparator]

end teloxide_utf16_verification
