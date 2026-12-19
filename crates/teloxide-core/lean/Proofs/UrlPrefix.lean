import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

-- Refines only offsets already supplied by the production parser. The
-- proof does not claim anything about finding delimiters or parsing a URL.
unseal Result in
@[utf16_audit]
theorem model_url_leading_scheme_colon.proof.refines :
    model_url_leading_scheme_colon.obligation.refines := by
  intro colon firstDelimiter
  have positive_iff : (0#usize < colon) ↔ 0 < colon.val := by
    simpa using (UScalar.lt_equiv (0#usize) colon)
  have before_iff : colon < firstDelimiter ↔ colon.val < firstDelimiter.val :=
    UScalar.lt_equiv _ _
  by_cases positive : 0 < colon.val <;>
    by_cases before : colon.val < firstDelimiter.val <;>
    simp [model_url_leading_scheme_colon, url_prefix_policy.leading_scheme_colon,
      url_prefix_spec.admits, Bind.bind, Aeneas.Std.bind_ok, positive_iff, before_iff,
      positive, before]

end teloxide_utf16_verification
