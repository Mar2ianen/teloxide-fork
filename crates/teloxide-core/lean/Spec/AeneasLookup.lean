import Aeneas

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

/-- Declarative exact lookup by UTF-16 coordinate. -/
def byteOffset (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Std.Usize) :
    Option Std.Usize :=
  match boundaries.val.find? fun boundary => boundary.1.val = utf16.val with
  | some boundary => some boundary.2
  | none => none

end Teloxide.Utf16
