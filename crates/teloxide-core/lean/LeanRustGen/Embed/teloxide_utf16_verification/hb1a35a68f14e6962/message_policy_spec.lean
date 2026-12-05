import Spec.MessagePolicy
namespace message_policy_spec

open Aeneas Aeneas.Std

def classify_discriminators (discriminators : Slice Std.U8) : Std.U8 :=
  Teloxide.MessagePolicy.classifyDiscriminators discriminators.val

def field_is_owned (selected field : Std.U8) : Bool :=
  Teloxide.MessagePolicy.fieldIsOwned selected field

def discriminator_slot (buffer_len count : Std.Usize) : Option Std.Usize :=
  Teloxide.MessagePolicy.discriminatorSlot buffer_len count

end message_policy_spec
