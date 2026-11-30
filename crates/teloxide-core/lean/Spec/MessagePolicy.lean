import Aeneas
import Spec.AxiomAudit

/-!
Executable policy specification for message discriminator selection and
variant-specific ownership. The Rust helpers extracted into this file are
used by the production `MessageKind` parser; string-to-code mapping and Serde
payload parsing remain outside this pure policy boundary.
-/

namespace Teloxide.MessagePolicy

open Aeneas Aeneas.Std

def animation : U8 := 1#u8
def audio : U8 := 2#u8
def document : U8 := 4#u8
def venue : U8 := 7#u8
def location : U8 := 8#u8
def photo : U8 := 9#u8
def livePhoto : U8 := 10#u8
def text : U8 := 17#u8
def video : U8 := 18#u8
def voice : U8 := 20#u8

def animationDocumentPair (left right : U8) : Bool :=
  (left == animation && right == document) ||
    (left == document && right == animation)

def venueLocationPair (left right : U8) : Bool :=
  (left == venue && right == location) ||
    (left == location && right == venue)

def classifyStep (state : U8 × Bool) (candidate : U8) : U8 × Bool :=
  let (selected, conflicting) := state
  if selected == 0#u8 then
    (candidate, conflicting)
  else if candidate == selected then
    state
  else if animationDocumentPair selected candidate then
    (animation, conflicting)
  else if venueLocationPair selected candidate then
    (venue, conflicting)
  else
    (selected, true)

def classifyList (discriminators : List U8) : U8 :=
  let (selected, conflicting) :=
    discriminators.foldl classifyStep (0#u8, false)
  if conflicting then 255#u8 else if selected = 255#u8 then 255#u8 else selected

def classifyDiscriminators (discriminators : List U8) : U8 :=
  classifyList discriminators

def aliasPair (selected field : U8) : Bool :=
  match selected with
  | 1#8#uscalar => match field with | 4#8#uscalar => true | _ => false
  | 4#8#uscalar => match field with | 1#8#uscalar => true | _ => false
  | 7#8#uscalar => match field with | 8#8#uscalar => true | _ => false
  | 8#8#uscalar => match field with | 7#8#uscalar => true | _ => false
  | _ => false

def fieldIsOwned (selected field : U8) : Bool :=
  if selected == field then
    true
  else if aliasPair selected field then
    true
  else
    match field with
    | 100#8#uscalar =>
      match selected with
      | 1#8#uscalar | 2#8#uscalar | 4#8#uscalar | 9#8#uscalar |
          10#8#uscalar | 12#8#uscalar | 18#8#uscalar | 20#8#uscalar => true
      | _ => false
    | 101#8#uscalar =>
      match selected with
      | 1#8#uscalar | 2#8#uscalar | 4#8#uscalar | 9#8#uscalar |
          10#8#uscalar | 12#8#uscalar | 18#8#uscalar | 20#8#uscalar => true
      | _ => false
    | 102#8#uscalar | 103#8#uscalar => decide (selected = 17#u8)
    | 104#8#uscalar =>
      match selected with
      | 2#8#uscalar | 4#8#uscalar | 9#8#uscalar | 10#8#uscalar |
          18#8#uscalar => true
      | _ => false
    | 105#8#uscalar | 106#8#uscalar =>
      match selected with
      | 1#8#uscalar | 9#8#uscalar | 10#8#uscalar | 12#8#uscalar | 18#8#uscalar => true
      | _ => false
    | _ => false

@[utf16_audit]
theorem animation_document_alias_order :
    classifyList [animation, document] = animation ∧
      classifyList [document, animation] = animation := by
  decide

@[utf16_audit]
theorem venue_location_alias_order :
    classifyList [venue, location] = venue ∧
      classifyList [location, venue] = venue := by
  decide

@[utf16_audit]
theorem service_media_conflict_order :
    classifyList [32#u8, video] = 255#u8 ∧
      classifyList [video, 32#u8] = 255#u8 := by
  decide

@[utf16_audit]
theorem text_does_not_own_caption_entities :
    fieldIsOwned text 101#u8 = false := by
  decide

@[utf16_audit]
theorem animation_owns_caption_entities :
    fieldIsOwned animation 101#u8 = true := by
  decide

@[utf16_audit]
theorem animation_does_not_own_media_group_id :
    fieldIsOwned animation 104#u8 = false := by
  decide

end Teloxide.MessagePolicy
