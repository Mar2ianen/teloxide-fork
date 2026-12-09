import Aeneas
namespace help_username_spec

open Aeneas Aeneas.Std

-- The username from get_me replaces any previous help suffix; None clears it.
def replace (_previous from_me : Option String) : Option String := from_me

end help_username_spec
