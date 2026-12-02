import Spec.UpdatePolicy
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_discriminator_slot.proof.refines :
    model_discriminator_slot.obligation.refines := by
  intro buffer_len count
  unfold model_discriminator_slot message_policy.discriminator_slot
    message_policy_spec.discriminator_slot Teloxide.MessagePolicy.discriminatorSlot
  split <;> rfl

unseal Result in
@[utf16_audit]
theorem model_update_id_may_be_set.proof.refines :
    model_update_id_may_be_set.obligation.refines := by
  intro state
  unfold model_update_id_may_be_set update_id_state_from_code
    update_policy.update_id_may_be_set update_policy_spec.update_id_may_be_set
    Teloxide.UpdatePolicy.updateIdMayBeSet
  by_cases h0 : state = 0#u8
  · simp [h0]
  · by_cases h1 : state = 1#u8 <;> simp [h0, h1]

unseal Result in
@[utf16_audit]
theorem model_observe_update_id.proof.refines :
    model_observe_update_id.obligation.refines := by
  intro state value
  unfold model_observe_update_id update_id_state_from_code update_id_state_code
    update_policy.observe_update_id update_policy_spec.observe_update_id
    Teloxide.UpdatePolicy.observeUpdateId
  by_cases h0 : state = 0#u8
  · simp [h0]
  · by_cases h1 : state = 1#u8 <;> simp [h0, h1]

unseal Result in
@[utf16_audit]
theorem model_update_id_value.proof.refines :
    model_update_id_value.obligation.refines := by
  intro state value
  unfold model_update_id_value update_id_state_from_code
    update_policy.update_id_value update_policy_spec.update_id_value
    Teloxide.UpdatePolicy.updateIdValue
  by_cases h0 : state = 0#u8
  · simp [h0]
  · by_cases h1 : state = 1#u8 <;> simp [h0, h1]

unseal Result in
@[utf16_audit]
theorem model_stored_update_action.proof.refines :
    model_stored_update_action.obligation.refines := by
  intro header_valid kind has_update has_update_id has_raw
  unfold model_stored_update_action stored_update_kind_from_code
    stored_update_action_code update_policy.stored_update_action
    update_policy_spec.stored_update_action
    Teloxide.UpdatePolicy.storedUpdateAction
  cases header_valid
  · simp
    have h : ∃ a,
        (if kind = 0#u8 then ok update_policy.StoredUpdateWireKind.Update
         else if kind = 1#u8 then ok update_policy.StoredUpdateWireKind.Quarantined
         else ok update_policy.StoredUpdateWireKind.Other) = ok a := by
      split
      · exact ⟨_, rfl⟩
      · split
        · exact ⟨_, rfl⟩
        · exact ⟨_, rfl⟩
    obtain ⟨a, ha⟩ := h
    rw [ha]
    simp
  · by_cases hk0 : kind = 0#u8
    · by_cases hu : has_update
      · by_cases hi : has_update_id
        · simp [hk0, hu, hi]
        · by_cases hr : has_raw <;> simp [hk0, hu, hi, hr]
      · simp [hk0, hu]
    · by_cases hk1 : kind = 1#u8
      · by_cases hu : has_update
        · simp [hk1, hu]
        · by_cases hi : has_update_id
          · by_cases hr : has_raw <;> simp [hk1, hu, hi, hr]
          · simp [hk1, hu, hi]
      · simp [hk0, hk1]

unseal Result in
@[utf16_audit]
theorem model_quarantine_ids_match.proof.refines :
    model_quarantine_ids_match.obligation.refines := by
  intro stored_id payload_id
  unfold model_quarantine_ids_match update_policy.quarantine_ids_match
    update_policy_spec.quarantine_ids_match
  rfl

end teloxide_utf16_verification
