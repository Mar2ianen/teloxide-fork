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
