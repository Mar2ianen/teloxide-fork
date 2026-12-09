import Aeneas
namespace sqlite_path_spec

open Aeneas Aeneas.Std

def classify (path : Slice U8) : U8 :=
  if path.val = [58#u8, 109#u8, 101#u8, 109#u8, 111#u8, 114#u8, 121#u8, 58#u8]
  then 0#u8
  else if path.val.take 5 = [102#u8, 105#u8, 108#u8, 101#u8, 58#u8]
  then 1#u8
  else 2#u8

end sqlite_path_spec
