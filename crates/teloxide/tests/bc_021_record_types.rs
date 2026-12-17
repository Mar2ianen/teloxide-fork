use serde::{de::DeserializeOwned, Serialize};
use telorite::types::{ChatAdministratorRights, StickerKind, UserRating};

fn cbor<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: &T) -> T {
    let encoded = serde_cbor::to_vec(value).unwrap();
    let result = serde_cbor::from_slice(&encoded).unwrap();
    assert_eq!(&result, value);
    result
}

#[test]
fn signed_rating_and_omitted_next_threshold_keep_their_cbor_shape() {
    let value = UserRating {
        level: -1,
        rating: -4,
        current_level_rating: (1_i64 << 32) + 1,
        next_level_rating: None,
    };
    let other = cbor(&value);
    assert_eq!(other.next_level_rating, None);
    assert_eq!(other.current_level_rating, (1_i64 << 32) + 1);
}

#[test]
fn administrator_rights_cbor_preserves_omitted_and_explicit_false() {
    let rights: ChatAdministratorRights = serde_json::from_value(serde_json::json!({
        "is_anonymous": false, "can_manage_chat": true, "can_delete_messages": false,
        "can_manage_video_chats": false, "can_restrict_members": false, "can_promote_members": false,
        "can_change_info": false, "can_invite_users": false, "can_post_stories": false,
        "can_edit_stories": true, "can_delete_stories": false
    })).unwrap();
    assert_eq!(cbor(&rights).can_manage_direct_messages, None);
    assert_eq!(
        cbor(&ChatAdministratorRights { can_manage_direct_messages: Some(false), ..rights })
            .can_manage_direct_messages,
        Some(false)
    );
}

#[test]
fn omitted_sticker_fields_do_not_discard_the_cbor_variant() {
    let _ = cbor(&StickerKind::Mask { mask_position: None });
    let _ = cbor(&StickerKind::CustomEmoji { custom_emoji_id: None });
}
