import Std
import Spec.AxiomAudit

namespace Teloxide.MultipartOccurrence

/-- Inputs are the remaining capacity of the fixed-size name table and
    equality with a canonical already-seen attachment name. -/
def keeps (hasCapacity seen : Bool) : Bool := hasCapacity && !seen

/-- Propagate the first duplicate or capacity failure without accepting more
    names. Canonical string equality is evaluated before this policy. -/
def accepts (capacity : Nat) (seen pending : List String) : Bool :=
  match pending with
  | [] => true
  | current :: rest =>
    keeps (seen.length < capacity) (seen.contains current) &&
      accepts capacity (current :: seen) rest

@[utf16_audit]
theorem keeps_iff_capacity_and_new (hasCapacity seen : Bool) :
    keeps hasCapacity seen = true ↔ hasCapacity = true ∧ seen = false := by
  cases hasCapacity <;> cases seen <;> decide

@[utf16_audit]
theorem collision_rebinds (capacity : Nat) (seen rest : List String) (name : String)
    (collision : name ∈ seen) :
    accepts capacity seen (name :: rest) = false := by
  simp [accepts, keeps, collision]

@[utf16_audit]
theorem overflow_rebinds (capacity : Nat) (seen rest : List String) (name : String)
    (full : capacity ≤ seen.length) :
    accepts capacity seen (name :: rest) = false := by
  simp [accepts, keeps, Nat.not_lt_of_ge full]

@[utf16_audit]
theorem keep_only_distinct (capacity : Nat) (seen pending : List String)
    (distinct : seen.Nodup) (kept : accepts capacity seen pending = true) :
    (pending.reverse ++ seen).Nodup := by
  induction pending generalizing seen with
  | nil => simpa
  | cons name rest ih =>
    simp only [accepts, Bool.and_eq_true, keeps_iff_capacity_and_new] at kept
    have absent : name ∉ seen := fun member =>
      Bool.noConfusion (kept.1.2.symm.trans (List.contains_iff_mem.mpr member))
    simpa [List.reverse_cons, List.append_assoc] using
      ih (name :: seen) (List.nodup_cons.mpr ⟨absent, distinct⟩) kept.2

/-- The modeled replacement name has the same literal prefix and decimal
    ordinal as the public wire fixture. This does not model Rust formatting. -/
def occurrenceName (ordinal : Nat) : String := "file-" ++ ordinal.repr

@[utf16_audit]
theorem rebound_names_injective (first second : Nat)
    (same : occurrenceName first = occurrenceName second) : first = second := by
  have chars := congrArg String.toList same
  simp only [occurrenceName, String.toList_append, Nat.toList_repr] at chars
  have digits : Nat.toDigits 10 first = Nat.toDigits 10 second :=
    List.append_inj_right chars rfl
  simpa only [Nat.ofDigitChars_ten_toDigits] using
    congrArg (fun ds => Nat.ofDigitChars 10 ds 0) digits

end Teloxide.MultipartOccurrence
