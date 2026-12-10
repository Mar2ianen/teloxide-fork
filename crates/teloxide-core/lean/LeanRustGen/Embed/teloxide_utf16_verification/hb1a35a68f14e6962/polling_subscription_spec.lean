import Aeneas
import Spec.PollingSubscription
namespace polling_subscription_spec

open Aeneas Aeneas.Std

def after_response (pending : Option U64) (succeeded stopping : Bool) : Option U64 :=
  Teloxide.PollingSubscription.afterResponse pending succeeded stopping

def after_drop_attempt (consumed initial_drop explicitly_rejected : Bool) : Bool :=
  Teloxide.PollingSubscription.afterDropAttempt consumed initial_drop explicitly_rejected

end polling_subscription_spec
