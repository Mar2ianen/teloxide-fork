import Spec.UpdatePolicy
namespace update_policy_spec

open Aeneas Aeneas.Std

def update_id_may_be_set (state : Std.U8) : Bool :=
  Teloxide.UpdatePolicy.updateIdMayBeSet state

def observe_update_id (state : Std.U8) (value : Std.U32) : Std.U8 :=
  Teloxide.UpdatePolicy.observeUpdateId state value

def update_id_value (state : Std.U8) (value : Std.U32) : Option Std.U32 :=
  Teloxide.UpdatePolicy.updateIdValue state value

def stored_update_action
    (header_valid : Bool) (kind : Std.U8)
    (has_update has_update_id has_raw : Bool) : Std.U8 :=
  Teloxide.UpdatePolicy.storedUpdateAction header_valid kind
    has_update has_update_id has_raw

def quarantine_ids_match (stored_id payload_id : Std.U32) : Bool :=
  Teloxide.UpdatePolicy.quarantineIdsMatch stored_id payload_id

end update_policy_spec
