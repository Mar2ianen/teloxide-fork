#![cfg(feature = "cbor-serializer")]

use serde_cbor::{from_slice, to_vec};
use teloxide::types::ChatAction;

const DOCUMENTED: [(&str, ChatAction); 11] = [
    ("typing", ChatAction::Typing),
    ("upload_photo", ChatAction::UploadPhoto),
    ("record_video", ChatAction::RecordVideo),
    ("upload_video", ChatAction::UploadVideo),
    ("record_voice", ChatAction::RecordVoice),
    ("upload_voice", ChatAction::UploadVoice),
    ("upload_document", ChatAction::UploadDocument),
    ("choose_sticker", ChatAction::ChooseSticker),
    ("find_location", ChatAction::FindLocation),
    ("record_video_note", ChatAction::RecordVideoNote),
    ("upload_video_note", ChatAction::UploadVideoNote),
];

#[test]
fn chat_action_cbor_uses_the_documented_wire_names() {
    for (wire, action) in DOCUMENTED {
        let encoded = to_vec(&action).unwrap();
        assert_eq!(from_slice::<String>(&encoded).unwrap(), wire);
        assert_eq!(from_slice::<ChatAction>(&encoded).unwrap(), action);
    }
}

#[test]
fn chat_action_cbor_rejects_undocumented_names() {
    for wire in ["record_audio", "upload_audio", "choose_stickers", ""] {
        let encoded = to_vec(&wire.to_owned()).unwrap();
        assert!(from_slice::<ChatAction>(&encoded).is_err(), "accepted {wire:?}");
    }
}
