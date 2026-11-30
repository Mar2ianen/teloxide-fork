import Spec.NedoBotUnblock
namespace nedobot_spec

open Aeneas Aeneas.Std

def actor_shape (user_present chat_present : Bool) : U8 :=
  Handoff.NedoBotUnblock.actorShapeCode user_present chat_present

def actor_wire_key (is_poll is_chat : Bool) : U8 :=
  Handoff.NedoBotUnblock.actorWireKeyCode is_poll is_chat

end nedobot_spec
