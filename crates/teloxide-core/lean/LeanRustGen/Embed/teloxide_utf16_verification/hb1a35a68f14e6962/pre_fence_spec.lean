import Aeneas
namespace pre_fence_spec

open Aeneas Aeneas.Std

-- The MarkdownV2 closing fence has three graves and no line terminator.
def close_token : Array U8 3#usize :=
  Array.make 3#usize [96#u8, 96#u8, 96#u8]

end pre_fence_spec
