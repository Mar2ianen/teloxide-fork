import Aeneas
import Spec.AxiomAudit

/-!
Executable policy specification for update identifiers, quarantine matching and
stored-update transitions. The Rust helpers extracted into this file are used
by the production `Update` and `StoredUpdate` decoders; Serde field parsing and
JSON representation remain outside this pure policy boundary.

The Rust enum states are encoded as small integers in the verification models:
`0` is the missing state, `1` a unique identifier, and `2` a duplicate state.
Stored-update kinds use `0` for a normal update, `1` for a quarantined payload
and `2` for any other discriminator. Actions use `0` for decoding an update,
`1` for decoding a quarantined payload and `2` for rejection.
-/

namespace Teloxide.UpdatePolicy

open Aeneas Aeneas.Std

def updateIdMayBeSet (state : U8) : Bool :=
  state = 0#u8

def observeUpdateId (state : U8) (_value : U32) : U8 :=
  if state = 0#u8 then 1#u8 else 2#u8

def updateIdValue (state : U8) (value : U32) : Option U32 :=
  if state = 1#u8 then some value else none

def storedUpdateAction (headerValid : Bool) (kind : U8)
    (hasUpdate hasUpdateId hasRaw : Bool) : U8 :=
  if headerValid then
    if kind = 0#u8 then
      if hasUpdate && !hasUpdateId && !hasRaw then 0#u8 else 2#u8
    else if kind = 1#u8 then
      if !hasUpdate && hasUpdateId && hasRaw then 1#u8 else 2#u8
    else
      2#u8
  else
    2#u8

def quarantineIdsMatch (storedId payloadId : U32) : Bool :=
  storedId = payloadId

end Teloxide.UpdatePolicy
