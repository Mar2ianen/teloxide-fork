import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_durable_object_admitted_revision.proof.refines :
    model_durable_object_admitted_revision.obligation.refines := by
  intro sameHandle sameScope sameKey revision
  cases sameHandle <;> cases sameScope <;> cases sameKey <;>
    simp [model_durable_object_admitted_revision, cloudflare_sqlite_cas_policy.admitted_revision,
      durable_object_cas_spec.admitted_revision, Teloxide.DurableObjectCas.admit,
      Bind.bind, Aeneas.Std.bind_ok]

end teloxide_utf16_verification
