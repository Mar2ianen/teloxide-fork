import Aeneas
namespace message_link_spec

open Aeneas Aeneas.Std

def ordinary (id : I32) (ephemeral receiver : Bool) : Bool :=
  match ephemeral, receiver with
  | false, false => decide (0#i32 < id)
  | _, _ => false

end message_link_spec
