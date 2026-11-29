import Aeneas
import Spec.Utf16

/-!
  Aeneas-facing specification for the production binary-search helper.

  The Unicode boundary table is built from `str::chars` and the Rust `char`
  length methods. Those standard-library operations are outside this model;
  this module instead specifies the helper for every strictly increasing
  boundary table. The construction of such a table remains a separately
  tested trust boundary.
-/

open Aeneas Aeneas.Std

namespace Teloxide.Utf16

/-- The table's UTF-16 coordinates are strictly increasing. -/
def strictlyIncreasing
    (boundaries : Slice (Std.Usize × Std.Usize)) (_utf16 : Std.Usize) : Prop :=
  boundaries.val.Pairwise fun left right => left.1.val < right.1.val

/-- Range refinement requires the same ordering invariant as offset lookup. -/
def strictlyIncreasingRange
    (boundaries : Slice (Std.Usize × Std.Usize))
    (offset _length : Std.Usize) : Prop :=
  strictlyIncreasing boundaries offset

/-- Declarative exact lookup by a mathematical UTF-16 coordinate. -/
def byteOffsetAt (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Nat) :
    Option Std.Usize :=
  match boundaries.val.find? fun boundary => boundary.1.val = utf16 with
  | some boundary => some boundary.2
  | none => none

/-- Declarative exact lookup by UTF-16 coordinate. -/
def byteOffset (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Std.Usize) :
    Option Std.Usize :=
  byteOffsetAt boundaries utf16.val

/-- Lookup both endpoints of a non-empty range after checked Usize addition. -/
def byteRange (boundaries : Slice (Std.Usize × Std.Usize))
    (offset length : Std.Usize) : Option (Std.Usize × Std.Usize) :=
  if length = 0#usize then
    none
  else if Std.Usize.max < offset.val + length.val then
    none
  else
    match byteOffset boundaries offset,
        byteOffsetAt boundaries (offset.val + length.val) with
    | some start, some stop => some (start, stop)
    | _, _ => none

/-- The Aeneas table viewed through the mathematical `Nat` representation. -/
def natTable (boundaries : Slice (Std.Usize × Std.Usize)) : List (Nat × Nat) :=
  boundaries.val.map fun boundary => (boundary.1.val, boundary.2.val)

/-- Projecting Aeneas `Usize`s to `Nat` commutes with exact table lookup. -/
@[utf16_audit]
theorem byteOffset_val_eq_lookup
    (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Std.Usize) :
    (byteOffset boundaries utf16).map (fun byte => byte.val) =
      Lookup (natTable boundaries) utf16.val := by
  unfold byteOffset byteOffsetAt
  simp only [Lookup, natTable, List.find?_map, Function.comp_def]
  cases hfind : boundaries.val.find? (fun entry => entry.1.val = utf16.val) <;>
    simp

/-- A natural-number endpoint lookup agrees with `Lookup` on the projected
    Aeneas table. -/
@[utf16_audit]
theorem byteOffsetAt_eq_lookup
    (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Nat) :
    (byteOffsetAt boundaries utf16).map (fun byte => byte.val) =
      Lookup (natTable boundaries) utf16 := by
  unfold byteOffsetAt Lookup natTable
  simp only [List.find?_map, Function.comp_def]
  cases hfind : boundaries.val.find?
      (fun entry => entry.1.val = utf16) <;> simp

/-- A representation predicate connecting an Aeneas table with the abstract
    graph of Unicode scalar boundaries. Equality here includes every UTF-16
    and UTF-8 coordinate after the `Usize.val : Usize → Nat` projection. -/
def RepresentsTextBoundaries
    (s : List Char) (boundaries : Slice (Std.Usize × Std.Usize)) : Prop :=
  natTable boundaries = Boundaries s

/-- Under an explicit table representation, the Aeneas lookup result is the
    mathematical UTF-16/UTF-8 relation in both directions. -/
@[utf16_audit]
theorem byteOffset_refines_text
    {s : List Char} (boundaries : Slice (Std.Usize × Std.Usize))
    (utf16 : Std.Usize) (hrep : RepresentsTextBoundaries s boundaries)
    (byte : Nat) :
    (byteOffset boundaries utf16).map (fun b => b.val) = some byte ↔
      ByteOffset s utf16.val byte := by
  rw [byteOffset_val_eq_lookup, hrep]
  exact lookup_boundaries_eq_some_iff_byteOffset

/-- A table representing the scalar-prefix graph is ordered as required by
    both extracted binary searches. -/
@[utf16_audit]
theorem representsTextBoundaries_strictlyIncreasing
    {s : List Char} {boundaries : Slice (Std.Usize × Std.Usize)}
    (hrep : RepresentsTextBoundaries s boundaries) :
    strictlyIncreasing boundaries 0#usize := by
  unfold RepresentsTextBoundaries natTable at hrep
  unfold strictlyIncreasing
  have hsorted := boundaries_sorted s
  unfold SortedByFst at hsorted
  rw [← hrep] at hsorted
  change List.Pairwise
    (fun left right : Std.Usize × Std.Usize => left.1.val < right.1.val)
    boundaries.val
  exact
    (List.pairwise_map
      (f := fun boundary : Std.Usize × Std.Usize =>
        (boundary.1.val, boundary.2.val))
      (R := fun left right : Nat × Nat => left.1 < right.1)
      (l := boundaries.val)).mp hsorted

/-- `none` is the observable result of every strict range classification
    error; successful results retain their mathematical UTF-8 endpoints. -/
def checkedRangeOption (result : Except RangeError (Nat × Nat)) :
    Option (Nat × Nat) :=
  match result with
  | .ok range => some range
  | .error _ => none

/-- Projecting the executable Usize range model to natural coordinates is
    exactly `CheckedRange` with all classifications mapped to `none`. -/
@[utf16_audit]
theorem byteRange_val_eq_checkedRangeOption
    (boundaries : Slice (Std.Usize × Std.Usize))
    (offset length : Std.Usize) :
    (byteRange boundaries offset length).map
        (fun range => (range.1.val, range.2.val)) =
      checkedRangeOption
        (CheckedRange (natTable boundaries) Std.Usize.max offset.val length.val) := by
  by_cases hzero : length = 0#usize
  · simp [byteRange, CheckedRange, checkedRangeOption, hzero]
  · have hnonzero_val : length.val ≠ 0 := by
      intro hval
      apply hzero
      cases length with
      | mk bits =>
        have hbits : bits.toNat = 0 := by
          simpa [UScalar.val] using hval
        have hbits_zero : bits = 0 := BitVec.eq_of_toNat_eq hbits
        subst bits
        rfl
    by_cases hoverflow : Std.Usize.max < offset.val + length.val
    · simp [byteRange, CheckedRange, checkedRangeOption, hzero, hnonzero_val,
        hoverflow]
    · cases hstart : byteOffset boundaries offset <;>
        cases hstop : byteOffsetAt boundaries (offset.val + length.val) <;>
        all_goals
          have hstart_lookup :=
            (byteOffset_val_eq_lookup boundaries offset).symm
          rw [hstart] at hstart_lookup
          simp at hstart_lookup
          have hstop_lookup :=
            (byteOffsetAt_eq_lookup boundaries (offset.val + length.val)).symm
          rw [hstop] at hstop_lookup
          simp at hstop_lookup
          simp [byteRange, CheckedRange, checkedRangeOption, hzero, hnonzero_val,
            hoverflow, hstart, hstop, hstart_lookup, hstop_lookup]

end Teloxide.Utf16
