import Spec.GetOrDefault
namespace get_or_default_spec

open Aeneas Aeneas.Std

/- The store/return policy lives in `Teloxide.GetOrDefault.freshPolicy`
   (Spec/GetOrDefault.lean). This wrapper DELEGATES to that canonical
   definition (α instantiated to the extracted u64 model type) instead
   of restating its body, so the refinement obligation below depends on
   the exact canonical spec: a change to the independent spec changes
   this wrapper and invalidates the refinement. -/
def freshPolicy (fresh : Std.U64) : Std.U64 × Std.U64 :=
  Teloxide.GetOrDefault.freshPolicy (α := Std.U64) fresh

end get_or_default_spec
