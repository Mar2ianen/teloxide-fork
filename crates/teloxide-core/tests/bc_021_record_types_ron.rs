use serde::{de::DeserializeOwned, Serialize};
use teloxide_core::types::{ChatAdministratorRights, CustomEmojiId, StickerKind, UserRating};

fn assert_ron<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: &T) {
    let encoded = ron::to_string(value).unwrap();
    let decoded: T = ron::from_str(&encoded).unwrap();
    assert_eq!(&decoded, value, "{encoded}");
}

#[test]
fn signed_rating_and_optional_limit_round_trip_as_ron() {
    let rating = UserRating {
        level: -1,
        rating: -7,
        current_level_rating: i64::from(u32::MAX) + 1,
        next_level_rating: None,
    };
    assert_ron(&rating);
    assert_ron(&UserRating { next_level_rating: Some(0), ..rating });
}

#[test]
fn explicit_legacy_rights_migration_round_trips_as_ron() {
    let migrated = "(is_anonymous:false,can_manage_chat:true,can_delete_messages:false,\
                    can_manage_video_chats:false,can_restrict_members:false,can_promote_members:\
                    false,can_change_info:false,can_invite_users:false,can_post_stories:false,\
                    can_edit_stories:true,can_delete_stories:false,can_manage_direct_messages:\
                    Some(false))";
    let rights: ChatAdministratorRights = ron::from_str(migrated).unwrap();
    assert!(!rights.can_post_stories);
    assert!(rights.can_edit_stories);
    assert_eq!(rights.can_manage_direct_messages, Some(false));
    assert_ron(&rights);
}

#[test]
fn missing_and_present_emoji_ids_round_trip_as_ron() {
    assert_ron(&StickerKind::Mask { mask_position: None });
    assert_ron(&StickerKind::CustomEmoji { custom_emoji_id: None });
    assert_ron(&StickerKind::CustomEmoji { custom_emoji_id: Some(CustomEmojiId("id".into())) });
}
