import Aeneas
import Spec.DispatcherWorker
namespace dispatcher_worker_spec

open Aeneas Aeneas.Std

def releaseWorker (owned : Option U64) (joined : Bool) : Option U64 × Option U64 :=
  Teloxide.DispatcherWorker.release owned joined

end dispatcher_worker_spec
