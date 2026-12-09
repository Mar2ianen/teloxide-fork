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

/// Selects exactly one of the eight input-message-content shapes.
///
/// The returned code is the one-based index of the selected shape, `0` when
/// none is present, and [`CONFLICTING_DISCRIMINATORS`] for multiple shapes or
/// an invalid input length.
#[must_use]
pub(crate) fn select_input_content_shape(shapes: &[bool]) -> u8 {
    if shapes.len() != 8 {
        return CONFLICTING_DISCRIMINATORS;
    }

    let mut selected = NO_DISCRIMINATOR;
    let mut index = 0;
    while index < shapes.len() {
        if shapes[index] {
            if selected != NO_DISCRIMINATOR {
                return CONFLICTING_DISCRIMINATORS;
            }
            selected = match index {
                0 => 1,
                1 => 2,
                2 => 3,
                3 => 4,
                4 => 5,
                5 => 6,
                6 => 7,
                7 => 8,
                _ => CONFLICTING_DISCRIMINATORS,
            };
        }
        index += 1;
    }
    selected
}

/// Returns whether a one-member map may be offered to `serde_json::Number`
/// for number reconstruction.
///
/// The arbitrary-precision number representation is a serde_json convention;
/// non-human-readable formats such as CBOR must keep ordinary maps as objects.
#[must_use]
pub(crate) fn should_attempt_json_number_reconstruction(
    human_readable: bool,
    member_count: usize,
) -> bool {
    human_readable && member_count == 1
}

pub(crate) const CAPTION: u8 = 100;
pub(crate) const CAPTION_ENTITIES: u8 = 101;
pub(crate) const ENTITIES: u8 = 102;
pub(crate) const LINK_PREVIEW_OPTIONS: u8 = 103;
pub(crate) const MEDIA_GROUP_ID: u8 = 104;
pub(crate) const SHOW_CAPTION_ABOVE_MEDIA: u8 = 105;
pub(crate) const HAS_MEDIA_SPOILER: u8 = 106;

/// Returns the slot that [`push_discriminator`] may write, or `None` when the
/// buffer has no free slot at `count`.
#[must_use]
pub(crate) fn discriminator_slot(buffer_len: usize, count: usize) -> Option<usize> {
    if count < buffer_len {
        Some(count)
    } else {
        None
    }
}

/// Appends one discriminator without indexing beyond the supplied buffer.
///
/// The returned count is the next free index; `None` leaves the buffer
/// unchanged when `count` is outside its bounds.
#[must_use]
pub(crate) fn push_discriminator(
    buffer: &mut [u8],
    count: usize,
    discriminator: u8,
) -> Option<usize> {
    let slot = discriminator_slot(buffer.len(), count)?;
    buffer[slot] = discriminator;
    Some(slot + 1)
}

/// Selects a single content discriminator, independent of input-key order.
///
/// Animation/document, venue/location, and photo/live-photo are the accepted
/// compatibility pairs. Their canonical selections are animation, venue, and
/// live photo respectively. Every other multi-discriminator set is rejected.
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
    } else if (selected == PHOTO && candidate == LIVE_PHOTO)
        || (selected == LIVE_PHOTO && candidate == PHOTO)
    {
        (LIVE_PHOTO, conflicting)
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
        (ANIMATION, DOCUMENT)
            | (DOCUMENT, ANIMATION)
            | (VENUE, LOCATION)
            | (LOCATION, VENUE)
            | (PHOTO, LIVE_PHOTO)
            | (LIVE_PHOTO, PHOTO)
    ) {
        return true;
    }

    match field {
        CAPTION | CAPTION_ENTITIES => {
            matches!(
                selected,
                ANIMATION
                    | AUDIO
                    | DOCUMENT
                    | PAID_MEDIA
                    | PHOTO
                    | LIVE_PHOTO
                    | WIDGET
                    | VIDEO
                    | VOICE
            )
        }
        ENTITIES | LINK_PREVIEW_OPTIONS => selected == TEXT,
        MEDIA_GROUP_ID => matches!(selected, AUDIO | DOCUMENT | PHOTO | LIVE_PHOTO | VIDEO),
        SHOW_CAPTION_ABOVE_MEDIA => {
            matches!(selected, ANIMATION | PAID_MEDIA | PHOTO | LIVE_PHOTO | WIDGET | VIDEO)
        }
        HAS_MEDIA_SPOILER => matches!(selected, ANIMATION | PHOTO | LIVE_PHOTO | VIDEO),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_content_shape_selection_accepts_exactly_one_of_eight() {
        assert_eq!(select_input_content_shape(&[false; 8]), NO_DISCRIMINATOR);
        assert_eq!(select_input_content_shape(&[true]), CONFLICTING_DISCRIMINATORS);
        assert_eq!(select_input_content_shape(&[false; 9]), CONFLICTING_DISCRIMINATORS);

        for selected in 0..8 {
            let mut shapes = [false; 8];
            shapes[selected] = true;
            assert_eq!(select_input_content_shape(&shapes), selected as u8 + 1);
        }

        for left in 0..8 {
            for right in left + 1..8 {
                let mut shapes = [false; 8];
                shapes[left] = true;
                shapes[right] = true;
                assert_eq!(select_input_content_shape(&shapes), CONFLICTING_DISCRIMINATORS);
            }
        }
    }

    #[test]
    fn json_number_reconstruction_requires_human_readable_single_member_map() {
        assert!(should_attempt_json_number_reconstruction(true, 1));
        assert!(!should_attempt_json_number_reconstruction(false, 1));
        assert!(!should_attempt_json_number_reconstruction(true, 0));
        assert!(!should_attempt_json_number_reconstruction(true, 2));
    }

    const AUXILIARY_FIELDS: &[u8] = &[
        CAPTION,
        CAPTION_ENTITIES,
        ENTITIES,
        LINK_PREVIEW_OPTIONS,
        MEDIA_GROUP_ID,
        SHOW_CAPTION_ABOVE_MEDIA,
        HAS_MEDIA_SPOILER,
    ];

    #[test]
    fn discriminator_slot_never_exceeds_the_buffer() {
        assert_eq!(discriminator_slot(2, 0), Some(0));
        assert_eq!(discriminator_slot(2, 1), Some(1));
        assert_eq!(discriminator_slot(2, 2), None);
        assert_eq!(discriminator_slot(2, usize::MAX), None);
        assert_eq!(discriminator_slot(0, 0), None);
    }

    #[test]
    fn discriminator_buffer_push_checks_bounds_before_writing() {
        let mut buffer = [0; 2];
        assert_eq!(push_discriminator(&mut buffer, 0, ANIMATION), Some(1));
        assert_eq!(buffer, [ANIMATION, 0]);
        assert_eq!(push_discriminator(&mut buffer, 1, DOCUMENT), Some(2));
        assert_eq!(buffer, [ANIMATION, DOCUMENT]);

        assert_eq!(push_discriminator(&mut buffer, 2, VIDEO), None);
        assert_eq!(buffer, [ANIMATION, DOCUMENT]);
        assert_eq!(push_discriminator(&mut buffer, usize::MAX, VIDEO), None);
        assert_eq!(buffer, [ANIMATION, DOCUMENT]);
    }

    /// The complete policy matrix. Keeping it explicit catches accidental
    /// widening or narrowing of ownership independently of the Serde structs.
    #[test]
    fn field_ownership_matrix_is_explicit() {
        let media = [
            (
                ANIMATION,
                &[CAPTION, CAPTION_ENTITIES, SHOW_CAPTION_ABOVE_MEDIA, HAS_MEDIA_SPOILER][..],
            ),
            (AUDIO, &[CAPTION, CAPTION_ENTITIES, MEDIA_GROUP_ID][..]),
            (CONTACT, &[][..]),
            (DOCUMENT, &[CAPTION, CAPTION_ENTITIES, MEDIA_GROUP_ID][..]),
            (PAID_MEDIA, &[CAPTION, CAPTION_ENTITIES, SHOW_CAPTION_ABOVE_MEDIA][..]),
            (GAME, &[][..]),
            (VENUE, &[][..]),
            (LOCATION, &[][..]),
            (
                PHOTO,
                &[
                    CAPTION,
                    CAPTION_ENTITIES,
                    MEDIA_GROUP_ID,
                    SHOW_CAPTION_ABOVE_MEDIA,
                    HAS_MEDIA_SPOILER,
                ][..],
            ),
            (
                LIVE_PHOTO,
                &[
                    CAPTION,
                    CAPTION_ENTITIES,
                    MEDIA_GROUP_ID,
                    SHOW_CAPTION_ABOVE_MEDIA,
                    HAS_MEDIA_SPOILER,
                ][..],
            ),
            (RICH_MESSAGE, &[][..]),
            (WIDGET, &[CAPTION, CAPTION_ENTITIES, SHOW_CAPTION_ABOVE_MEDIA][..]),
            (POLL, &[][..]),
            (CHECKLIST, &[][..]),
            (STICKER, &[][..]),
            (STORY, &[][..]),
            (TEXT, &[ENTITIES, LINK_PREVIEW_OPTIONS][..]),
            (
                VIDEO,
                &[
                    CAPTION,
                    CAPTION_ENTITIES,
                    MEDIA_GROUP_ID,
                    SHOW_CAPTION_ABOVE_MEDIA,
                    HAS_MEDIA_SPOILER,
                ][..],
            ),
            (VIDEO_NOTE, &[][..]),
            (VOICE, &[CAPTION, CAPTION_ENTITIES][..]),
            (MIGRATION_TO, &[][..]),
            (MIGRATION_FROM, &[][..]),
        ];

        for (selected, owned) in media {
            for &field in AUXILIARY_FIELDS {
                assert_eq!(
                    field_is_owned(selected, field),
                    owned.contains(&field),
                    "unexpected ownership for selected={selected}, field={field}"
                );
            }
        }

        for selected in FIRST_SERVICE_DISCRIMINATOR..100 {
            for &field in AUXILIARY_FIELDS {
                assert!(
                    !field_is_owned(selected, field),
                    "service discriminator {selected} must not own auxiliary field {field}"
                );
            }
        }
    }

    #[test]
    fn compatibility_pairs_are_the_only_multi_discriminator_sets() {
        for left in [
            ANIMATION,
            AUDIO,
            CONTACT,
            DOCUMENT,
            PAID_MEDIA,
            GAME,
            VENUE,
            LOCATION,
            PHOTO,
            LIVE_PHOTO,
            RICH_MESSAGE,
            WIDGET,
            POLL,
            CHECKLIST,
            STICKER,
            STORY,
            TEXT,
            VIDEO,
            VIDEO_NOTE,
            VOICE,
            MIGRATION_TO,
            MIGRATION_FROM,
        ] {
            for right in [
                ANIMATION,
                AUDIO,
                CONTACT,
                DOCUMENT,
                PAID_MEDIA,
                GAME,
                VENUE,
                LOCATION,
                PHOTO,
                LIVE_PHOTO,
                RICH_MESSAGE,
                WIDGET,
                POLL,
                CHECKLIST,
                STICKER,
                STORY,
                TEXT,
                VIDEO,
                VIDEO_NOTE,
                VOICE,
                MIGRATION_TO,
                MIGRATION_FROM,
            ] {
                let expected = if left == right {
                    left
                } else if matches!((left, right), (ANIMATION, DOCUMENT) | (DOCUMENT, ANIMATION)) {
                    ANIMATION
                } else if matches!((left, right), (VENUE, LOCATION) | (LOCATION, VENUE)) {
                    VENUE
                } else if matches!((left, right), (PHOTO, LIVE_PHOTO) | (LIVE_PHOTO, PHOTO)) {
                    LIVE_PHOTO
                } else {
                    CONFLICTING_DISCRIMINATORS
                };
                assert_eq!(
                    classify_discriminators(&[left, right]),
                    expected,
                    "unexpected classification for {left} then {right}"
                );
                assert_eq!(
                    classify_discriminators(&[right, left]),
                    expected,
                    "classification must be order-invariant for {left} and {right}"
                );
            }
        }
    }

    #[test]
    fn photo_and_live_photo_select_live_photo_in_either_order() {
        assert_eq!(classify_discriminators(&[PHOTO, LIVE_PHOTO]), LIVE_PHOTO);
        assert_eq!(classify_discriminators(&[LIVE_PHOTO, PHOTO]), LIVE_PHOTO);
        assert!(field_is_owned(LIVE_PHOTO, PHOTO));
        assert!(field_is_owned(PHOTO, LIVE_PHOTO));
    }
}
