import Std

namespace Teloxide.ConfigLimits.BitProof

-- Width is enforced by the refinement premises. The spec itself speaks about
-- unsigned integer values and deliberately does not implement wrapping.
def queue (size maxPermits : Nat) : Bool :=
  decide (1 ≤ size ∧ size ≤ maxPermits)

def pollingLimit (limit : Nat) : Bool :=
  decide (1 ≤ limit ∧ limit ≤ 100)

def pollingTimeout (wholeSeconds : Nat) : Bool :=
  decide (wholeSeconds < 2 ^ 32)

-- LLVM strength-reduces a nonzero test and inclusive bound to a single
-- comparison after wrapping subtraction. Prove this once for any modulus.
theorem shiftedLt (x cap modulus : Nat) (hx : x < modulus) (hc : cap ≤ modulus - 1) :
    (x + (modulus - 1)) % modulus < cap ↔ 1 ≤ x ∧ x ≤ cap := by
  by_cases zero : x = 0
  · subst x
    rw [Nat.zero_add, Nat.mod_eq_of_lt (by omega : modulus - 1 < modulus)]
    omega
  · have wraps : modulus ≤ x + (modulus - 1) := by omega
    rw [Nat.mod_eq_sub_mod wraps,
      Nat.mod_eq_of_lt (by omega : x + (modulus - 1) - modulus < modulus)]
    omega

#print axioms shiftedLt

end Teloxide.ConfigLimits.BitProof
