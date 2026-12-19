import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

@[utf16_audit]
private theorem numeric_server_error_class (value : Nat) :
    value / 100 = 5 ↔ 500 ≤ value ∧ value ≤ 599 := by
  omega

-- Only priority between the numeric observations is extracted. The
-- transport, JSON envelope parser and the retry effect are not modeled.
unseal Result in
@[utf16_audit]
theorem model_server_failure_code.proof.refines :
    model_server_failure_code.obligation.refines := by
  intro http envelope
  have httpLow : (500#u16 ≤ http) ↔ 500 ≤ http.val := by
    simpa using UScalar.le_equiv (500#u16) http
  have httpHigh : (http ≤ 599#u16) ↔ http.val ≤ 599 := by
    simpa using UScalar.le_equiv http (599#u16)
  have envelopeLow : (500#u16 ≤ envelope) ↔ 500 ≤ envelope.val := by
    simpa using UScalar.le_equiv (500#u16) envelope
  have envelopeHigh : (envelope ≤ 599#u16) ↔ envelope.val ≤ 599 := by
    simpa using UScalar.le_equiv envelope (599#u16)
  by_cases hl : 500 ≤ http.val <;> by_cases hh : http.val ≤ 599 <;>
    by_cases el : 500 ≤ envelope.val <;> by_cases eh : envelope.val ≤ 599 <;>
    simp [model_server_failure_code, server_failure_policy.server_failure_code,
      server_failure_spec.authoritativeStatus, Bind.bind, Aeneas.Std.bind_ok,
      numeric_server_error_class, httpLow, httpHigh, envelopeLow, envelopeHigh,
      hl, hh, el, eh]

end teloxide_utf16_verification
