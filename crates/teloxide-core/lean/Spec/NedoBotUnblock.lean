import Aeneas
import Spec.AxiomAudit

/-!
Wire-policy contracts for NB-02. The Rust functions under proof are the actual
pure actor-selection and context-key helpers used by MaybeAnonymousUser
deserialization and actor serialization. Serde parsing/serialization remains
covered by the raw-wire tests; this specification does not model Serde.
-/

namespace Handoff.NedoBotUnblock

open Aeneas Aeneas.Std

/-- Stable proof encoding of `ActorShape`: missing = 0, user = 1, chat = 2. -/
def actorShapeCode (userPresent chatPresent : Bool) : U8 :=
  if chatPresent then 2#u8 else if userPresent then 1#u8 else 0#u8

/-- Stable proof encoding of the contextual wrapper key:
    user = 0, poll voter chat = 1, reaction actor chat = 2. -/
def actorWireKeyCode (isPoll isChat : Bool) : U8 :=
  if isChat then if isPoll then 1#u8 else 2#u8 else 0#u8

@[utf16_audit]
theorem actorShapeCode_missing :
    actorShapeCode false false = 0#u8 := by
  rfl

@[utf16_audit]
theorem actorShapeCode_user :
    actorShapeCode true false = 1#u8 := by
  rfl

@[utf16_audit]
theorem actorShapeCode_chat_precedence :
    actorShapeCode true true = 2#u8 := by
  rfl

@[utf16_audit]
theorem actorWireKeyCode_user_context_independent :
    actorWireKeyCode true false = 0#u8 ∧ actorWireKeyCode false false = 0#u8 := by
  decide

@[utf16_audit]
theorem actorWireKeyCode_chat_contextual :
    actorWireKeyCode true true = 1#u8 ∧ actorWireKeyCode false true = 2#u8 := by
  decide

end Handoff.NedoBotUnblock
