import Spec.MarkdownLink
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_link_url_escape.proof.refines :
    model_link_url_escape.obligation.refines := by
  intro byte
  unfold model_link_url_escape markdown_link_policy.link_url_escape
    markdown_link_spec.link_url_escape Teloxide.MarkdownLink.linkUrlEscape
  repeat' split
  all_goals simp_all
  all_goals
    first
    | decide
    | tauto

end teloxide_utf16_verification
