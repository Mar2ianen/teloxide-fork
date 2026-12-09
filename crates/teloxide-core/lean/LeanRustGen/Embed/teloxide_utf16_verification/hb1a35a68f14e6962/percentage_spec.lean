import Aeneas
namespace percentage_spec

open Aeneas Aeneas.Std

-- A percentage is exactly a byte in 0..=100; all other bytes are rejected.
def checked_value (value : U8) : Option U8 :=
  if value ≤ 100#u8 then some value else none

end percentage_spec
