import Aeneas

/-!
Independent truth-table specification for the `CacheMe` invalidation policy.

The specification is intentionally written from the intended contract, not by
calling the extracted production function. `Applied` and `Indeterminate`
outcomes invalidate the cache; a dropped future invalidates only when it had
started and had not resolved. The Rust refinement proof links this file to the
source-extracted production helper.
-/

namespace Teloxide.CacheInvalidation

open Aeneas Aeneas.Std

def applied : U8 := 0#u8
def notApplied : U8 := 1#u8
def indeterminate : U8 := 2#u8

/-- The model's disposition input denotes one of the three real variants. -/
def validDisposition (disposition : U8) : Prop :=
  disposition = applied ∨ disposition = notApplied ∨ disposition = indeterminate

/-- A cached `getMe` result is stale after an applied mutation and after an
unknown outcome; only the proven-not-sent case keeps it. -/
def invalidates (disposition : U8) : Bool :=
  if disposition = applied then true
  else if disposition = indeterminate then true
  else false

/-- A drop invalidates only while the request was in flight. A future dropped
before its first poll never reached the wire; a resolved future already
applied the `Ready` branch policy. -/
def dropDisposition (started resolved : Bool) : U8 :=
  if started then
    if resolved then notApplied else indeterminate
  else
    notApplied

end Teloxide.CacheInvalidation
