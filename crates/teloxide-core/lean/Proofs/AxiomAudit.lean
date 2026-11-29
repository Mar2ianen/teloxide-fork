import Proofs.Utf16

/-!
Kernel-reported axiom audit for every public theorem in the UTF-16
specification, Aeneas bridge, and production refinement proof. Keep this list
in sync with verification/utf16/expected-lean-axioms.toml; the Python gate
checks both sets so deleting an audit command cannot silently narrow coverage.
-/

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
