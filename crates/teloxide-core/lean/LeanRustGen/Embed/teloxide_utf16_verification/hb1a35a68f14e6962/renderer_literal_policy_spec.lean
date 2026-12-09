import Aeneas
namespace renderer_literal_policy_spec

open Aeneas Aeneas.Std

def markdown_reserved (scalar : Std.U32) : Bool :=
  ([92#u32, 95#u32, 42#u32, 91#u32, 93#u32, 40#u32, 41#u32, 126#u32, 96#u32,
    62#u32, 35#u32, 43#u32, 45#u32, 61#u32, 124#u32, 123#u32, 125#u32, 46#u32,
    33#u32] : List Std.U32).contains scalar

def html_escape_kind (scalar : Std.U32) : Std.U8 :=
  if scalar = 38#u32 then 38#u8
  else if scalar = 60#u32 then 60#u8
  else if scalar = 62#u32 then 62#u8
  else 0#u8

end renderer_literal_policy_spec
