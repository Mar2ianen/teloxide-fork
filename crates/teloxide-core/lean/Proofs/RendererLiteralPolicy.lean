import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_renderer_markdown_reserved.proof.refines :
    model_renderer_markdown_reserved.obligation.refines := by
  intro scalar
  unfold model_renderer_markdown_reserved renderer_literal_policy.markdown_reserved
    renderer_literal_policy_spec.markdown_reserved
  repeat' split <;> try simp_all
  all_goals first | decide | tauto

unseal Result in
@[utf16_audit]
theorem model_renderer_html_escape_kind.proof.refines :
    model_renderer_html_escape_kind.obligation.refines := by
  intro scalar
  unfold model_renderer_html_escape_kind renderer_literal_policy.html_escape_kind
    renderer_literal_policy_spec.html_escape_kind
  repeat' split <;> try simp_all
  all_goals first | decide | tauto

end teloxide_utf16_verification
