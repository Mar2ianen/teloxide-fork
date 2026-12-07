import Aeneas
namespace multipart_policy_spec

open Aeneas Aeneas.Std

-- The canonical JSON encoding of an object with no members is exactly the
-- two braces, with neither whitespace nor any preceding or following bytes.
def empty_object_bytes : Array U8 2#usize :=
  Array.make 2#usize [123#u8, 125#u8]

end multipart_policy_spec
