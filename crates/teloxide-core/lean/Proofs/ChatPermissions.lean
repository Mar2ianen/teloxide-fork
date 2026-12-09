import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_chat_permissions.proof.refines :
    model_chat_permissions.obligation.refines := by
  intro pin send topics reactions editTag
  cases topics <;> cases reactions <;> cases editTag <;>
    simp [model_chat_permissions, chat_permissions_inheritance.inherit_permissions,
      chat_permissions_inheritance.inherit, chat_permissions_spec.effective, Option.getD]

end teloxide_utf16_verification
