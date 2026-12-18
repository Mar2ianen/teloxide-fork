import Aeneas
namespace game_score_spec

open Aeneas Aeneas.Std

-- The sign rule refers to the mathematical integer, independent of
-- the production comparison on a Rust i32.
def admissible (score : I32) : Bool := decide ((0 : Int) ≤ score.val)

end game_score_spec
