//! Pure policies for parsed update identifiers and stored-update transitions.
//!
//! The Serde visitors and JSON representation remain outside this module. The
//! helpers operate only after Serde has supplied a typed `u32` identifier or
//! parsed persistence fields.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UpdateIdState {
    Missing,
    Unique(u32),
    Duplicate,
}

#[must_use]
pub(crate) fn update_id_may_be_set(state: UpdateIdState) -> bool {
    matches!(state, UpdateIdState::Missing)
}

#[must_use]
pub(crate) fn observe_update_id(state: UpdateIdState, value: u32) -> UpdateIdState {
    match state {
        UpdateIdState::Missing => UpdateIdState::Unique(value),
        UpdateIdState::Unique(_) | UpdateIdState::Duplicate => UpdateIdState::Duplicate,
    }
}

#[must_use]
pub(crate) fn update_id_value(state: UpdateIdState) -> Option<u32> {
    match state {
        UpdateIdState::Unique(value) => Some(value),
        UpdateIdState::Missing | UpdateIdState::Duplicate => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StoredUpdateWireKind {
    Update,
    Quarantined,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StoredUpdateAction {
    DecodeUpdate,
    DecodeQuarantined,
    Reject,
}

#[must_use]
pub(crate) fn stored_update_header_valid(format: &[u8], version: u8) -> bool {
    format == b"teloxide.stored-update" && version == 1
}

/// Selects the persistence decode transition after the envelope fields have
/// been parsed by Serde. The raw payload and its ID are validated separately.
#[must_use]
pub(crate) fn stored_update_action(
    header_valid: bool,
    kind: StoredUpdateWireKind,
    has_update: bool,
    has_update_id: bool,
    has_raw: bool,
) -> StoredUpdateAction {
    if !header_valid {
        return StoredUpdateAction::Reject;
    }

    match kind {
        StoredUpdateWireKind::Update if has_update && !has_update_id && !has_raw => {
            StoredUpdateAction::DecodeUpdate
        }
        StoredUpdateWireKind::Quarantined if !has_update && has_update_id && has_raw => {
            StoredUpdateAction::DecodeQuarantined
        }
        StoredUpdateWireKind::Update
        | StoredUpdateWireKind::Quarantined
        | StoredUpdateWireKind::Other => StoredUpdateAction::Reject,
    }
}

#[must_use]
pub(crate) fn quarantine_ids_match(stored_id: u32, payload_id: u32) -> bool {
    stored_id == payload_id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_id_state_accepts_one_typed_id_only() {
        let missing = UpdateIdState::Missing;
        assert!(update_id_may_be_set(missing));
        let unique = observe_update_id(missing, u32::MAX);
        assert_eq!(unique, UpdateIdState::Unique(u32::MAX));
        assert!(!update_id_may_be_set(unique));
        assert_eq!(update_id_value(unique), Some(u32::MAX));

        let duplicate = observe_update_id(unique, 0);
        assert_eq!(duplicate, UpdateIdState::Duplicate);
        assert!(!update_id_may_be_set(duplicate));
        assert_eq!(update_id_value(duplicate), None);
        assert_eq!(update_id_value(missing), None);
    }

    #[test]
    fn stored_update_action_requires_exact_shape_and_header() {
        assert_eq!(
            stored_update_action(true, StoredUpdateWireKind::Update, true, false, false),
            StoredUpdateAction::DecodeUpdate
        );
        assert_eq!(
            stored_update_action(true, StoredUpdateWireKind::Quarantined, false, true, true),
            StoredUpdateAction::DecodeQuarantined
        );
        assert_eq!(
            stored_update_action(false, StoredUpdateWireKind::Quarantined, false, true, true),
            StoredUpdateAction::Reject
        );
        assert_eq!(
            stored_update_action(true, StoredUpdateWireKind::Other, false, false, false),
            StoredUpdateAction::Reject
        );
        assert_eq!(
            stored_update_action(true, StoredUpdateWireKind::Update, true, true, false),
            StoredUpdateAction::Reject
        );
    }

    #[test]
    fn quarantine_ids_must_match_exactly() {
        assert!(quarantine_ids_match(0, 0));
        assert!(quarantine_ids_match(u32::MAX, u32::MAX));
        assert!(!quarantine_ids_match(7, 8));
    }
}
