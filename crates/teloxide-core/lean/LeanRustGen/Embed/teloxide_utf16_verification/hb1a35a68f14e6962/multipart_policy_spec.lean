import Aeneas
namespace multipart_policy_spec

open Aeneas Aeneas.Std

-- The canonical JSON encoding of an object with no members is the two
-- braces, with neither whitespace nor any preceding or following bytes.
def empty_object : Str := toStr "{}"

end multipart_policy_spec
