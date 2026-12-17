import Init.Data.List.Lemmas

/-! Pure boolean facts used by the scope-verification proof.
These lemmas do not assert that a Rust iterator extracts to a Lean list.
That link belongs to the separately generated refinement obligation. -/
namespace StorageScopeProof

private def asciiAlnum (b : Nat) : Bool :=
  ((48 ≤ b) && (b ≤ 57)) || ((65 ≤ b) && (b ≤ 90)) || ((97 ≤ b) && (b ≤ 122))

private def punctuation (b : Nat) : Bool :=
  b == 45 || b == 46 || b == 58 || b == 95

private def allowed (b : Nat) : Bool := asciiAlnum b || punctuation b

private theorem asciiAlnum_false_of_punctuation (b : Nat) (h : punctuation b = true) :
    asciiAlnum b = false := by
  simp only [punctuation, Bool.or_eq_true, beq_iff_eq] at h
  rcases h with ((h | h) | h) | h <;> subst b <;> decide

/-- An admissible byte is alphanumeric exactly when it is not punctuation.
This is the fact bridging the legacy proof's edge guard and today's guard. -/
theorem admissible_edge (b : Nat) (h : allowed b = true) :
    (!punctuation b) = asciiAlnum b := by
  cases hp : punctuation b with
  | false => simpa [allowed, hp] using h.symm
  | true => simp [asciiAlnum_false_of_punctuation b hp]

private def shortCircuit (p : α → Bool) : List α → Bool
  | [] => true
  | b :: rest => if p b then shortCircuit p rest else false

/-- A structural short-circuit scan computes the declarative `List.all`. -/
theorem shortCircuit_eq_all (p : α → Bool) (bytes : List α) :
    shortCircuit p bytes = bytes.all p := by
  induction bytes with
  | nil => rfl
  | cons b rest ih => cases hp : p b <;> simp [shortCircuit, hp, ih]

/-- Independently stated scope grammar, with an explicit length conjunction. -/
def grammar (bytes : List Nat) : Bool :=
  (1 ≤ bytes.length) && (bytes.length ≤ 128) && bytes.all allowed &&
    bytes.head?.any asciiAlnum && bytes.getLast?.any asciiAlnum

/-- The order of checks used by production after obtaining UTF-8 bytes.
At this layer optional head/last are equivalent to the indexed checks:
both elements exist whenever the guarded nonempty case is evaluated. -/
def guardedScan (bytes : List Nat) : Bool :=
  if 1 ≤ bytes.length ∧ bytes.length ≤ 128 then
    bytes.head?.any asciiAlnum && bytes.getLast?.any asciiAlnum && shortCircuit allowed bytes
  else false

theorem guardedScan_eq_grammar (bytes : List Nat) : guardedScan bytes = grammar bytes := by
  by_cases hmin : 1 ≤ bytes.length <;> by_cases hmax : bytes.length ≤ 128 <;>
    simp [guardedScan, grammar, hmin, hmax, shortCircuit_eq_all,
      Bool.and_comm, Bool.and_left_comm]

/-- Exact guarded indexing is equivalent to looking up the optional edges. -/
theorem first_index_matches_head (bytes : List Nat) (nonempty : 1 ≤ bytes.length) :
    bytes.head? = some (bytes[0]'nonempty) := by
  rw [List.head?_eq_getElem?, List.getElem?_eq_getElem]

theorem last_index_matches_last (bytes : List Nat) (nonempty : 1 ≤ bytes.length) :
    bytes.getLast? = some (bytes[bytes.length - 1]'(Nat.sub_lt nonempty (by decide))) := by
  rw [List.getLast?_eq_getElem?, List.getElem?_eq_getElem]

/-- The guarded byte-level formulation with exactly the two indices Rust uses.
The checked Lean index proof is required before either index can be formed. -/
def rustIndexedScan (bytes : List Nat) : Bool :=
  if bounded : 1 ≤ bytes.length ∧ bytes.length ≤ 128 then
    asciiAlnum (bytes[0]'bounded.1) &&
      asciiAlnum (bytes[bytes.length - 1]'(Nat.sub_lt bounded.1 (by decide))) &&
      shortCircuit allowed bytes
  else false

theorem rustIndexedScan_eq_grammar (bytes : List Nat) :
    rustIndexedScan bytes = grammar bytes := by
  calc
    rustIndexedScan bytes = guardedScan bytes := by
      by_cases bounded : 1 ≤ bytes.length ∧ bytes.length ≤ 128
      · simp [rustIndexedScan, guardedScan, bounded, first_index_matches_head bytes bounded.1,
          last_index_matches_last bytes bounded.1]
      · simp [rustIndexedScan, guardedScan, bounded]
    _ = grammar bytes := guardedScan_eq_grammar bytes

end StorageScopeProof

#print axioms StorageScopeProof.admissible_edge
#print axioms StorageScopeProof.shortCircuit_eq_all
#print axioms StorageScopeProof.guardedScan_eq_grammar
#print axioms StorageScopeProof.first_index_matches_head
#print axioms StorageScopeProof.last_index_matches_last
#print axioms StorageScopeProof.rustIndexedScan_eq_grammar
