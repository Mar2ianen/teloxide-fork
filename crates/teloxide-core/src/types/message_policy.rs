//! Pure message-dispatch policy shared with the Aeneas verification crate.
//!
//! Discriminator codes are assigned in `message.rs`; the policy intentionally
//! operates on small integers so its production implementation can be
//! extracted without depending on Serde or JSON data structures.

/// No recognized content discriminator was present.
pub(crate) const NO_DISCRIMINATOR: u8 = 0;
/// More than one incompatible content discriminator was present.
pub(crate) const CONFLICTING_DISCRIMINATORS: u8 = u8::MAX;

pub(crate) const ANIMATION: u8 = 1;
pub(crate) const AUDIO: u8 = 2;
pub(crate) const CONTACT: u8 = 3;
pub(crate) const DOCUMENT: u8 = 4;
pub(crate) const PAID_MEDIA: u8 = 5;
pub(crate) const GAME: u8 = 6;
pub(crate) const VENUE: u8 = 7;
pub(crate) const LOCATION: u8 = 8;
pub(crate) const PHOTO: u8 = 9;
pub(crate) const LIVE_PHOTO: u8 = 10;
pub(crate) const RICH_MESSAGE: u8 = 11;
pub(crate) const WIDGET: u8 = 12;
pub(crate) const POLL: u8 = 13;
pub(crate) const CHECKLIST: u8 = 14;
pub(crate) const STICKER: u8 = 15;
pub(crate) const STORY: u8 = 16;
pub(crate) const TEXT: u8 = 17;
pub(crate) const VIDEO: u8 = 18;
pub(crate) const VIDEO_NOTE: u8 = 19;
pub(crate) const VOICE: u8 = 20;
pub(crate) const MIGRATION_TO: u8 = 21;
pub(crate) const MIGRATION_FROM: u8 = 22;

/// Service discriminators are assigned consecutively from this code.
pub(crate) const FIRST_SERVICE_DISCRIMINATOR: u8 = 32;
pub(crate) const LAST_MEDIA_DISCRIMINATOR: u8 = 22;

#[must_use]
pub(crate) fn is_media_discriminator(discriminator: u8) -> bool {
    (ANIMATION..=LAST_MEDIA_DISCRIMINATOR).contains(&discriminator)
}

pub(crate) const CAPTION: u8 = 100;
pub(crate) const CAPTION_ENTITIES: u8 = 101;
pub(crate) const ENTITIES: u8 = 102;
pub(crate) const LINK_PREVIEW_OPTIONS: u8 = 103;
pub(crate) const MEDIA_GROUP_ID: u8 = 104;
pub(crate) const SHOW_CAPTION_ABOVE_MEDIA: u8 = 105;
pub(crate) const HAS_MEDIA_SPOILER: u8 = 106;

/// Selects a single content discriminator, independent of input-key order.
///
/// Animation/document and venue/location are the only accepted pairs. Their
/// canonical selections are animation and venue respectively. Every other
/// multi-discriminator set is rejected.
#[must_use]
pub(crate) fn classify_discriminators(discriminators: &[u8]) -> u8 {
    let mut selected = NO_DISCRIMINATOR;
    let mut conflicting = false;
    let mut index = 0;

    while index < discriminators.len() {
        let candidate = discriminators[index];
        (selected, conflicting) = classify_candidate(selected, conflicting, candidate);
        index += 1;
    }

    if conflicting || selected == CONFLICTING_DISCRIMINATORS {
        CONFLICTING_DISCRIMINATORS
    } else {
        selected
    }
}

fn classify_candidate(selected: u8, conflicting: bool, candidate: u8) -> (u8, bool) {
    if selected == NO_DISCRIMINATOR {
        (candidate, conflicting)
    } else if candidate == selected {
        // Repeated codes are harmless to this pure helper. JSON duplicate
        // keys are rejected by UniqueJsonValue before this policy runs.
        (selected, conflicting)
    } else if (selected == ANIMATION && candidate == DOCUMENT)
        || (selected == DOCUMENT && candidate == ANIMATION)
    {
        (ANIMATION, conflicting)
    } else if (selected == VENUE && candidate == LOCATION)
        || (selected == LOCATION && candidate == VENUE)
    {
        (VENUE, conflicting)
    } else {
        (selected, true)
    }
}

/// Returns whether `field` is owned by the selected content variant.
///
/// Discriminator codes double as their field codes. The auxiliary field codes
/// above encode the fields explicitly shared by the corresponding media
/// variants; all other recognized fields must be rejected as orphaned.
#[must_use]
pub(crate) fn field_is_owned(selected: u8, field: u8) -> bool {
    if selected == field {
        return true;
    }

    if matches!(
        (selected, field),
        (ANIMATION, DOCUMENT) | (DOCUMENT, ANIMATION) | (VENUE, LOCATION) | (LOCATION, VENUE)
    ) {
        return true;
    }

    match field {
        CAPTION | CAPTION_ENTITIES => {
            matches!(
                selected,
                ANIMATION | AUDIO | DOCUMENT | PHOTO | LIVE_PHOTO | WIDGET | VIDEO | VOICE
            )
        }
        ENTITIES | LINK_PREVIEW_OPTIONS => selected == TEXT,
        MEDIA_GROUP_ID => matches!(selected, AUDIO | DOCUMENT | PHOTO | LIVE_PHOTO | VIDEO),
        SHOW_CAPTION_ABOVE_MEDIA | HAS_MEDIA_SPOILER => {
            matches!(selected, ANIMATION | PHOTO | LIVE_PHOTO | WIDGET | VIDEO)
        }
        _ => false,
    }
}
