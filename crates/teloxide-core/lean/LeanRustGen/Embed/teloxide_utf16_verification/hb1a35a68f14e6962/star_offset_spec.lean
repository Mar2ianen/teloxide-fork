import Aeneas
namespace star_offset_spec

open Aeneas Aeneas.Std

def advance (offset : U32) (pageLen : Usize) : Option U32 :=
  let total := offset.val + pageLen.val
  if bounded : total < 2 ^ 32 then
    some (U32.ofNatCore total bounded)
  else
    none

end star_offset_spec
