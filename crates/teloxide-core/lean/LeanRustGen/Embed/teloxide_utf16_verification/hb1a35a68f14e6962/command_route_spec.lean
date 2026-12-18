import Aeneas
import Spec.CommandRoute
namespace command_route_spec

open Aeneas Aeneas.Std
open Teloxide.CommandRoute

def step
    (legacy : Option (Bool × (U64 × U64)))
    (counted : Option (Option (U64 × U64)))
    (hit : Option (U64 × U64)) : U8 × Option (U64 × U64) :=
  let state := match legacy, counted with
    | some (true, value), _ => Decision.legacy value
    | some (false, err), _ => Decision.legacyError err
    | none, none => Decision.unknown
    | none, some (some value) => Decision.unique value
    | none, some none => Decision.ambiguous
  match advance state hit with
  | .unknown => (0#u8, none)
  | .unique value => (1#u8, some value)
  | .ambiguous => (2#u8, none)
  | .legacy value => (3#u8, some value)
  | .legacyError err => (4#u8, some err)

end command_route_spec
