import Aeneas
namespace custom_emoji_spec

open Aeneas Aeneas.Std

-- The MarkdownV2 custom emoji opener is exclamation mark followed by left bracket.
def open_token : Array U8 2#usize :=
  Array.make 2#usize [33#u8, 91#u8]

end custom_emoji_spec
