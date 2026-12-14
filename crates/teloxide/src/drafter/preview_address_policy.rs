//! Address admission for temporary messages edited by ordinary chat/message ID.

pub(super) enum PreviewAddress {
    Ordinary,
    Business,
    Ephemeral,
}

pub(super) fn classify_preview_address(
    business: bool,
    modern_ephemeral: bool,
    legacy_receiver: bool,
    legacy_callback: bool,
) -> PreviewAddress {
    if business {
        PreviewAddress::Business
    } else if modern_ephemeral || legacy_receiver || legacy_callback {
        PreviewAddress::Ephemeral
    } else {
        PreviewAddress::Ordinary
    }
}
