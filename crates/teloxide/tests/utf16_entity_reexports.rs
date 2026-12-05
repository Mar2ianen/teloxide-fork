use teloxide::types::{EntityRangeError, MessageEntity, MessageEntityRef, Utf16OffsetMap};

#[test]
fn facade_reexports_checked_utf16_entity_api() {
    let text = "😀x";
    let offset_map = Utf16OffsetMap::new(text);
    assert_eq!(offset_map.range(2, 1), Some(4..5));

    let valid = [MessageEntity::bold(2, 1)];
    assert_eq!(
        MessageEntityRef::parse_checked(text, &valid)
            .expect("valid UTF-16 entity ranges parse")
            .len(),
        1
    );

    let surrogate_split = [MessageEntity::bold(1, 1)];
    assert_eq!(
        MessageEntityRef::parse_checked(text, &surrogate_split)
            .expect_err("surrogate-splitting ranges are rejected")
            .reason,
        EntityRangeError::InvalidBoundary
    );
}
