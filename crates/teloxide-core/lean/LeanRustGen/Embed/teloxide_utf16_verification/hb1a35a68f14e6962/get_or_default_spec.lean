import Spec.GetOrDefault
import LeanRustGen.Model.teloxide_utf16_verification.Types
namespace get_or_default_spec

open Aeneas Aeneas.Std

/- The generic decision semantics live in `Teloxide.GetOrDefault.resolve`
   (Spec/GetOrDefault.lean). This wrapper bridges the independent spec to
   the extracted u64 model representation. -/
def resolve (existing : Option Std.U64) (fresh : Std.U64) :
    teloxide_utf16_verification.Decision :=
  match existing with
  | some a => .Existing a
  | none => .Fresh fresh

end get_or_default_spec
