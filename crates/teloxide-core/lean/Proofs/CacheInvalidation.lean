import Spec.CacheInvalidation
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_invalidates_cache.proof.refines :
    model_invalidates_cache.obligation.refines := by
  intro disposition hvalid
  unfold model_invalidates_cache cache_policy.invalidates_cache
    cache_invalidation_spec.invalidates Teloxide.CacheInvalidation.invalidates
    Teloxide.CacheInvalidation.validDisposition
    Teloxide.CacheInvalidation.applied
    Teloxide.CacheInvalidation.notApplied
    Teloxide.CacheInvalidation.indeterminate at *
  rcases hvalid with h | h | h
  · rw [h]; simp
  · rw [h]; simp
  · rw [h]; simp

unseal Result in
@[utf16_audit]
theorem model_drop_disposition.proof.refines :
    model_drop_disposition.obligation.refines := by
  intro started resolved
  unfold model_drop_disposition cache_policy.drop_disposition
    cache_invalidation_spec.drop_disposition
    Teloxide.CacheInvalidation.dropDisposition
  cases started <;> cases resolved <;>
    simp [Teloxide.CacheInvalidation.notApplied,
      Teloxide.CacheInvalidation.indeterminate]

end teloxide_utf16_verification
