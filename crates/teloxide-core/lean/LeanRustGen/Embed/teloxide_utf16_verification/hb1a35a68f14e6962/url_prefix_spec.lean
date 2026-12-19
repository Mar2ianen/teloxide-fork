import Aeneas
namespace url_prefix_spec

open Aeneas Aeneas.Std

-- Offsets refer to the first actual colon and first body delimiter.
-- An absent body delimiter uses the Rust adapter's sentinel.
def admits (colon firstDelimiter : Usize) : Bool :=
  decide (0 < colon.val ∧ colon.val < firstDelimiter.val)

end url_prefix_spec
