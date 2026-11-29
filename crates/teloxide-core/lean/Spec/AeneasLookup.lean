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
theorem byteOffset_val_eq_lookup
    (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Std.Usize) :
    (byteOffset boundaries utf16).map (fun byte => byte.val) =
      Lookup (natTable boundaries) utf16.val := by
  unfold byteOffset byteOffsetAt
  simp only [Lookup, natTable, List.find?_map, Function.comp_def]
  cases hfind : boundaries.val.find? (fun entry => entry.1.val = utf16.val) <;>
    simp

/-- A representation predicate connecting an Aeneas table with the abstract
    graph of Unicode scalar boundaries. Equality here includes every UTF-16
    and UTF-8 coordinate after the `Usize.val : Usize → Nat` projection. -/
def RepresentsTextBoundaries
    (s : List Char) (boundaries : Slice (Std.Usize × Std.Usize)) : Prop :=
  natTable boundaries = Boundaries s

/-- Under an explicit table representation, the Aeneas lookup result is the
    mathematical UTF-16/UTF-8 relation in both directions. -/
theorem byteOffset_refines_text
    {s : List Char} (boundaries : Slice (Std.Usize × Std.Usize))
    (utf16 : Std.Usize) (hrep : RepresentsTextBoundaries s boundaries)
    (byte : Nat) :
    (byteOffset boundaries utf16).map (fun b => b.val) = some byte ↔
      ByteOffset s utf16.val byte := by
  rw [byteOffset_val_eq_lookup, hrep]
  exact lookup_boundaries_eq_some_iff_byteOffset

end Teloxide.Utf16
