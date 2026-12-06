import Spec.GetOrDefault
namespace get_or_default_spec

open Aeneas Aeneas.Std

/- The store/return policy lives in `Teloxide.GetOrDefault.freshPolicy`
   (Spec/GetOrDefault.lean). This wrapper bridges the independent spec to
   the extracted u64 model representation. -/
def freshPolicy (fresh : Std.U64) : Std.U64 × Std.U64 :=
  (fresh, fresh)

end get_or_default_spec
