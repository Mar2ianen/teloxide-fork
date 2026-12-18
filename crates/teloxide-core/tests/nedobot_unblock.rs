use std::collections::HashSet;

use proptest::prelude::*;
use serde::{
    de::{Error as _, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use teloxide_core::types::{
    Animation, Audio, MediaKind, Message, MessageApiKwargs, MessageKind, MessageReactionUpdated,
    PollAnswer, RichBlock, RichBlockKind, RichMessage, SuggestedPostInfo, UnknownMessageContent,
    Update, UpdateKind, Video, Voice,
};

const CHAT: &str = r#"{"id":-1000000000042,"type":"supergroup","title":"Fixture"}"#;
const USER: &str = r#"{"id":42,"is_bot":false,"first_name":"Fixture"}"#;

fn with_field(object: &str, field: &str, value: &str) -> String {
    assert!(object.ends_with('}'));
    format!("{},\"{field}\":{value}}}", &object[..object.len() - 1])
}

fn assert_mime_states<T>(object_without_mime: &str, has_mime: impl Fn(&T) -> bool)
where
    T: for<'de> Deserialize<'de>,
{
    let missing: T = serde_json::from_str(object_without_mime).unwrap();
    assert!(!has_mime(&missing));

    let null = with_field(object_without_mime, "mime_type", "null");
    let explicit_null: T = serde_json::from_str(&null).unwrap();
    assert!(!has_mime(&explicit_null));

    let valid = with_field(object_without_mime, "mime_type", r#""application/octet-stream""#);
    let parsed: T = serde_json::from_str(&valid).unwrap();
    assert!(has_mime(&parsed));

    for malformed in [r#""not a mime""#, "17"] {
        let invalid = with_field(object_without_mime, "mime_type", malformed);
        assert!(
            serde_json::from_str::<T>(&invalid).is_err(),
            "malformed MIME must remain an error: {invalid}"
        );
    }
}

#[test]
fn nb01_optional_media_mime_states() {
    assert_mime_states::<Animation>(
        r#"{"file_id":"file","file_unique_id":"unique","width":16,"height":16,"duration":1}"#,
        |media| media.mime_type.is_some(),
    );
    assert_mime_states::<Audio>(
        r#"{"file_id":"file","file_unique_id":"unique","duration":1}"#,
        |media| media.mime_type.is_some(),
    );
    assert_mime_states::<Video>(
        r#"{"file_id":"file","file_unique_id":"unique","width":16,"height":16,"duration":1}"#,
        |media| media.mime_type.is_some(),
    );
    assert_mime_states::<Voice>(
        r#"{"file_id":"file","file_unique_id":"unique","duration":1}"#,
        |media| media.mime_type.is_some(),
    );
}

fn update_with_media(field: &str, media: &str) -> Update {
    let wire = format!(
        r#"{{"update_id":123,"message":{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"{field}":{media}}}}}"#
    );
    serde_json::from_str(&wire).unwrap()
}

#[test]
fn nb01_omitted_media_mime_survives_message_and_update_decoding() {
    let update = update_with_media(
        "animation",
        r#"{"file_id":"file","file_unique_id":"unique","width":16,"height":16,"duration":1}"#,
    );
    let UpdateKind::Message(message) = update.kind else { panic!("expected message update") };
    assert!(matches!(
        message.kind(),
        MessageKind::Common(common)
            if matches!(&common.media_kind, MediaKind::Animation(media) if media.animation.mime_type.is_none())
    ));

    let update =
        update_with_media("audio", r#"{"file_id":"file","file_unique_id":"unique","duration":1}"#);
    let UpdateKind::Message(message) = update.kind else { panic!("expected message update") };
    assert!(matches!(
        message.kind(),
        MessageKind::Common(common)
            if matches!(&common.media_kind, MediaKind::Audio(media) if media.audio.mime_type.is_none())
    ));

    let update = update_with_media(
        "video",
        r#"{"file_id":"file","file_unique_id":"unique","width":16,"height":16,"duration":1}"#,
    );
    let UpdateKind::Message(message) = update.kind else { panic!("expected message update") };
    assert!(matches!(
        message.kind(),
        MessageKind::Common(common)
            if matches!(&common.media_kind, MediaKind::Video(media) if media.video.mime_type.is_none())
    ));

    let update =
        update_with_media("voice", r#"{"file_id":"file","file_unique_id":"unique","duration":1}"#);
    let UpdateKind::Message(message) = update.kind else { panic!("expected message update") };
    assert!(matches!(
        message.kind(),
        MessageKind::Common(common)
            if matches!(&common.media_kind, MediaKind::Voice(media) if media.voice.mime_type.is_none())
    ));
}

#[test]
fn nb01_optional_custom_adapters_have_omission_and_malformed_value_coverage() {
    let absent: SuggestedPostInfo =
        serde_json::from_str(r#"{"state":"pending"}"#).expect("send_date is optional");
    assert!(absent.send_date.is_none());

    let explicit_null: SuggestedPostInfo =
        serde_json::from_str(r#"{"state":"pending","send_date":null}"#).unwrap();
    assert!(explicit_null.send_date.is_none());

    let valid: SuggestedPostInfo =
        serde_json::from_str(r#"{"state":"pending","send_date":1700000000}"#).unwrap();
    assert_eq!(valid.send_date.unwrap().timestamp(), 1_700_000_000);
    for malformed in [
        r#"{"state":"pending","send_date":"not a timestamp"}"#,
        r#"{"state":"pending","send_date":17.5}"#,
    ] {
        assert!(serde_json::from_str::<SuggestedPostInfo>(malformed).is_err());
    }
}

fn reaction_wire(actor_fields: &str) -> String {
    let actor_fields =
        if actor_fields.is_empty() { String::new() } else { format!(",{actor_fields}") };
    format!(
        r#"{{"chat":{CHAT},"message_id":7{actor_fields},"date":1700000000,"old_reaction":[],"new_reaction":[{{"type":"emoji","emoji":"👍"}}]}}"#
    )
}

fn poll_wire(voter_fields: &str) -> String {
    let voter_fields =
        if voter_fields.is_empty() { String::new() } else { format!(",{voter_fields}") };
    format!(r#"{{"poll_id":"poll","option_ids":[]{voter_fields}}}"#)
}

#[test]
fn nb02_missing_reaction_actor_is_an_error_not_a_panic() {
    assert!(serde_json::from_str::<MessageReactionUpdated>(&reaction_wire("")).is_err());
    assert!(serde_json::from_str::<MessageReactionUpdated>(&reaction_wire(
        r#""user":null,"actor_chat":null"#
    ))
    .is_err());

    let update = format!(r#"{{"update_id":123,"message_reaction":{}}}"#, reaction_wire(""));
    let decoded: Update = serde_json::from_str(&update).unwrap();
    assert_eq!(decoded.id.0, 123);
    assert!(
        matches!(&decoded.kind, UpdateKind::Error(raw) if raw.get("message_reaction").is_some()),
        "malformed known updates are explicitly quarantined, not decoded as valid"
    );
}

fn assert_serialized_actor_wrapper(wire: &str, wrapper: &str, other_wrapper: &str) {
    serde_json::from_str::<NoDuplicateKeys>(wire)
        .expect("serialized wire must contain no duplicate decoded object keys");
    let value: serde_json::Value = serde_json::from_str(wire).unwrap();
    assert!(value.get(wrapper).is_some(), "missing {wrapper} wrapper: {wire}");
    assert!(value.get(other_wrapper).is_none(), "unexpected {other_wrapper}: {wire}");
    assert!(value.get("id").is_none(), "actor fields leaked into the enclosing object: {wire}");
}

#[test]
fn nb02_reaction_actor_uses_contextual_wire_wrappers_and_roundtrips() {
    for (actor_fields, wrapper, other_wrapper) in [
        (format!(r#""user":{USER}"#), "user", "actor_chat"),
        (format!(r#""actor_chat":{CHAT}"#), "actor_chat", "user"),
    ] {
        let decoded: MessageReactionUpdated =
            serde_json::from_str(&reaction_wire(&actor_fields)).unwrap();
        let encoded = serde_json::to_string(&decoded).unwrap();
        assert_serialized_actor_wrapper(&encoded, wrapper, other_wrapper);
        let roundtrip: MessageReactionUpdated = serde_json::from_str(&encoded).unwrap();
        assert_eq!(roundtrip, decoded);
    }

    let both = reaction_wire(&format!(r#""user":{USER},"actor_chat":{CHAT}"#));
    let decoded: MessageReactionUpdated = serde_json::from_str(&both).unwrap();
    assert!(decoded.actor.is_chat(), "actor_chat keeps its existing precedence");
    let encoded = serde_json::to_string(&decoded).unwrap();
    assert_serialized_actor_wrapper(&encoded, "actor_chat", "user");

    let reversed_both = reaction_wire(&format!(r#""actor_chat":{CHAT},"user":{USER}"#));
    let reversed: MessageReactionUpdated = serde_json::from_str(&reversed_both).unwrap();
    assert_eq!(reversed, decoded);

    let update_wire = format!(
        r#"{{"update_id":123,"message_reaction":{}}}"#,
        reaction_wire(&format!(r#""user":{USER}"#))
    );
    let update: Update = serde_json::from_str(&update_wire).unwrap();
    assert!(matches!(update.kind, UpdateKind::MessageReaction(_)));
    let encoded = serde_json::to_string(&update).unwrap();
    serde_json::from_str::<NoDuplicateKeys>(&encoded).unwrap();
    let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert!(value["message_reaction"].get("user").is_some());
    assert!(value["message_reaction"].get("id").is_none());
}

#[test]
fn nb02_poll_voter_uses_contextual_wire_wrappers_and_roundtrips() {
    for (voter_fields, wrapper, other_wrapper) in [
        (format!(r#""user":{USER}"#), "user", "voter_chat"),
        (format!(r#""voter_chat":{CHAT}"#), "voter_chat", "user"),
    ] {
        let decoded: PollAnswer = serde_json::from_str(&poll_wire(&voter_fields)).unwrap();
        let encoded = serde_json::to_string(&decoded).unwrap();
        assert_serialized_actor_wrapper(&encoded, wrapper, other_wrapper);
        let roundtrip: PollAnswer = serde_json::from_str(&encoded).unwrap();
        assert_eq!(roundtrip, decoded);
    }

    let both = poll_wire(&format!(r#""user":{USER},"voter_chat":{CHAT}"#));
    let decoded: PollAnswer = serde_json::from_str(&both).unwrap();
    assert!(decoded.voter.is_chat(), "voter_chat keeps its existing precedence");
    let encoded = serde_json::to_string(&decoded).unwrap();
    assert_serialized_actor_wrapper(&encoded, "voter_chat", "user");

    let reversed_both = poll_wire(&format!(r#""voter_chat":{CHAT},"user":{USER}"#));
    let reversed: PollAnswer = serde_json::from_str(&reversed_both).unwrap();
    assert_eq!(reversed, decoded);

    let update_wire =
        format!(r#"{{"update_id":123,"poll_answer":{}}}"#, poll_wire(&format!(r#""user":{USER}"#)));
    let update: Update = serde_json::from_str(&update_wire).unwrap();
    assert!(matches!(update.kind, UpdateKind::PollAnswer(_)));
    let encoded = serde_json::to_string(&update).unwrap();
    serde_json::from_str::<NoDuplicateKeys>(&encoded).unwrap();
    let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert!(value["poll_answer"].get("user").is_some());
    assert!(value["poll_answer"].get("id").is_none());
}

#[test]
fn nb02_malformed_known_actors_are_not_ignored_when_a_sibling_is_valid() {
    let malformed_reaction = reaction_wire(&format!(r#""user":17,"actor_chat":{CHAT}"#));
    assert!(serde_json::from_str::<MessageReactionUpdated>(&malformed_reaction).is_err());

    let malformed_poll = poll_wire(&format!(r#""user":17,"voter_chat":{CHAT}"#));
    assert!(serde_json::from_str::<PollAnswer>(&malformed_poll).is_err());
}

#[test]
fn nb03_unknown_message_content_is_preserved_without_becoming_typed_text() {
    let wire = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"future_content":{{"opaque":"private-unknown-value"}}}}"#
    );
    let message: Message = serde_json::from_str(&wire)
        .expect("unknown message content should have an explicit preservation state");
    assert!(matches!(message.kind(), MessageKind::Unknown(_)));
    assert_eq!(message.text(), None);
    assert_eq!(message.caption(), None);
    let debug = format!("{message:?}");
    assert!(
        !debug.contains("future_content") && !debug.contains("private-unknown-value"),
        "default Debug must not reveal opaque unknown payloads"
    );

    let encoded = serde_json::to_string(&message).unwrap();
    serde_json::from_str::<NoDuplicateKeys>(&encoded).unwrap();
    let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(value["future_content"]["opaque"], "private-unknown-value");
    let decoded: Message = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, message);

    let unknown_with_common_metadata = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"author_signature":"anonymous","future_content":{{"opaque":"private-unknown-value"}}}}"#
    );
    let message_with_metadata: Message =
        serde_json::from_str(&unknown_with_common_metadata).unwrap();
    assert!(matches!(message_with_metadata.kind, MessageKind::Unknown(_)));
    let metadata_roundtrip: Message =
        serde_json::from_str(&serde_json::to_string(&message_with_metadata).unwrap()).unwrap();
    assert_eq!(metadata_roundtrip, message_with_metadata);

    let update_wire = format!(r#"{{"update_id":123,"message":{wire}}}"#);
    let update: Update = serde_json::from_str(&update_wire).unwrap();
    assert!(matches!(
        &update.kind,
        UpdateKind::Message(message) if matches!(message.kind(), MessageKind::Unknown(_))
    ));
    assert_eq!(update.id.0, 123);
    let update_roundtrip: Update =
        serde_json::from_str(&serde_json::to_string(&update).unwrap()).unwrap();
    assert_eq!(update_roundtrip, update);

    let mut manually_unknown: Message = serde_json::from_str(&wire).unwrap();
    manually_unknown.kind = MessageKind::Unknown(
        UnknownMessageContent::try_new(serde_json::Map::from_iter([(
            "future_content".to_owned(),
            serde_json::json!({"opaque": "still opaque"}),
        )]))
        .unwrap(),
    );
    assert_eq!(manually_unknown.text(), None);
    assert_eq!(manually_unknown.caption(), None);
    assert!(serde_json::to_string(&manually_unknown).is_ok());
    assert!(UnknownMessageContent::try_new(serde_json::Map::new()).is_err());
    assert!(
        UnknownMessageContent::try_new(serde_json::Map::from_iter([(
            "text".to_owned(),
            serde_json::json!("opaque"),
        )]))
        .is_err(),
        "manual unknown content must not shadow known Telegram fields"
    );
}

#[test]
fn nb03_media_discriminators_are_explicit_and_reject_conflicts() {
    let video =
        r#"{"file_id":"file","file_unique_id":"unique","width":10,"height":10,"duration":1}"#;
    let conflicting = [
        format!(
            r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"text":"body","video":{video}}}"#
        ),
        format!(
            r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"video":{video},"text":"body"}}"#
        ),
    ];
    for wire in conflicting {
        assert!(
            serde_json::from_slice::<Message>(wire.as_bytes()).is_err(),
            "multiple unrelated media discriminators must not be resolved by enum order"
        );
    }

    let animation_document = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"animation":{{"file_id":"animation","file_unique_id":"unique","width":10,"height":10,"duration":1}},"document":{{"file_id":"document","file_unique_id":"unique"}}}}"#
    );
    let animation: Message = serde_json::from_str(&animation_document).unwrap();
    assert!(matches!(
        &animation.kind,
        MessageKind::Common(common) if matches!(common.media_kind, MediaKind::Animation(_))
    ));
    let animation_value = serde_json::to_value(&animation).unwrap();
    assert!(animation_value.get("animation").is_some());
    assert!(animation_value.get("document").is_none());

    let venue_location = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"venue":{{"location":{{"latitude":1.0,"longitude":2.0}},"title":"title","address":"address"}},"location":{{"latitude":1.0,"longitude":2.0}}}}"#
    );
    let venue: Message = serde_json::from_str(&venue_location).unwrap();
    assert!(matches!(
        &venue.kind,
        MessageKind::Common(common) if matches!(common.media_kind, MediaKind::Venue(_))
    ));
    let venue_value = serde_json::to_value(&venue).unwrap();
    assert!(venue_value.get("venue").is_some());
    assert!(venue_value.get("location").is_none());

    let conflicting_migration = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"migrate_to_chat_id":-1001,"migrate_from_chat_id":-1002}}"#
    );
    assert!(serde_json::from_str::<Message>(&conflicting_migration).is_err());
}

#[test]
fn nb03_service_and_media_dispatch_rejects_mixed_discriminators_before_decode() {
    let content_pairs = [
        [r#""new_chat_title":"test""#, r#""video":null"#],
        [r#""new_chat_title":"test""#, r#""new_chat_members":[] "#],
    ];

    for pair in content_pairs {
        for reverse in [false, true] {
            let fields = if reverse { [pair[1], pair[0]] } else { pair };
            let wire = format!(
                r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},{},{}}}"#,
                fields[0], fields[1]
            );
            assert!(
                serde_json::from_str::<Message>(&wire).is_err(),
                "service/media conflicts must be rejected before selecting a decoder: {wire}"
            );
        }
    }
}

#[test]
fn nb03_known_fields_must_be_owned_by_the_selected_variant() {
    for kind_fields in [
        r#""text":"hello","caption_entities":17"#,
        r#""text":"hello","caption_entities":[] "#,
        r#""video":{"file_id":"file","file_unique_id":"unique","width":10,"height":10,"duration":1},"entities":[] "#,
        r#""new_chat_title":"test","caption":"orphan""#,
    ] {
        let wire = format!(
            r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},{kind_fields}}}"#
        );
        assert!(
            serde_json::from_str::<Message>(&wire).is_err(),
            "known fields without an owner in the selected variant must be rejected: {wire}"
        );
    }
}

#[test]
fn nb03_future_content_with_known_auxiliary_fields_stays_opaque() {
    let wire = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"future_media":{{"id":"123"}},"caption":"Example","caption_entities":[{{"type":"bold","offset":0,"length":7}}],"entities":[{{"type":"italic","offset":0,"length":7}}],"link_preview_options":{{"is_disabled":true}},"media_group_id":"future-group","show_caption_above_media":true,"has_media_spoiler":true}}"#
    );
    let message: Message = serde_json::from_str(&wire)
        .expect("future content must preserve known auxiliary fields opaquely");
    assert!(matches!(message.kind(), MessageKind::Unknown(_)));
    assert_eq!(message.text(), None);
    assert_eq!(message.caption(), None);
    assert_eq!(message.caption_entities(), None);
    assert_eq!(message.entities(), None);
    assert_eq!(message.link_preview_options(), None);
    assert_eq!(message.media_group_id(), None);
    assert!(!message.show_caption_above_media());
    assert!(!message.has_media_spoiler());

    let encoded = serde_json::to_value(&message).unwrap();
    assert_eq!(encoded["future_media"]["id"], "123");
    assert_eq!(encoded["caption"], "Example");
    assert_eq!(encoded["caption_entities"][0]["type"], "bold");
    assert_eq!(encoded["entities"][0]["type"], "italic");
    assert_eq!(encoded["link_preview_options"]["is_disabled"], true);
    assert_eq!(encoded["media_group_id"], "future-group");
    assert_eq!(encoded["show_caption_above_media"], true);
    assert_eq!(encoded["has_media_spoiler"], true);

    let decoded: Message = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded, message);
}

#[test]
fn nb03_auxiliary_field_ownership_matches_serde_roundtrip() {
    const AUXILIARY: &[(&str, &str)] = &[
        ("caption", r#""matrix-caption""#),
        ("caption_entities", r#"[{"type":"bold","offset":0,"length":6}]"#),
        ("entities", r#"[{"type":"italic","offset":0,"length":6}]"#),
        ("link_preview_options", r#"{"is_disabled":true}"#),
        ("media_group_id", r#""matrix-group""#),
        ("show_caption_above_media", "true"),
        ("has_media_spoiler", "true"),
    ];

    const MEDIA: &[(&str, &str, &[&str])] = &[
        (
            "animation",
            r#"{"file_id":"f","file_unique_id":"u","width":1,"height":1,"duration":1}"#,
            &["caption", "caption_entities", "show_caption_above_media", "has_media_spoiler"],
        ),
        (
            "audio",
            r#"{"file_id":"f","file_unique_id":"u","duration":1}"#,
            &["caption", "caption_entities", "media_group_id"],
        ),
        ("contact", r#"{"phone_number":"+1","first_name":"F"}"#, &[]),
        (
            "document",
            r#"{"file_id":"f","file_unique_id":"u"}"#,
            &["caption", "caption_entities", "media_group_id"],
        ),
        (
            "paid_media",
            r#"{"star_count":1,"paid_media":[]}"#,
            &["caption", "caption_entities", "show_caption_above_media"],
        ),
        ("game", r#"{"title":"t","description":"d","photo":[]}"#, &[]),
        (
            "venue",
            r#"{"location":{"latitude":1.0,"longitude":2.0},"title":"t","address":"a"}"#,
            &[],
        ),
        ("location", r#"{"latitude":1.0,"longitude":2.0}"#, &[]),
        (
            "photo",
            r#"[{"file_id":"f","file_unique_id":"u","width":1,"height":1}]"#,
            &[
                "caption",
                "caption_entities",
                "media_group_id",
                "show_caption_above_media",
                "has_media_spoiler",
            ],
        ),
        (
            "live_photo",
            r#"{"file_id":"f","file_unique_id":"u","width":1,"height":1,"duration":1}"#,
            &[
                "caption",
                "caption_entities",
                "media_group_id",
                "show_caption_above_media",
                "has_media_spoiler",
            ],
        ),
        ("rich_message", r#"{"blocks":[]}"#, &[]),
        (
            "widget",
            r#"{"html":"<p>w</p>"}"#,
            &["caption", "caption_entities", "show_caption_above_media"],
        ),
        (
            "poll",
            r#"{"id":"p","question":"q","options":[],"is_closed":false,"total_voter_count":0,"is_anonymous":true,"type":"regular","allows_multiple_answers":false}"#,
            &[],
        ),
        ("checklist", r#"{"title":"t","tasks":[]}"#, &[]),
        (
            "sticker",
            r#"{"file_id":"f","file_unique_id":"u","type":"regular","width":1,"height":1,"is_animated":false,"is_video":false}"#,
            &[],
        ),
        (
            "story",
            r#"{"chat":{"id":-1000000000042,"type":"supergroup","title":"Fixture"},"id":2}"#,
            &[],
        ),
        ("text", r#""hello""#, &["entities", "link_preview_options"]),
        (
            "video",
            r#"{"file_id":"f","file_unique_id":"u","width":1,"height":1,"duration":1}"#,
            &[
                "caption",
                "caption_entities",
                "media_group_id",
                "show_caption_above_media",
                "has_media_spoiler",
            ],
        ),
        ("video_note", r#"{"file_id":"f","file_unique_id":"u","length":1,"duration":1}"#, &[]),
        (
            "voice",
            r#"{"file_id":"f","file_unique_id":"u","duration":1}"#,
            &["caption", "caption_entities"],
        ),
        ("migrate_to_chat_id", "-1001", &[]),
        ("migrate_from_chat_id", "-1002", &[]),
    ];

    for &(discriminator, base, owned) in MEDIA {
        for &(field, value) in AUXILIARY {
            let wire = format!(
                r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"{discriminator}":{base},"{field}":{value}}}"#
            );
            let decoded = serde_json::from_str::<Message>(&wire);
            if owned.contains(&field) {
                let message = decoded.unwrap_or_else(|error| {
                    panic!("owned field {field} failed for {discriminator}: {error}: {wire}")
                });
                let encoded = serde_json::to_value(&message).unwrap();
                let expected: serde_json::Value = serde_json::from_str(value).unwrap();
                assert_eq!(
                    encoded[field], expected,
                    "owned field {field} lost its value for {discriminator}"
                );
                let roundtrip: Message = serde_json::from_value(encoded).unwrap();
                assert_eq!(roundtrip, message);
            } else {
                assert!(
                    decoded.is_err(),
                    "unowned field {field} was accepted for {discriminator}: {wire}"
                );
            }
        }
    }
}

#[test]
fn nb03_paid_media_caption_getters_expose_owned_fields() {
    let wire = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"paid_media":{{"star_count":1,"paid_media":[]}},"caption":"Paid caption","caption_entities":[{{"type":"bold","offset":0,"length":12}}],"show_caption_above_media":true}}"#
    );
    let message: Message = serde_json::from_str(&wire).unwrap();

    assert_eq!(message.caption(), Some("Paid caption"));
    assert_eq!(message.caption_entities().unwrap().len(), 1);
    assert!(message.show_caption_above_media());
    assert!(!message.has_media_spoiler());
}

#[test]
fn nb03_compatibility_aliases_are_validated_in_both_directions() {
    let animation =
        r#"{"file_id":"animation","file_unique_id":"unique","width":10,"height":10,"duration":1}"#;
    let document = r#"{"file_id":"document","file_unique_id":"unique"}"#;
    let venue =
        r#"{"location":{"latitude":1.0,"longitude":2.0},"title":"title","address":"address"}"#;
    let location = r#"{"latitude":1.0,"longitude":2.0}"#;
    let live_photo = r#"{"file_id":"video","file_unique_id":"video-unique","width":10,"height":10,"duration":1}"#;

    for fields in [
        format!(r#""animation":{animation},"document":17"#),
        format!(r#""document":{document},"animation":17"#),
        format!(r#""venue":{venue},"location":17"#),
        format!(r#""location":{location},"venue":17"#),
        format!(r#""live_photo":{live_photo},"photo":17"#),
        r#""live_photo":17,"photo":[]"#.to_owned(),
    ] {
        let wire =
            format!(r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},{fields}}}"#);
        assert!(
            serde_json::from_str::<Message>(&wire).is_err(),
            "malformed members of an allowed compatibility pair must not be ignored: {wire}"
        );
    }
}

#[test]
fn nb04_live_photo_with_legacy_photo_parses_and_roundtrips_as_message_and_update() {
    let photo = r#"[{"file_id":"photo","file_unique_id":"photo-unique","file_size":512,"width":320,"height":240}]"#;
    let live_photo_photo = r#"[{"file_id":"live-photo","file_unique_id":"live-photo-unique","file_size":256,"width":320,"height":240}]"#;
    let wire = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"live_photo":{{"photo":{live_photo_photo},"file_id":"video","file_unique_id":"video-unique","width":320,"height":240,"duration":2}},"photo":{photo}}}"#
    );
    let expected_photo: serde_json::Value = serde_json::from_str(photo).unwrap();
    let expected_live_photo_photo: serde_json::Value =
        serde_json::from_str(live_photo_photo).unwrap();

    let message: Message = serde_json::from_str(&wire).unwrap();
    assert_eq!(serde_json::to_value(message.photo().unwrap()).unwrap(), expected_photo);
    let encoded_message = serde_json::to_value(&message).unwrap();
    assert_eq!(encoded_message["photo"], expected_photo);
    assert_eq!(encoded_message["live_photo"]["photo"], expected_live_photo_photo);
    assert_eq!(serde_json::from_value::<Message>(encoded_message.clone()).unwrap(), message);

    let nested_only_wire = wire.replace(&format!(r#","photo":{photo}"#), "");
    let nested_only_message: Message = serde_json::from_str(&nested_only_wire).unwrap();
    assert_eq!(
        serde_json::to_value(nested_only_message.photo().unwrap()).unwrap(),
        expected_live_photo_photo
    );

    let update_wire = format!(r#"{{"update_id":7,"message":{wire}}}"#);
    let update: Update = serde_json::from_str(&update_wire).unwrap();
    let UpdateKind::Message(update_message) = &update.kind else {
        panic!("live-photo update should decode as a message");
    };
    assert_eq!(serde_json::to_value(update_message.photo().unwrap()).unwrap(), expected_photo);
    let encoded_update = serde_json::to_value(&update).unwrap();
    assert_eq!(encoded_update["message"]["photo"], expected_photo);
    assert_eq!(encoded_update["message"]["live_photo"]["photo"], expected_live_photo_photo);
    assert_eq!(serde_json::from_value::<Update>(encoded_update).unwrap(), update);
}

#[test]
fn nb03_unknown_content_keeps_known_common_metadata_typed_and_observable() {
    let wire = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"future_content":{{"opaque":"private-content"}},"has_protected_content":true,"business_connection_id":"business-42","forward_origin":{{"type":"hidden_user","date":1699999999,"sender_user_name":"source"}},"reply_to_message":{{"message_id":6,"date":1699999998,"chat":{CHAT},"text":"private-reply"}},"is_automatic_forward":true,"is_from_offline":true}}"#
    );
    let message: Message = serde_json::from_str(&wire).unwrap();
    assert!(matches!(message.kind(), MessageKind::Unknown(_)));
    assert_eq!(message.text(), None);
    assert!(message.has_protected_content());
    assert!(message.is_automatic_forward());
    assert!(message.is_from_offline());
    assert_eq!(message.business_connection_id().unwrap().to_string(), "business-42");
    assert_eq!(message.forward_from_sender_name(), Some("source"));
    assert_eq!(message.reply_to_message().and_then(Message::text), Some("private-reply"));
    assert!(matches!(
        message.kind(),
        MessageKind::Unknown(content)
            if content.common_metadata().has_protected_content
                && content.common_metadata().reply_to_message.is_some()
    ));

    let debug = format!("{message:?}");
    assert!(
        !debug.contains("private-content")
            && !debug.contains("private-reply")
            && !debug.contains("future_content"),
        "unknown payload and metadata must remain opaque in Debug"
    );

    let encoded = serde_json::to_value(&message).unwrap();
    assert_eq!(encoded["future_content"]["opaque"], "private-content");
    assert_eq!(encoded["has_protected_content"], true);
    assert_eq!(encoded["business_connection_id"], "business-42");
    assert_eq!(encoded["forward_origin"]["sender_user_name"], "source");
    assert_eq!(encoded["reply_to_message"]["text"], "private-reply");
    let decoded: Message = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded, message);

    for malformed in [
        format!(
            r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"future_content":{{"x":1}},"has_protected_content":"true"}}"#
        ),
        format!(
            r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"future_content":{{"x":1}},"business_connection_id":17}}"#
        ),
    ] {
        assert!(
            serde_json::from_str::<Message>(&malformed).is_err(),
            "malformed known metadata must not be retained as opaque content"
        );
    }
}

proptest! {
    #[test]
    fn property_unknown_content_roundtrips_semantically(
        opaque in "[a-zA-Z0-9_-]{1,32}",
        protected in any::<bool>(),
        sequence in any::<u32>(),
    ) {
        let wire = format!(
            r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"future_payload":{{"opaque":"{opaque}","sequence":{sequence}}},"has_protected_content":{protected}}}"#
        );
        let message: Message = serde_json::from_str(&wire).unwrap();
        prop_assert!(matches!(message.kind(), MessageKind::Unknown(_)));
        prop_assert_eq!(message.has_protected_content(), protected);

        let encoded = serde_json::to_string(&message).unwrap();
        let decoded: Message = serde_json::from_str(&encoded).unwrap();
        prop_assert_eq!(decoded, message);

        let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        prop_assert_eq!(
            value["future_payload"]["opaque"].as_str(),
            Some(opaque.as_str())
        );
        prop_assert_eq!(
            value["future_payload"]["sequence"].as_u64(),
            Some(u64::from(sequence))
        );
        prop_assert_eq!(
            value["has_protected_content"].as_bool().unwrap_or(false),
            protected
        );
    }

    #[test]
    fn property_conflicting_service_media_dispatch_is_order_invariant(reverse in any::<bool>()) {
        let service = r#""new_chat_title":"test""#;
        let media = r#""video":null"#;
        let fields = if reverse { [media, service] } else { [service, media] };
        let wire = format!(
            r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},{},{}}}"#,
            fields[0], fields[1]
        );
        prop_assert!(serde_json::from_str::<Message>(&wire).is_err());
    }
}

#[test]
fn nb03_empty_shell_and_known_malformed_media_keep_distinct_states() {
    let shell = format!(r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER}}}"#);
    let message: Message = serde_json::from_str(&shell).unwrap();
    assert!(matches!(message.kind(), MessageKind::Empty {}));

    let malformed =
        format!(r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"video":17}}"#);
    assert!(serde_json::from_str::<Message>(&malformed).is_err());

    let update_wire = format!(r#"{{"update_id":123,"message":{malformed}}}"#);
    let update: Update = serde_json::from_str(&update_wire).unwrap();
    assert_eq!(update.id.0, 123);
    assert!(
        matches!(&update.kind, UpdateKind::Error(raw) if raw.get("message").is_some()),
        "known malformed media is quarantined, never decoded as Unknown"
    );

    let orphan_known_field = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"caption":"orphaned"}}"#
    );
    assert!(
        serde_json::from_slice::<Message>(orphan_known_field.as_bytes()).is_err(),
        "an auxiliary field without any content discriminator must stay rejected"
    );
}

#[test]
fn nb04_unknown_common_fields_are_preserved_with_known_text() {
    let wire = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"text":"visible","entities":[{{"type":"bold","offset":0,"length":7}}],"future_meta":{{"x":"private-extension-value"}}}}"#
    );
    let message: Message = serde_json::from_str(&wire).unwrap();
    assert_eq!(message.text(), Some("visible"));
    let MessageKind::Common(common) = message.kind() else {
        panic!("expected known text content");
    };
    assert_eq!(
        common.api_kwargs.get("future_meta"),
        Some(&serde_json::json!({"x": "private-extension-value"}))
    );
    assert_eq!(common.api_kwargs.get("entities"), None);
    assert!(
        !common.api_kwargs.iter().any(|(key, _)| key == "text"),
        "known media fields must have one typed owner, not a duplicate extension copy"
    );

    let encoded = serde_json::to_string(&message).unwrap();
    serde_json::from_str::<NoDuplicateKeys>(&encoded).unwrap();
    let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(value["text"], "visible");
    assert_eq!(value["entities"], serde_json::json!([{"type": "bold", "offset": 0, "length": 7}]));
    assert_eq!(value["future_meta"]["x"], "private-extension-value");
    let debug = format!("{message:?}");
    assert!(
        !debug.contains("private-extension-value") && !debug.contains("future_meta"),
        "default Debug must not reveal opaque common extension fields"
    );
    let decoded: Message = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, message);

    let reversed_wire = format!(
        r#"{{"future_meta":{{"x":"private-extension-value"}},"entities":[{{"type":"bold","offset":0,"length":7}}],"text":"visible","from":{USER},"chat":{CHAT},"date":1700000000,"message_id":7}}"#
    );
    let reversed: Message = serde_json::from_str(&reversed_wire).unwrap();
    assert_eq!(reversed, message, "field order does not change typed ownership");

    let mut extension = common.api_kwargs.clone();
    assert!(extension.try_insert("text", serde_json::Value::String("shadow".to_owned())).is_err());
}

#[test]
fn nb04_extension_owner_rejects_every_message_schema_field() {
    // Documented Message fields now come from the DOM IR golden
    // (tools/bot-api-dom/expected-ir.json), not the legacy mirror.
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../tools/bot-api-dom/expected-ir.json")).unwrap();
    let message = schema["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["name"] == "Message")
        .expect("DOM IR must include the Message object");

    for property in message["fields"].as_array().unwrap() {
        let field = property["name"].as_str().unwrap();
        assert!(
            MessageApiKwargs::default().try_insert(field, serde_json::Value::Null).is_err(),
            "schema field {field:?} must have a typed owner, not an extension owner"
        );
    }
}

#[test]
fn nb04_duplicate_decoded_keys_are_rejected_at_the_message_boundary() {
    let duplicated = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"text":"a","\u0074ext":"b"}}"#
    );
    assert!(
        serde_json::from_slice::<Message>(duplicated.as_bytes()).is_err(),
        "escaped aliases of a known key are duplicates after JSON decoding"
    );

    let nested_duplicate = format!(
        r#"{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"future_meta":{{"x":1,"\u0078":2}}}}"#
    );
    assert!(serde_json::from_slice::<Message>(nested_duplicate.as_bytes()).is_err());

    let update_duplicate = format!(
        r#"{{"update_id":123,"message":{{"message_id":7,"date":1700000000,"chat":{CHAT},"from":{USER},"text":"a","\u0074ext":"b"}}}}"#
    );
    assert!(
        serde_json::from_slice::<Update>(update_duplicate.as_bytes()).is_err(),
        "the Update entry point must reject duplicates before materializing a Value"
    );
}

#[test]
fn nb05_expandable_quotes_and_nested_messages_roundtrip_at_the_core_boundary() {
    let canonical_block = serde_json::json!({
        "type": "expandable_blockquote",
        "blocks": [
            {"type": "paragraph", "text": "outer"},
            {
                "type": "expandable_blockquote",
                "blocks": [{"type": "paragraph", "text": "inner"}],
                "credit": "source"
            }
        ],
        "credit": "author"
    });
    let rich: RichMessage = serde_json::from_value(serde_json::json!({
        "blocks": [canonical_block.clone()],
        "is_rtl": false
    }))
    .unwrap();
    let RichBlock::Known(block) = &rich.blocks[0] else {
        panic!("known expandable block must remain typed");
    };
    assert!(matches!(block.as_ref(), RichBlockKind::ExpandableBlockquote(_)));
    assert_eq!(
        serde_json::to_value(&rich).unwrap(),
        serde_json::json!({"blocks": [canonical_block], "is_rtl": false})
    );

    // RC1 storage may carry the old text alongside canonical RC2/RC3 blocks.
    // Core chooses the typed `blocks` representation and intentionally does
    // not claim to retain or validate the application-owned legacy projection.
    let dual = serde_json::json!({
        "type": "expandable_blockquote",
        "text": "legacy projection",
        "blocks": [{"type": "paragraph", "text": "canonical blocks"}]
    });
    let dual_block: RichBlock = serde_json::from_value(dual).unwrap();
    let dual_encoded = serde_json::to_value(&dual_block).unwrap();
    assert_eq!(
        dual_encoded,
        serde_json::json!({
            "type": "expandable_blockquote",
            "blocks": [{"type": "paragraph", "text": "canonical blocks"}],
            "credit": null
        })
    );

    let chat: serde_json::Value = serde_json::from_str(CHAT).unwrap();
    let user: serde_json::Value = serde_json::from_str(USER).unwrap();
    let message_wire = serde_json::json!({
        "message_id": 7,
        "date": 1700000000,
        "chat": chat,
        "from": user,
        "rich_message": {"blocks": [canonical_block]},
        "reply_to_message": {
            "message_id": 6,
            "date": 1699999999,
            "chat": serde_json::from_str::<serde_json::Value>(CHAT).unwrap(),
            "from": serde_json::from_str::<serde_json::Value>(USER).unwrap(),
            "text": "reply"
        }
    });
    let message: Message = serde_json::from_value(message_wire).unwrap();
    let MessageKind::Common(common) = message.kind() else {
        panic!("rich message has common media kind");
    };
    assert!(matches!(&common.media_kind, MediaKind::RichMessage(_)));
    assert_eq!(common.reply_to_message.as_ref().and_then(|reply| reply.text()), Some("reply"));
    let roundtrip: Message =
        serde_json::from_str(&serde_json::to_string(&message).unwrap()).unwrap();
    assert_eq!(roundtrip, message);
}

/// Recursively visits serialized JSON objects and rejects duplicate decoded
/// keys. This deliberately parses the raw serializer output instead of a
/// `Value`, which would already have collapsed duplicate map entries.
struct NoDuplicateKeys;

impl<'de> Deserialize<'de> for NoDuplicateKeys {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct JsonVisitor;

        impl<'de> Visitor<'de> for JsonVisitor {
            type Value = NoDuplicateKeys;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("JSON with unique decoded object keys")
            }

            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }

            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }

            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }

            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }

            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }

            fn visit_string<E>(self, _: String) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                while sequence.next_element::<NoDuplicateKeys>()?.is_some() {}
                Ok(NoDuplicateKeys)
            }

            fn visit_map<A>(self, mut object: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut keys = HashSet::new();
                while let Some(key) = object.next_key::<String>()? {
                    if !keys.insert(key.clone()) {
                        return Err(A::Error::custom(format!("duplicate decoded key {key:?}")));
                    }
                    object.next_value::<NoDuplicateKeys>()?;
                }
                Ok(NoDuplicateKeys)
            }
        }

        deserializer.deserialize_any(JsonVisitor)
    }
}
