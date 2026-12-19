import Aeneas
import Spec.DrafterTimerDeadline
namespace drafter_timer_deadline_spec

open Aeneas Aeneas.Std

def choose (candidate : Option U64) (roundingFits : Bool) (enclosing : U64) :
    Option U64 × U64 :=
  Teloxide.DrafterTimerDeadline.choose candidate roundingFits enclosing

end drafter_timer_deadline_spec
