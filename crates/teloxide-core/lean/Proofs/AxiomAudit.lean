import Proofs.StorageVersionAdmission
import Proofs.ServerFailure
import Proofs.UrlPrefix
import Proofs.OutboxHeartbeat
import Proofs.DrafterTimerDeadline
import Proofs.CommandRoute
import Proofs.MultipartOccurrence
import Lean
import Proofs.Utf16
import Proofs.MessagePolicy
import Proofs.UpdatePolicy
import Proofs.MarkdownLink
import Proofs.MarkdownSeparator
import Proofs.ParseModePolicy
import Proofs.MultipartPolicy
import Proofs.EphemeralAddress
import Proofs.SqlitePath
import Proofs.CustomEmoji
import Proofs.MessageLink
import Proofs.GameScoreAdmission
import Proofs.MarkdownPreFence
import Proofs.RendererTagOrder
import Proofs.GetOrDefault
import Proofs.StarOffset
import Proofs.ChatPermissions
import Proofs.CommandName
import Proofs.HelpUsername
import Proofs.PollingSubscription
import Proofs.RendererLiteralPolicy
import Proofs.Percentage
import Proofs.InaccessibleMessage
import Proofs.CacheInvalidation
import Proofs.InMemLeaseAdmission
import Proofs.DispatcherWorker
import Proofs.DurableObjectCas
import Proofs.OutboundScheduler
import Proofs.DrafterPreviewAddress
import Spec.RendererLiteral
import Spec.NedoBotUnblock

private def utf16AuditSourceModules : Array Lean.Name :=
  #[`Spec.Utf16, `Spec.AeneasLookup, `Spec.NedoBotUnblock, `Spec.MessagePolicy,
    `Spec.UpdatePolicy, `Proofs.Utf16, `Proofs.MessagePolicy, `Proofs.UpdatePolicy, `Proofs.MarkdownLink,
    `Proofs.ParseModePolicy, `Proofs.MultipartPolicy, `Proofs.EphemeralAddress, `Proofs.SqlitePath, `Proofs.MessageLink, `Proofs.GameScoreAdmission,
    `Spec.RendererTagOrder, `Proofs.RendererTagOrder, `Proofs.MarkdownPreFence, `Proofs.CustomEmoji,
    `Spec.MarkdownSeparator, `Proofs.MarkdownSeparator, `Proofs.StarOffset, `Proofs.ChatPermissions,
    `Proofs.CommandName,
    `Spec.GetOrDefault, `Proofs.GetOrDefault, `Proofs.HelpUsername,
    `Spec.PollingSubscription, `Proofs.PollingSubscription,
    `Spec.RendererLiteral, `Proofs.RendererLiteralPolicy, `Proofs.Percentage, `Proofs.InaccessibleMessage,
    `Spec.CacheInvalidation, `Proofs.CacheInvalidation, `Proofs.InMemLeaseAdmission,
    `Spec.DispatcherWorker, `Proofs.DispatcherWorker,
    `Spec.DurableObjectCas, `Proofs.DurableObjectCas,
    `Spec.OutboundScheduler, `Proofs.OutboundScheduler,
    `Spec.DrafterPreviewAddress, `Proofs.DrafterPreviewAddress,
    `Spec.CommandRoute, `Proofs.CommandRoute,
    `Spec.OutboxHeartbeat, `Proofs.OutboxHeartbeat,
    `Spec.MultipartOccurrence, `Proofs.MultipartOccurrence,
    `Spec.DrafterTimerDeadline, `Proofs.DrafterTimerDeadline,
    `Proofs.UrlPrefix, `Proofs.ServerFailure,
    `Spec.StorageVersionAdmission, `Proofs.StorageVersionAdmission]

private def utf16TheoremEnvironmentMarker
    (env : Lean.Environment) (entry : Lean.Name × Lean.ConstantInfo) :
    Lean.Elab.Command.CommandElabM (Option String) := do
  let declName := entry.1
  let info := entry.2
  let moduleName? := (env.getModuleIdxFor? declName).bind fun moduleIdx =>
    (env.header.modules[moduleIdx]?).map fun module => module.module
  unless moduleName?.any utf16AuditSourceModules.contains do
    return none
  if utf16AxiomAuditAttr.hasTag env declName && !info.isTheorem then
    return some ("UTF16_ENV_NOT_THEOREM " ++ declName.toString)
  let userName := Lean.privateToUserName declName
  if !info.isTheorem then
    return none
  let some _ ← Lean.findDeclarationRanges? declName
    | if utf16AxiomAuditAttr.hasTag env declName then
        return some ("UTF16_ENV_NO_SOURCE_RANGE " ++ userName.toString)
      else
        return none
  let visibility := if Lean.isPrivateName declName then "private" else "public"
  if utf16AxiomAuditAttr.hasTag env declName then
    return some ("UTF16_ENV_THEOREM " ++ visibility ++ " " ++ userName.toString)
  return some ("UTF16_ENV_UNTAGGED_THEOREM " ++ visibility ++ " " ++ userName.toString)

/-!
Kernel-reported axiom audit for every public theorem in the UTF-16, NedoBot
wire-policy and dialogue store/return specifications, Aeneas bridge, and
production refinement proofs.
Keep this list in sync with verification/utf16/expected-lean-axioms.toml; the
Python gate checks both sets so deleting an audit command cannot silently
narrow coverage.
-/

#print axioms Teloxide.DrafterPreviewAddress.ordinary_iff_unaddressed
#print axioms Teloxide.DrafterPreviewAddress.business_diagnostic_wins
#print axioms Teloxide.DrafterPreviewAddress.legacy_and_modern_rejected_without_business
#print axioms teloxide_utf16_verification.model_drafter_preview_address.proof.refines
#print axioms Teloxide.OutboundScheduler.offset_characterization
#print axioms Teloxide.OutboundScheduler.shift_preserves_fifo
#print axioms Teloxide.OutboundScheduler.shift_fresh_after_live
#print axioms Teloxide.OutboundScheduler.dense_rank_preserves_fifo
#print axioms Teloxide.OutboundScheduler.dense_fresh_after_live
#print axioms Teloxide.OutboundScheduler.active_lane_never_retires
#print axioms Teloxide.OutboundScheduler.drained_lane_retires
#print axioms Teloxide.OutboundScheduler.retired_window_has_no_live_debt
#print axioms Teloxide.OutboundScheduler.live_entry_keeps_window
#print axioms Teloxide.OutboundScheduler.deadline_search_midpoint_progress
#print axioms Teloxide.OutboundScheduler.deadline_search_exits_at_max
#print axioms Teloxide.OutboundScheduler.deadline_recheck_does_not_expire
#print axioms Teloxide.OutboundScheduler.terminal_retry_at_deadline
#print axioms teloxide_utf16_verification.model_outbound_shift_preserves_fifo
#print axioms teloxide_utf16_verification.model_outbound_active_lane_retained
#print axioms teloxide_utf16_verification.model_outbound_live_window_retained
#print axioms teloxide_utf16_verification.model_outbound_shifted_sequence.proof.refines
#print axioms teloxide_utf16_verification.model_outbound_retire_lane.proof.refines
#print axioms teloxide_utf16_verification.model_outbound_retire_window.proof.refines
#print axioms Handoff.NedoBotUnblock.actorShapeCode_missing
#print axioms Handoff.NedoBotUnblock.actorShapeCode_user
#print axioms Handoff.NedoBotUnblock.actorShapeCode_chat_precedence
#print axioms Handoff.NedoBotUnblock.actorWireKeyCode_user_context_independent
#print axioms Handoff.NedoBotUnblock.actorWireKeyCode_chat_contextual
#print axioms Teloxide.Utf16.utf8Len_pos
#print axioms Teloxide.Utf16.utf8Len_le_four
#print axioms Teloxide.Utf16.utf16Len_pos
#print axioms Teloxide.Utf16.utf16Len_le_two
#print axioms Teloxide.Utf16.U16Prefix_strictMono
#print axioms Teloxide.Utf16.U8Prefix_strictMono
#print axioms Teloxide.Utf16.IsBoundary.unique
#print axioms Teloxide.Utf16.U8Prefix_le_U8
#print axioms Teloxide.Utf16.ByteOffset.functional
#print axioms Teloxide.Utf16.ByteOffset.byteOffset_le_U8
#print axioms Teloxide.Utf16.boundaries_length
#print axioms Teloxide.Utf16.boundaries_head
#print axioms Teloxide.Utf16.boundaries_ordered
#print axioms Teloxide.Utf16.boundaries_sorted
#print axioms Teloxide.Utf16.lookup_boundaries_eq_some_iff_byteOffset
#print axioms Teloxide.Utf16.lookup_boundaries_eq_none_iff_no_byteOffset
#print axioms Teloxide.Utf16.CheckedRange_ok_iff
#print axioms Teloxide.Utf16.CheckedRange_empty_of_zero
#print axioms Teloxide.Utf16.CheckedRange_overflow_of_sum_gt
#print axioms Teloxide.Utf16.byteOffset_val_eq_lookup
#print axioms Teloxide.Utf16.byteOffsetAt_eq_lookup
#print axioms Teloxide.Utf16.byteOffset_refines_text
#print axioms Teloxide.Utf16.representsTextBoundaries_strictlyIncreasing
#print axioms Teloxide.Utf16.byteRange_val_eq_checkedRangeOption
#print axioms teloxide_utf16_verification.utf16_offset.byte_offset_in_loop.spec
#print axioms teloxide_utf16_verification.utf16_offset.byte_offset_in.spec
#print axioms teloxide_utf16_verification.utf16_offset.byte_range_in.spec
#print axioms teloxide_utf16_verification.model_byte_offset_in.proof.refines
#print axioms teloxide_utf16_verification.model_byte_range_in.proof.refines
#print axioms teloxide_utf16_verification.model_byte_offset_in.proof.refines_text
#print axioms teloxide_utf16_verification.model_byte_range_in.proof.refines_text
#print axioms teloxide_utf16_verification.model_select_actor_shape.proof.refines
#print axioms teloxide_utf16_verification.model_actor_wire_key.proof.refines
#print axioms teloxide_utf16_verification.utf16_offset.byte_offset_in_loop.spec.mvcgen_spec
#print axioms teloxide_utf16_verification.utf16_offset.byte_offset_in.spec.mvcgen_spec
#print axioms teloxide_utf16_verification.utf16_offset.byte_range_in.spec.mvcgen_spec
#print axioms Teloxide.MessagePolicy.animation_document_alias_order
#print axioms Teloxide.MessagePolicy.venue_location_alias_order
#print axioms Teloxide.MessagePolicy.photo_live_photo_alias_order
#print axioms Teloxide.MessagePolicy.service_media_conflict_order
#print axioms Teloxide.MessagePolicy.input_content_shape_none
#print axioms Teloxide.MessagePolicy.input_content_shape_codes
#print axioms Teloxide.MessagePolicy.input_content_shape_conflicts
#print axioms Teloxide.MessagePolicy.inputContentShapeIndices_cons
#print axioms Teloxide.MessagePolicy.selectInputContentShapeLoopSpec_cons_false
#print axioms Teloxide.MessagePolicy.selectInputContentShapeLoopSpec_cons_true
#print axioms Teloxide.MessagePolicy.selectInputContentShapeLoopSpec_cons_true_from_zero
#print axioms Teloxide.MessagePolicy.text_does_not_own_caption_entities
#print axioms Teloxide.MessagePolicy.animation_owns_caption_entities
#print axioms Teloxide.MessagePolicy.animation_does_not_own_media_group_id
#print axioms Teloxide.MessagePolicy.paid_media_and_widget_ownership
#print axioms Teloxide.MessagePolicy.classifyDiscriminators_perm_of_valid
#print axioms teloxide_utf16_verification.message_policy.classify_candidate.spec
#print axioms teloxide_utf16_verification.message_policy.field_is_owned.spec
#print axioms teloxide_utf16_verification.message_policy.classify_discriminators_loop.spec
#print axioms teloxide_utf16_verification.message_policy.classify_candidate.spec.mvcgen_spec
#print axioms teloxide_utf16_verification.message_policy.field_is_owned.spec.mvcgen_spec
#print axioms teloxide_utf16_verification.message_policy.classify_discriminators_loop.spec.mvcgen_spec
#print axioms teloxide_utf16_verification.message_policy.select_input_content_shape_loop.spec
#print axioms teloxide_utf16_verification.message_policy.select_input_content_shape_loop.spec.mvcgen_spec
#print axioms teloxide_utf16_verification.model_classify_message_discriminators.proof.refines
#print axioms teloxide_utf16_verification.model_message_field_is_owned.proof.refines
#print axioms teloxide_utf16_verification.model_select_input_content_shape.proof.refines
#print axioms teloxide_utf16_verification.model_json_number_reconstruction.proof.refines
#print axioms teloxide_utf16_verification.model_discriminator_slot.proof.refines
#print axioms teloxide_utf16_verification.model_update_id_may_be_set.proof.refines
#print axioms teloxide_utf16_verification.model_observe_update_id.proof.refines
#print axioms teloxide_utf16_verification.model_update_id_value.proof.refines
#print axioms teloxide_utf16_verification.model_stored_update_action.proof.refines
#print axioms teloxide_utf16_verification.model_quarantine_ids_match.proof.refines

/-!
Discover source theorems by their defining module and declaration range,
independently of the audit attribute. The external checker rejects untagged
theorems and compares tagged declarations with the reviewed manifest. The
attribute therefore classifies declarations without defining audit coverage.
-/
run_cmd do
  let env ← Lean.getEnv
  let declarations := env.constants.map₁.toList ++ env.constants.map₂.toList
  let markerOptions ← declarations.mapM (utf16TheoremEnvironmentMarker env)
  let markers := markerOptions.filterMap id
  markers.forM fun marker => do
    Lean.logInfo m!"{marker}"
    pure PUnit.unit
#print axioms teloxide_utf16_verification.model_link_url_escape.proof.refines
#print axioms teloxide_utf16_verification.model_should_apply_default.proof.refines
#print axioms teloxide_utf16_verification.model_empty_json_object.proof.refines
#print axioms teloxide_utf16_verification.model_ephemeral_address.proof.refines
#print axioms teloxide_utf16_verification.model_sqlite_path.proof.refines
#print axioms Teloxide.RendererTagOrder.outer_opens_first
#print axioms Teloxide.RendererTagOrder.inner_closes_first
#print axioms Teloxide.RendererTagOrder.equal_span_reverses_close
#print axioms teloxide_utf16_verification.model_renderer_shared_edge_precedes.proof.refines
#print axioms teloxide_utf16_verification.model_renderer_outer_opens_first
#print axioms teloxide_utf16_verification.model_renderer_inner_closes_first
#print axioms teloxide_utf16_verification.model_message_link.proof.refines
#print axioms teloxide_utf16_verification.model_game_score_admission.proof.refines
#print axioms teloxide_utf16_verification.model_custom_emoji_open.proof.refines
#print axioms teloxide_utf16_verification.model_pre_close.proof.refines
#print axioms teloxide_utf16_verification.model_markdown_italic_needs_separator.proof.refines
#print axioms teloxide_utf16_verification.model_markdown_underline_needs_separator.proof.refines
#print axioms teloxide_utf16_verification.markdown_separator_policy.underline_needs_separator_loop.spec
#print axioms teloxide_utf16_verification.markdown_separator_policy.underline_needs_separator_loop.spec.mvcgen_spec
#print axioms Teloxide.GetOrDefault.freshPolicy_stored_equals_returned
#print axioms teloxide_utf16_verification.model_fresh_policy_u64.proof.refines
#print axioms teloxide_utf16_verification.get_or_default_spec.fresh_policy.bridge
#print axioms teloxide_utf16_verification.model_star_offset.proof.refines
#print axioms teloxide_utf16_verification.model_chat_permissions.proof.refines
#print axioms teloxide_utf16_verification.model_registration_name.proof.refines
#print axioms teloxide_utf16_verification.model_replace_help_username.proof.refines
#print axioms Teloxide.PollingSubscription.failed_preserves
#print axioms Teloxide.PollingSubscription.shutdown_preserves
#print axioms Teloxide.PollingSubscription.acknowledged_clears
#print axioms Teloxide.PollingSubscription.cleared_stays_clear
#print axioms teloxide_utf16_verification.model_polling_subscription.proof.refines
#print axioms Teloxide.PollingSubscription.drop_dispatch_consumes
#print axioms Teloxide.PollingSubscription.drop_no_rejection_cannot_rearm
#print axioms Teloxide.PollingSubscription.drop_rejection_rearms
#print axioms Teloxide.PollingSubscription.ordinary_request_preserves_drop_permission
#print axioms teloxide_utf16_verification.model_polling_drop_attempt.proof.refines

#print axioms teloxide_utf16_verification.model_renderer_markdown_reserved.proof.refines
#print axioms teloxide_utf16_verification.model_renderer_html_escape_kind.proof.refines
#print axioms Teloxide.RendererLiteral.markdown_roundtrip
#print axioms Teloxide.RendererLiteral.html_roundtrip
#print axioms Teloxide.RendererLiteral.markdown_non_ascii
#print axioms Teloxide.RendererLiteral.html_non_ascii
#print axioms teloxide_utf16_verification.model_percentage_checked_value.proof.refines
#print axioms teloxide_utf16_verification.model_inaccessible_message.proof.refines
#print axioms teloxide_utf16_verification.model_invalidates_cache.proof.refines
#print axioms teloxide_utf16_verification.model_drop_disposition.proof.refines

#print axioms teloxide_utf16_verification.model_inmem_lease_admission.proof.refines

#print axioms Teloxide.DispatcherWorker.release_clears_slot
#print axioms Teloxide.DispatcherWorker.observed_join_does_not_abort
#print axioms Teloxide.DispatcherWorker.abandonment_preserves_capability
#print axioms Teloxide.DispatcherWorker.repeated_release_does_not_abort
#print axioms Teloxide.DispatcherWorker.release_after_handoff
#print axioms teloxide_utf16_verification.model_dispatcher_worker_release.proof.refines

#print axioms Teloxide.DurableObjectCas.admit_preserves_exact_revision
#print axioms Teloxide.DurableObjectCas.admit_rejects_foreign_or_nonpositive
#print axioms Teloxide.DurableObjectCas.conditional_write_applied_iff
#print axioms Teloxide.DurableObjectCas.conditional_write_rejects_missing_tombstone_and_stale
#print axioms Teloxide.DurableObjectCas.conditional_write_exhausted_does_not_wrap
#print axioms Teloxide.DurableObjectCas.delete_recreate_does_not_revalidate
#print axioms teloxide_utf16_verification.model_durable_object_admitted_revision.proof.refines

#print axioms Teloxide.CommandRoute.legacy_preserves_route_and_arguments
#print axioms Teloxide.CommandRoute.legacy_error_never_falls_back
#print axioms Teloxide.CommandRoute.unique_iff_one_viable
#print axioms Teloxide.CommandRoute.ambiguous_iff_at_least_two
#print axioms Teloxide.CommandRoute.ambiguity_ignores_declaration_order
#print axioms Teloxide.CommandRoute.advance_select
#print axioms Teloxide.CommandRoute.fold_refines_selection
#print axioms teloxide_utf16_verification.model_command_route_step.proof.refines

#print axioms teloxide_utf16_verification.model_outbox_heartbeat.proof.refines
#print axioms Teloxide.MultipartOccurrence.keeps_iff_capacity_and_new
#print axioms Teloxide.MultipartOccurrence.collision_rebinds
#print axioms Teloxide.MultipartOccurrence.overflow_rebinds
#print axioms Teloxide.MultipartOccurrence.keep_only_distinct
#print axioms Teloxide.MultipartOccurrence.rebound_names_injective
#print axioms teloxide_utf16_verification.model_keep_attachment_name.proof.refines

#print axioms teloxide_utf16_verification.model_drafter_timer_deadline.proof.refines

#print axioms teloxide_utf16_verification.model_url_leading_scheme_colon.proof.refines

#print axioms teloxide_utf16_verification.model_server_failure_code.proof.refines

#print axioms Teloxide.StorageVersionAdmission.admits_iff
#print axioms teloxide_utf16_verification.model_storage_version_admission.proof.refines
