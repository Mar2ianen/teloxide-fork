import Spec.Utf16
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_empty_json_object.proof.refines :
    model_empty_json_object.obligation.refines := by
  change model_empty_json_object = ok _root_.multipart_policy_spec.empty_object_bytes
  unfold model_empty_json_object multipart_policy.EMPTY_JSON_OBJECT
    multipart_policy_spec.empty_object_bytes
  rfl

end teloxide_utf16_verification
