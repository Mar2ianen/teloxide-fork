import Spec.AeneasLookup
namespace utf16_spec

open Aeneas Aeneas.Std

def byte_offset
    (boundaries : Slice (Std.Usize × Std.Usize)) (utf16 : Std.Usize) :
    Option Std.Usize :=
  Teloxide.Utf16.byteOffset boundaries utf16

end utf16_spec
