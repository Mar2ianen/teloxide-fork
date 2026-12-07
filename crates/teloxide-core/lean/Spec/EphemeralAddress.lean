import Aeneas

/-! The wire addressing rule. The optional block is not equivalent to an
    empty block. An explicit receiver takes precedence over a callback.
    This classifies addressing, not whether a request is valid or how it is sent. -/
namespace Teloxide.EphemeralAddress

open Aeneas Aeneas.Std

def code (address : Option (Bool × Bool)) : U8 :=
  match address with
  | none => 0#u8
  | some (receiver, callback) =>
    if receiver then 3#u8 else if callback then 2#u8 else 1#u8

end Teloxide.EphemeralAddress
