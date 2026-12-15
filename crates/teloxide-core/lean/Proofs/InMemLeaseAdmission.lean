/-!
Proof boundary (not proved by the refinement below): this file proves only
that the extracted pure policy `admits_leases` matches its specification for
abstract `wasm`/`unknown` booleans. It does not prove the `cfg!` arguments
evaluated at the production call site
(`crates/teloxide-storage/src/v2.rs`, `IN_MEM_LEASES`), that all six lease
operations (acquire/renew/release on both in-memory storage types) are routed
through the `in_mem_lease_operation` guard, or the platform fact that bare
Wasm's std has no monotonic clock. Those are Rust call-site/platform
properties exercised outside this proof.
-/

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
