import Aeneas
namespace inaccessible_message_spec

open Aeneas Aeneas.Std

-- Telegram marks a deleted or otherwise inaccessible message with date 0.
def is_inaccessible (timestamp : I64) : Bool := timestamp = 0#i64

end inaccessible_message_spec
