namespace StorageScope

private def asciiAlnum (b : Nat) : Bool :=
  ((48 ≤ b) && (b ≤ 57)) || ((65 ≤ b) && (b ≤ 90)) || ((97 ≤ b) && (b ≤ 122))

private def punctuation (b : Nat) : Bool :=
  [45, 46, 58, 95].contains b

/-- A nonempty ASCII namespace of at most 128 bytes, with punctuation only inside. -/
def valid (bytes : List Nat) : Bool :=
  (1 ≤ bytes.length) && (bytes.length ≤ 128) &&
  bytes.all (fun b => asciiAlnum b || punctuation b) &&
  bytes.head?.any asciiAlnum && bytes.getLast?.any asciiAlnum

end StorageScope

namespace StorageKey

/-- Scalar values are encoded into 1–4 UTF-8 bytes. -/
private def utf8Width (codepoint : Nat) : Nat :=
  if codepoint < 0x80 then 1
  else if codepoint < 0x800 then 2
  else if codepoint < 0x10000 then 3
  else 4

/-- Unicode General Category Cc consists of C0 and C1 control code points. -/
private def isControl (codepoint : Nat) : Bool :=
  (codepoint < 0x20) || ((0x7f ≤ codepoint) && (codepoint < 0xa0))

/-- The public key contract on Unicode scalars, independently of Rust str. -/
def valid (codepoints : List Nat) : Bool :=
  let size := (codepoints.map utf8Width).sum
  (1 ≤ size) && (size ≤ 512) && codepoints.all (fun c => !isControl c)

end StorageKey
