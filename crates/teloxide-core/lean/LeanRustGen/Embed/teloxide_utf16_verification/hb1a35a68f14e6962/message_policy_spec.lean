import Spec.MessagePolicy
namespace message_policy_spec

open Aeneas Aeneas.Std

def classify_discriminators (discriminators : Slice Std.U8) : Std.U8 :=
  Teloxide.MessagePolicy.classifyDiscriminators discriminators.val

def field_is_owned (selected field : Std.U8) : Bool :=
  Teloxide.MessagePolicy.fieldIsOwned selected field

end message_policy_spec
