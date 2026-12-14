//! Pure arithmetic and retirement policy used by the outbound scheduler.
//!
//! Heap lookups, window clocks and accounting, and lane ownership transitions
//! remain in their owning data structures.

pub(super) fn shifted_sequence(sequence: u64, minimum: u64) -> Option<u64> {
    sequence.checked_sub(minimum)
}

pub(super) fn retire_lane(pending_empty: bool, active_permits: usize) -> bool {
    pending_empty && active_permits == 0
}

pub(super) fn retire_window(remaining_debits: usize) -> bool {
    remaining_debits == 0
}
