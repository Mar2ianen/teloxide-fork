/-
  Declarative specification of Telegram message-entity offsets.

  Telegram reports entity offsets and lengths in UTF-16 code units. Rust
  strings are UTF-8.  This file defines the intended conversion without
  referring to the production algorithm (binary search over a boundary table,
  iterator adaptors, or `filter_map`).

  The model is:

  * a text is a finite list of Unicode scalar values (`Char` in Lean);
  * `U16Prefix s k` is the number of UTF-16 code units in the first `k`
    scalars of `s`;
  * `U8Prefix s k` is the number of UTF-8 bytes in the same prefix;
  * an offset `x` is admissible exactly when `x = U16Prefix s k` for some
    `k ≤ s.length`;
  * the unique byte offset for an admissible `x` is `U8Prefix s k`.

  `Boundaries s` is the mathematical graph of the prefix functions.  It is a
  specification object, not the table built by the Rust implementation.
-/
import Std

namespace Teloxide.Utf16

/-- The Unicode scalar value of a character, as a natural number. -/
def code (c : Char) : Nat :=
  c.val.toNat

/-- Number of bytes in the UTF-8 encoding of a Unicode scalar value.

    The thresholds are those of the UTF-8 encoding:
    `0x00..0x7F` is one byte, `0x80..0x7FF` two, `0x800..0xFFFF` three and
    `0x10000..0x10FFFF` four.  Lean's `Char` contains only scalar values, so
    the surrogate range never occurs. -/
def utf8Len (c : Char) : Nat :=
  if code c < 0x80 then 1
  else if code c < 0x800 then 2
  else if code c < 0x10000 then 3
  else 4

/-- Number of UTF-16 code units in the UTF-16 encoding of a Unicode scalar
    value: one below `0x10000`, two for supplementary-plane scalars. -/
def utf16Len (c : Char) : Nat :=
  if code c < 0x10000 then 1 else 2

theorem utf8Len_pos (c : Char) : 0 < utf8Len c := by
  by_cases h1 : code c < 0x80
  · simp [utf8Len, h1]
  · by_cases h2 : code c < 0x800
    · simp [utf8Len, h1, h2]
    · by_cases h3 : code c < 0x10000 <;> simp [utf8Len, h1, h2, h3]

theorem utf8Len_le_four (c : Char) : utf8Len c ≤ 4 := by
  by_cases h1 : code c < 0x80
  · simp [utf8Len, h1]
  · by_cases h2 : code c < 0x800
    · simp [utf8Len, h1, h2]
    · by_cases h3 : code c < 0x10000 <;> simp [utf8Len, h1, h2, h3]

theorem utf16Len_pos (c : Char) : 0 < utf16Len c := by
  unfold utf16Len
  split <;> omega

theorem utf16Len_le_two (c : Char) : utf16Len c ≤ 2 := by
  unfold utf16Len
  split <;> omega

/-- UTF-8 length of the prefix of `s` of length `k`.

    For `k` beyond the end of the list this is the length of the whole list;
    all specification uses below stay within the list. -/
def U8Prefix : List Char → Nat → Nat
  | [], _ => 0
  | _, 0 => 0
  | c :: cs, k + 1 => utf8Len c + U8Prefix cs k

/-- UTF-16 length of the prefix of `s` of length `k`. -/
def U16Prefix : List Char → Nat → Nat
  | [], _ => 0
  | _, 0 => 0
  | c :: cs, k + 1 => utf16Len c + U16Prefix cs k

/-- UTF-8 length of a whole text. -/
def U8 (s : List Char) : Nat :=
  U8Prefix s s.length

/-- UTF-16 length of a whole text. -/
def U16 (s : List Char) : Nat :=
  U16Prefix s s.length

/-- Prefix lengths are strictly increasing on the valid range: different
    scalar boundaries have different UTF-16 offsets. -/
theorem U16Prefix_strictMono (s : List Char) :
    ∀ {k l : Nat}, k ≤ s.length → l ≤ s.length → k < l →
      U16Prefix s k < U16Prefix s l := by
  induction s with
  | nil =>
      intro k l hk hl hkl
      simp at hk
      simp at hl
      omega
  | cons c cs ih =>
      intro k l hk hl hkl
      cases k with
      | zero =>
          cases l with
          | zero => omega
          | succ l =>
              simp [U16Prefix]
              have hpos : 0 < utf16Len c := utf16Len_pos c
              omega
      | succ k =>
          cases l with
          | zero => omega
          | succ l =>
              simp [U16Prefix]
              have hk' : k ≤ cs.length := by simpa using hk
              have hl' : l ≤ cs.length := by simpa using hl
              have hkl' : k < l := by omega
              have := ih hk' hl' hkl'
              omega

/-- `k` is a Unicode scalar boundary whose UTF-16 offset is `x`. -/
def IsBoundary (s : List Char) (k x : Nat) : Prop :=
  k ≤ s.length ∧ U16Prefix s k = x

/-- A valid UTF-16 offset has exactly one scalar boundary. -/
theorem IsBoundary.unique {s : List Char} {k l x : Nat}
    (hk : IsBoundary s k x) (hl : IsBoundary s l x) : k = l := by
  rcases hk with ⟨hklen, hkx⟩
  rcases hl with ⟨hllen, hlx⟩
  by_cases heq : k = l
  · exact heq
  · by_cases hlt : k < l
    · have := U16Prefix_strictMono s hklen hllen hlt
      omega
    · have hgt : l < k := by omega
      have := U16Prefix_strictMono s hllen hklen hgt
      omega

/-- The declarative offset relation: `x` maps to `y` exactly when `x` is the
    UTF-16 offset of a prefix and `y` is the UTF-8 offset of the same prefix. -/
def ByteOffset (s : List Char) (x y : Nat) : Prop :=
  ∃ k, IsBoundary s k x ∧ y = U8Prefix s k

/-- The offset relation is functional. -/
theorem ByteOffset.functional {s : List Char} {x y z : Nat}
    (hy : ByteOffset s x y) (hz : ByteOffset s x z) : y = z := by
  rcases hy with ⟨k, hk, rfl⟩
  rcases hz with ⟨l, hl, hz⟩
  have hkl : k = l := IsBoundary.unique hk hl
  subst hkl
  exact hz.symm

/-- The mathematical graph of all scalar boundaries, including both ends. -/
def Boundaries (s : List Char) : List (Nat × Nat) :=
  (List.range (s.length + 1)).map fun k => (U16Prefix s k, U8Prefix s k)

/-- A table lookup written as a relation: the first boundary whose UTF-16
    offset is `x`, if any.  This is the specification of the lookup result,
    not the production binary search. -/
def Lookup (bs : List (Nat × Nat)) (x : Nat) : Option Nat :=
  match bs.find? (fun b => b.1 = x) with
  | some b => some b.2
  | none => none

/-- The boundary table is ordered by UTF-16 offset. -/
def SortedByFst (bs : List (Nat × Nat)) : Prop :=
  bs.Pairwise fun a b => a.1 < b.1

theorem boundaries_length (s : List Char) :
    (Boundaries s).length = s.length + 1 := by
  simp [Boundaries]

theorem boundaries_head (s : List Char) :
    (Boundaries s).head? = some (0, 0) := by
  cases s <;> simp [Boundaries, List.head?_map, List.head?_range, U16Prefix, U8Prefix]

/-- UTF-16 offsets in the mathematical boundary graph are strictly ordered
    when their scalar-boundary indices are. -/
theorem boundaries_ordered (s : List Char) {k l : Nat}
    (hk : k ≤ s.length) (hl : l ≤ s.length) (hkl : k < l) :
    (U16Prefix s k, U8Prefix s k).1 < (U16Prefix s l, U8Prefix s l).1 :=
  U16Prefix_strictMono s hk hl hkl

/-- Error classification for a strict entity range.

    `max` is the largest representable offset (`usize::MAX` on the target).
    The classification is part of the specification; callers must not infer it
    from the implementation's control flow. -/
inductive RangeError where
  | empty
  | overflow
  | invalidBoundary
  deriving DecidableEq, Repr

/-- The declarative strict range check.

    * a zero length is `empty` (the legacy lossy API still keeps such an
      entity at a valid boundary);
    * `offset + length` beyond `max` is `overflow`;
    * otherwise both endpoints must be scalar boundaries;
    * the result is the pair of UTF-8 byte offsets, in order. -/
def CheckedRange (bs : List (Nat × Nat)) (max offset length : Nat) :
    Except RangeError (Nat × Nat) :=
  if length = 0 then
    .error .empty
  else if max < offset + length then
    .error .overflow
  else
    match Lookup bs offset, Lookup bs (offset + length) with
    | some start, some stop => .ok (start, stop)
    | _, _ => .error .invalidBoundary

/-- A lossy range keeps zero-length entities at a valid boundary and rejects
    every other malformed range, matching the historical parser. -/
def LossyRange (bs : List (Nat × Nat)) (max offset length : Nat) :
    Option (Nat × Nat) :=
  if length = 0 then
    match Lookup bs offset with
    | some byte => some (byte, byte)
    | none => none
  else
    match CheckedRange bs max offset length with
    | .ok range => some range
    | .error _ => none

/-- The input entity fields relevant to range parsing. The `kind` is carried
    unchanged so this model also specifies that parsing does not alter entity
    kinds. -/
structure Entity (Kind : Type) where
  kind : Kind
  offset : Nat
  length : Nat
deriving Repr

/-- A parsed entity keeps its kind and contains a UTF-8 byte range. -/
structure ParsedEntity (Kind : Type) where
  kind : Kind
  range : Nat × Nat
deriving Repr

/-- Parse one entity according to the best-effort policy. In particular, a
    zero-length entity is retained if its offset is a valid boundary. -/
def parseLossyOne (bs : List (Nat × Nat)) (max : Nat)
    (entity : Entity Kind) : Option (ParsedEntity Kind) :=
  (LossyRange bs max entity.offset entity.length).map fun range =>
    { kind := entity.kind, range := range }

/-- Lossy parsing preserves input order, duplicates, and kinds while omitting
    only entities whose ranges cannot be mapped. -/
def parseLossy (bs : List (Nat × Nat)) (max : Nat)
    (entities : List (Entity Kind)) : List (ParsedEntity Kind) :=
  entities.filterMap (parseLossyOne bs max)

/-- Strict parsing visits entities from left to right. The error carries the
    original zero-based index, and success preserves input order and kinds. -/
def parseCheckedFrom (bs : List (Nat × Nat)) (max index : Nat) :
    List (Entity Kind) → Except (Nat × RangeError) (List (ParsedEntity Kind))
  | [] => .ok []
  | entity :: rest => do
      let range ←
        match CheckedRange bs max entity.offset entity.length with
        | .ok range => .ok range
        | .error reason => .error (index, reason)
      let parsed ← parseCheckedFrom bs max (index + 1) rest
      return { kind := entity.kind, range := range } :: parsed

/-- Strict parsing returns all mapped entities, or the first malformed entity
    and its original input index. -/
def parseChecked (bs : List (Nat × Nat)) (max : Nat)
    (entities : List (Entity Kind)) :
    Except (Nat × RangeError) (List (ParsedEntity Kind)) :=
  parseCheckedFrom bs max 0 entities

end Teloxide.Utf16
