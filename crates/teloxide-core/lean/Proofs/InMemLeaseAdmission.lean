import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_inmem_lease_admission.proof.refines :
    model_inmem_lease_admission.obligation.refines := by
  intro wasm unknown
  cases wasm <;> cases unknown <;>
    simp [model_inmem_lease_admission, inmem_lease_policy.admits_leases,
      inmem_lease_spec.admits, Bind.bind, Aeneas.Std.bind_ok]

end teloxide_utf16_verification
