import Aeneas
import Spec.AxiomAudit

/-!
Executable policy specification for message discriminator selection and
variant-specific ownership. The Rust helpers extracted into this file are
used by the production `MessageKind` parser; string-to-code mapping and Serde
payload parsing remain outside this pure policy boundary. Input-content
classification proves selection from the eight already-derived shape flags;
field-name interpretation and Serde decoding remain outside that boundary.
-/

namespace Teloxide.MessagePolicy

open Aeneas Aeneas.Std

def animation : U8 := 1#u8
def audio : U8 := 2#u8
def document : U8 := 4#u8
def paidMedia : U8 := 5#u8
def venue : U8 := 7#u8
def location : U8 := 8#u8
def photo : U8 := 9#u8
def livePhoto : U8 := 10#u8
def widget : U8 := 12#u8
def text : U8 := 17#u8
def video : U8 := 18#u8
def voice : U8 := 20#u8

/-- The slot a discriminator may be written to, or `none` for a full buffer. -/
def discriminatorSlot (bufferLen count : Usize) : Option Usize :=
  if count < bufferLen then some count else none

def inputContentShapeIndices (shapes : List Bool) : List Nat :=
  (List.range shapes.length).filter (fun index => (shapes[index]?).getD false)

@[utf16_audit]
private theorem range_succ_as_map (length : Nat) :
    List.range (length + 1) = 0 :: (List.range length).map Nat.succ := by
  induction length with
  | zero => simp
  | succ length ih =>
      calc
        List.range (Nat.succ length + 1) =
            List.range (length + 1) ++ [length + 1] := by
          rw [show Nat.succ length + 1 = (length + 1) + 1 by rfl, List.range_succ]
        _ = (0 :: (List.range length).map Nat.succ) ++ [length + 1] := by rw [ih]
        _ = 0 :: ((List.range length).map Nat.succ ++ [length + 1]) := by rfl
        _ = 0 :: (List.range (length + 1)).map Nat.succ := by
          rw [List.range_succ]
          simp [List.map_append]

@[utf16_audit]
private theorem filter_map_succ (present : Bool) (shapes : List Bool)
    (indices : List Nat) :
    (indices.map Nat.succ).filter (fun index => ((present :: shapes)[index]?).getD false) =
      (indices.filter (fun index => (shapes[index]?).getD false)).map Nat.succ := by
  induction indices with
  | nil => rfl
  | cons index indices ih =>
      simp only [List.map_cons, List.filter_cons]
      by_cases h : (shapes[index]?).getD false = true <;> simp [h, ih]

def inputContentShapeCode (index : Nat) : U8 :=
  match index with
  | 0 => 1#u8
  | 1 => 2#u8
  | 2 => 3#u8
  | 3 => 4#u8
  | 4 => 5#u8
  | 5 => 6#u8
  | 6 => 7#u8
  | 7 => 8#u8
  | _ => 255#u8

@[utf16_audit]
theorem inputContentShapeIndices_cons (present : Bool) (shapes : List Bool) :
    inputContentShapeIndices (present :: shapes) =
      (if present then [0] else []) ++
      (inputContentShapeIndices shapes).map Nat.succ := by
  unfold inputContentShapeIndices
  simp only [List.length_cons]
  rw [range_succ_as_map]
  cases present <;> simp [filter_map_succ]

/-- Selects a unique present shape by its position, rejecting multiple
present shapes and preserving an already-selected code. This list-based
semantics is independent of the extracted slice loop. -/
def selectInputContentShapeLoopSpec
    (shapes : List Bool) (selected : U8) (index : Nat) : U8 :=
  match inputContentShapeIndices shapes with
  | [] => selected
  | [offset] =>
      if selected = 0#u8 then inputContentShapeCode (index + offset) else 255#u8
  | _ => 255#u8

@[utf16_audit]
theorem selectInputContentShapeLoopSpec_cons_false
    (shapes : List Bool) (selected : U8) (index : Nat) :
    selectInputContentShapeLoopSpec (false :: shapes) selected index =
      selectInputContentShapeLoopSpec shapes selected (index + 1) := by
  unfold selectInputContentShapeLoopSpec
  rw [inputContentShapeIndices_cons]
  cases hindices : inputContentShapeIndices shapes with
      | nil => simp
      | cons offset rest =>
          cases rest with
          | nil =>
              by_cases hselected : selected = 0#u8
              · simp [hselected]
                congr 1
                calc
                  index + (offset + 1) = (index + offset) + 1 := by
                    rw [← Nat.add_assoc]
                  _ = index + 1 + offset := by
                    rw [Nat.add_right_comm]
              · simp [hselected]
          | cons next rest =>
               simp [List.map_cons]

@[utf16_audit]
theorem selectInputContentShapeLoopSpec_cons_true
    (shapes : List Bool) (selected : U8) (index : Nat) :
    selectInputContentShapeLoopSpec (true :: shapes) selected index =
      if selected = 0#u8 then
        if inputContentShapeIndices shapes = [] then inputContentShapeCode index else 255#u8
      else 255#u8 := by
  unfold selectInputContentShapeLoopSpec
  rw [inputContentShapeIndices_cons]
  cases hindices : inputContentShapeIndices shapes with
  | nil => simp
  | cons offset rest => simp

@[utf16_audit]
private theorem inputContentShapeCode_ne_zero (index : Nat) :
    inputContentShapeCode index ≠ 0#u8 := by
  unfold inputContentShapeCode
  split <;> decide

@[utf16_audit]
theorem selectInputContentShapeLoopSpec_cons_true_from_zero
    (shapes : List Bool) (index : Nat) :
    selectInputContentShapeLoopSpec (true :: shapes) 0#u8 index =
      selectInputContentShapeLoopSpec shapes (inputContentShapeCode index) (index + 1) := by
  rw [selectInputContentShapeLoopSpec_cons_true]
  cases hindices : inputContentShapeIndices shapes with
  | nil => simp [selectInputContentShapeLoopSpec, hindices]
  | cons offset rest =>
      have hcode := inputContentShapeCode_ne_zero index
      cases rest with
      | nil => simp [selectInputContentShapeLoopSpec, hindices, hcode]
      | cons next rest => simp [selectInputContentShapeLoopSpec, hindices]

/-- Selects the sole present input-content shape from eight independently
derived presence flags. Zero means no recognized shape; 255 means ambiguous
shape input or a malformed flag vector. -/
def selectInputContentShape (shapes : List Bool) : U8 :=
  if shapes.length != 8 then
    255#u8
  else
    match inputContentShapeIndices shapes with
    | [] => 0#u8
    | [index] => inputContentShapeCode index
    | _ => 255#u8

/-- Only one-member maps from human-readable inputs are eligible for
serde_json's arbitrary-precision number reconstruction convention. -/
def shouldAttemptJsonNumberReconstruction
    (humanReadable : Bool) (memberCount : Usize) : Bool :=
  if humanReadable then decide (memberCount = 1#usize) else false

def animationDocumentPair (left right : U8) : Bool :=
  (left == animation && right == document) ||
    (left == document && right == animation)

def venueLocationPair (left right : U8) : Bool :=
  (left == venue && right == location) ||
    (left == location && right == venue)

def photoLivePhotoPair (left right : U8) : Bool :=
  (left == photo && right == livePhoto) ||
    (left == livePhoto && right == photo)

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
  else if photoLivePhotoPair selected candidate then
    (livePhoto, conflicting)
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
  | 9#8#uscalar => match field with | 10#8#uscalar => true | _ => false
  | 10#8#uscalar => match field with | 9#8#uscalar => true | _ => false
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
      | 1#8#uscalar | 2#8#uscalar | 4#8#uscalar | 5#8#uscalar |
          9#8#uscalar | 10#8#uscalar | 12#8#uscalar | 18#8#uscalar |
          20#8#uscalar => true
      | _ => false
    | 101#8#uscalar =>
      match selected with
      | 1#8#uscalar | 2#8#uscalar | 4#8#uscalar | 5#8#uscalar |
          9#8#uscalar | 10#8#uscalar | 12#8#uscalar | 18#8#uscalar |
          20#8#uscalar => true
      | _ => false
    | 102#8#uscalar | 103#8#uscalar => decide (selected = 17#u8)
    | 104#8#uscalar =>
      match selected with
      | 2#8#uscalar | 4#8#uscalar | 9#8#uscalar | 10#8#uscalar |
          18#8#uscalar => true
      | _ => false
    | 105#8#uscalar =>
      match selected with
      | 1#8#uscalar | 5#8#uscalar | 9#8#uscalar | 10#8#uscalar |
          12#8#uscalar | 18#8#uscalar => true
      | _ => false
    | 106#8#uscalar =>
      match selected with
      | 1#8#uscalar | 9#8#uscalar | 10#8#uscalar | 18#8#uscalar => true
      | _ => false
    | _ => false

@[utf16_audit]
theorem input_content_shape_none :
    selectInputContentShape (List.replicate 8 false) = 0#u8 := by
  decide

@[utf16_audit]
theorem input_content_shape_codes :
    selectInputContentShape [true, false, false, false, false, false, false, false] = 1#u8 ∧
    selectInputContentShape [false, true, false, false, false, false, false, false] = 2#u8 ∧
    selectInputContentShape [false, false, true, false, false, false, false, false] = 3#u8 ∧
    selectInputContentShape [false, false, false, true, false, false, false, false] = 4#u8 ∧
    selectInputContentShape [false, false, false, false, true, false, false, false] = 5#u8 ∧
    selectInputContentShape [false, false, false, false, false, true, false, false] = 6#u8 ∧
    selectInputContentShape [false, false, false, false, false, false, true, false] = 7#u8 ∧
    selectInputContentShape [false, false, false, false, false, false, false, true] = 8#u8 := by
  decide

@[utf16_audit]
theorem input_content_shape_conflicts :
    selectInputContentShape [true, true, false, false, false, false, false, false] = 255#u8 ∧
    selectInputContentShape [false, false, true, false, true, false, false, false] = 255#u8 ∧
    selectInputContentShape (List.replicate 7 false) = 255#u8 := by
  decide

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
theorem photo_live_photo_alias_order :
    classifyList [photo, livePhoto] = livePhoto ∧
      classifyList [livePhoto, photo] = livePhoto := by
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

@[utf16_audit]
theorem paid_media_and_widget_ownership :
    fieldIsOwned paidMedia 100#u8 = true ∧
      fieldIsOwned paidMedia 101#u8 = true ∧
      fieldIsOwned paidMedia 105#u8 = true ∧
      fieldIsOwned paidMedia 106#u8 = false ∧
      fieldIsOwned widget 100#u8 = true ∧
      fieldIsOwned widget 101#u8 = true ∧
      fieldIsOwned widget 105#u8 = true ∧
      fieldIsOwned widget 106#u8 = false := by
  decide

/-- Two discriminator codes are compatible when they are equal or form one of
the three Bot API compatibility pairs. -/
def compatible (left right : U8) : Bool :=
  (left == right) || animationDocumentPair left right || venueLocationPair left right ||
    photoLivePhotoPair left right

/-- A discriminator list is valid when every pair of its elements is compatible,
i.e. the list cannot produce a conflict regardless of element order. -/
def validDiscriminators (discriminators : List U8) : Prop :=
  ∀ left ∈ discriminators, ∀ right ∈ discriminators, compatible left right = true

@[utf16_audit]
private theorem classifyStep_pair (state : U8 × Bool) (candidate : U8) :
    classifyStep state candidate =
      if state.1 == 0#u8 then (candidate, state.2)
      else if candidate == state.1 then state
      else if animationDocumentPair state.1 candidate then (animation, state.2)
      else if venueLocationPair state.1 candidate then (venue, state.2)
      else if photoLivePhotoPair state.1 candidate then (livePhoto, state.2)
      else (state.1, true) := by
  rcases state with ⟨s, c⟩
  rfl

@[utf16_audit]
private theorem classifyStep_animation (state : U8 × Bool) :
    classifyStep state animation =
      if state.1 == 0#u8 then (animation, state.2)
      else if animation == state.1 then state
      else if state.1 == document then (animation, state.2)
      else (state.1, true) := by
  rw [classifyStep_pair]
  unfold animationDocumentPair venueLocationPair photoLivePhotoPair
  simp only [animation, document, venue, location, photo, livePhoto]
  split_ifs <;> simp_all [beq_iff_eq]

@[utf16_audit]
private theorem classifyStep_document (state : U8 × Bool) :
    classifyStep state document =
      if state.1 == 0#u8 then (document, state.2)
      else if document == state.1 then state
      else if state.1 == animation then (animation, state.2)
      else (state.1, true) := by
  rw [classifyStep_pair]
  unfold animationDocumentPair venueLocationPair photoLivePhotoPair
  simp only [animation, document, venue, location, photo, livePhoto]
  split_ifs <;> simp_all [beq_iff_eq]

@[utf16_audit]
private theorem classifyStep_venue (state : U8 × Bool) :
    classifyStep state venue =
      if state.1 == 0#u8 then (venue, state.2)
      else if venue == state.1 then state
      else if state.1 == location then (venue, state.2)
      else (state.1, true) := by
  rw [classifyStep_pair]
  unfold animationDocumentPair venueLocationPair photoLivePhotoPair
  simp only [animation, document, venue, location, photo, livePhoto]
  split_ifs <;> simp_all [beq_iff_eq]

@[utf16_audit]
private theorem classifyStep_location (state : U8 × Bool) :
    classifyStep state location =
      if state.1 == 0#u8 then (location, state.2)
      else if location == state.1 then state
      else if state.1 == venue then (venue, state.2)
      else (state.1, true) := by
  rw [classifyStep_pair]
  unfold animationDocumentPair venueLocationPair photoLivePhotoPair
  simp only [animation, document, venue, location, photo, livePhoto]
  split_ifs <;> simp_all [beq_iff_eq]

@[utf16_audit]
private theorem classifyStep_photo (state : U8 × Bool) :
    classifyStep state photo =
      if state.1 == 0#u8 then (photo, state.2)
      else if photo == state.1 then state
      else if state.1 == livePhoto then (livePhoto, state.2)
      else (state.1, true) := by
  rw [classifyStep_pair]
  unfold animationDocumentPair venueLocationPair photoLivePhotoPair
  simp only [animation, document, venue, location, photo, livePhoto]
  split_ifs <;> simp_all [beq_iff_eq]

@[utf16_audit]
private theorem classifyStep_livePhoto (state : U8 × Bool) :
    classifyStep state livePhoto =
      if state.1 == 0#u8 then (livePhoto, state.2)
      else if livePhoto == state.1 then state
      else if state.1 == photo then (livePhoto, state.2)
      else (state.1, true) := by
  rw [classifyStep_pair]
  unfold animationDocumentPair venueLocationPair photoLivePhotoPair
  simp only [animation, document, venue, location, photo, livePhoto]
  split_ifs <;> simp_all [beq_iff_eq]

@[utf16_audit]
private theorem classifyStep_swap_of_photo_livePhoto (state : U8 × Bool) :
    classifyStep (classifyStep state photo) livePhoto =
      classifyStep (classifyStep state livePhoto) photo := by
  rcases state with ⟨s, conflicting⟩
  cases conflicting
  · simp only [classifyStep_photo, classifyStep_livePhoto]
    by_cases h0 : s = 0#u8
    · subst s; decide
    by_cases hp : s = photo
    · subst s; decide
    by_cases hl : s = livePhoto
    · subst s; decide
    · have hp' : ¬ photo = s := fun h => hp h.symm
      have hl' : ¬ livePhoto = s := fun h => hl h.symm
      simp only [h0, hp, hp', hl, hl', beq_iff_eq, reduceIte]
  · simp only [classifyStep_photo, classifyStep_livePhoto]
    by_cases h0 : s = 0#u8
    · subst s; decide
    by_cases hp : s = photo
    · subst s; decide
    by_cases hl : s = livePhoto
    · subst s; decide
    · have hp' : ¬ photo = s := fun h => hp h.symm
      have hl' : ¬ livePhoto = s := fun h => hl h.symm
      simp only [h0, hp, hp', hl, hl', beq_iff_eq, reduceIte]

@[utf16_audit]
private theorem classifyStep_swap_of_compatible (x y : U8)
    (hxy : compatible x y = true) (z : U8 × Bool) :
    classifyStep (classifyStep z x) y = classifyStep (classifyStep z y) x := by
  rcases z with ⟨s, conf⟩
  rw [compatible, Bool.or_eq_true, Bool.or_eq_true, Bool.or_eq_true] at hxy
  rcases hxy with ((hxy | hpair) | hpair) | hpair
  · have h : x = y := beq_iff_eq.mp hxy
    subst y
    rfl
  · rw [animationDocumentPair, Bool.or_eq_true, Bool.and_eq_true, Bool.and_eq_true] at hpair
    rcases hpair with (⟨hx, hy⟩ | ⟨hx, hy⟩)
    · have hx' : x = animation := beq_iff_eq.mp hx
      have hy' : y = document := beq_iff_eq.mp hy
      subst x; subst y
      cases conf
      · simp only [classifyStep_animation, classifyStep_document]
        by_cases h0 : s = 0#u8
        · subst s; decide
        by_cases ha : s = animation
        · subst s; decide
        by_cases hd : s = document
        · subst s; decide
        · have ha' : ¬ animation = s := fun h => ha h.symm
          have hd' : ¬ document = s := fun h => hd h.symm
          simp only [h0, ha, ha', hd, hd', beq_iff_eq, reduceIte]
      · simp only [classifyStep_animation, classifyStep_document]
        by_cases h0 : s = 0#u8
        · subst s; decide
        by_cases ha : s = animation
        · subst s; decide
        by_cases hd : s = document
        · subst s; decide
        · have ha' : ¬ animation = s := fun h => ha h.symm
          have hd' : ¬ document = s := fun h => hd h.symm
          simp only [h0, ha, ha', hd, hd', beq_iff_eq, reduceIte]
    · have hx' : x = document := beq_iff_eq.mp hx
      have hy' : y = animation := beq_iff_eq.mp hy
      subst x; subst y
      cases conf
      · simp only [classifyStep_animation, classifyStep_document]
        by_cases h0 : s = 0#u8
        · subst s; decide
        by_cases ha : s = animation
        · subst s; decide
        by_cases hd : s = document
        · subst s; decide
        · have ha' : ¬ animation = s := fun h => ha h.symm
          have hd' : ¬ document = s := fun h => hd h.symm
          simp only [h0, ha, ha', hd, hd', beq_iff_eq, reduceIte]
      · simp only [classifyStep_animation, classifyStep_document]
        by_cases h0 : s = 0#u8
        · subst s; decide
        by_cases ha : s = animation
        · subst s; decide
        by_cases hd : s = document
        · subst s; decide
        · have ha' : ¬ animation = s := fun h => ha h.symm
          have hd' : ¬ document = s := fun h => hd h.symm
          simp only [h0, ha, ha', hd, hd', beq_iff_eq, reduceIte]
  · rw [venueLocationPair, Bool.or_eq_true, Bool.and_eq_true, Bool.and_eq_true] at hpair
    rcases hpair with (⟨hx, hy⟩ | ⟨hx, hy⟩)
    · have hx' : x = venue := beq_iff_eq.mp hx
      have hy' : y = location := beq_iff_eq.mp hy
      subst x; subst y
      cases conf
      · simp only [classifyStep_venue, classifyStep_location]
        by_cases h0 : s = 0#u8
        · subst s; decide
        by_cases hv : s = venue
        · subst s; decide
        by_cases hl : s = location
        · subst s; decide
        · have hv' : ¬ venue = s := fun h => hv h.symm
          have hl' : ¬ location = s := fun h => hl h.symm
          simp only [h0, hv, hv', hl, hl', beq_iff_eq, reduceIte]
      · simp only [classifyStep_venue, classifyStep_location]
        by_cases h0 : s = 0#u8
        · subst s; decide
        by_cases hv : s = venue
        · subst s; decide
        by_cases hl : s = location
        · subst s; decide
        · have hv' : ¬ venue = s := fun h => hv h.symm
          have hl' : ¬ location = s := fun h => hl h.symm
          simp only [h0, hv, hv', hl, hl', beq_iff_eq, reduceIte]
    · have hx' : x = location := beq_iff_eq.mp hx
      have hy' : y = venue := beq_iff_eq.mp hy
      subst x; subst y
      cases conf
      · simp only [classifyStep_venue, classifyStep_location]
        by_cases h0 : s = 0#u8
        · subst s; decide
        by_cases hv : s = venue
        · subst s; decide
        by_cases hl : s = location
        · subst s; decide
        · have hv' : ¬ venue = s := fun h => hv h.symm
          have hl' : ¬ location = s := fun h => hl h.symm
          simp only [h0, hv, hv', hl, hl', beq_iff_eq, reduceIte]
      · simp only [classifyStep_venue, classifyStep_location]
        by_cases h0 : s = 0#u8
        · subst s; decide
        by_cases hv : s = venue
        · subst s; decide
        by_cases hl : s = location
        · subst s; decide
        · have hv' : ¬ venue = s := fun h => hv h.symm
          have hl' : ¬ location = s := fun h => hl h.symm
          simp only [h0, hv, hv', hl, hl', beq_iff_eq, reduceIte]
  · rw [photoLivePhotoPair, Bool.or_eq_true, Bool.and_eq_true, Bool.and_eq_true] at hpair
    rcases hpair with (⟨hx, hy⟩ | ⟨hx, hy⟩)
    · have hx' : x = photo := beq_iff_eq.mp hx
      have hy' : y = livePhoto := beq_iff_eq.mp hy
      subst x; subst y
      exact classifyStep_swap_of_photo_livePhoto ⟨s, conf⟩
    · have hx' : x = livePhoto := beq_iff_eq.mp hx
      have hy' : y = photo := beq_iff_eq.mp hy
      subst x; subst y
      exact (classifyStep_swap_of_photo_livePhoto ⟨s, conf⟩).symm

@[utf16_audit]
theorem classifyDiscriminators_perm_of_valid {l₁ l₂ : List U8}
    (h : l₁.Perm l₂) (hv : validDiscriminators l₁) :
    classifyDiscriminators l₁ = classifyDiscriminators l₂ := by
  unfold classifyDiscriminators classifyList
  rw [List.Perm.foldl_eq' h
    (fun x hx y hy z => classifyStep_swap_of_compatible x y (hv x hx y hy) z)
    (0#u8, false)]

end Teloxide.MessagePolicy
