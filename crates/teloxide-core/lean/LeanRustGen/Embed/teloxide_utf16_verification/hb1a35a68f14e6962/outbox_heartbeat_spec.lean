import Aeneas
import Spec.OutboxHeartbeat
namespace outbox_heartbeat_spec

open Aeneas Aeneas.Std

def admit (candidate : Option U64) (roundingFits : Bool) : Option U64 :=
  Teloxide.OutboxHeartbeat.admit candidate roundingFits

end outbox_heartbeat_spec
