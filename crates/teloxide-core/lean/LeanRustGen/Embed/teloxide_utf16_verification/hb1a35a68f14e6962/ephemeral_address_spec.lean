import Spec.EphemeralAddress
namespace ephemeral_address_spec

open Aeneas Aeneas.Std

def address_code (address : Option (Bool × Bool)) : Std.U8 :=
  Teloxide.EphemeralAddress.code address

end ephemeral_address_spec
