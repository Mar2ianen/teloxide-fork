import Aeneas
namespace command_name_spec

open Aeneas Aeneas.Std

-- Registration keeps the renamed command name and ignores the parser
-- prefix, which only affects incoming updates and help output.
def registration_name (_pfx : Str) (nm : String) : String := nm

end command_name_spec
