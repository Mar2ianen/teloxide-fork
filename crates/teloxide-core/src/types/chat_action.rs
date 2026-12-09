use serde::{Deserialize, Serialize};

/// A status shown to users while a bot is preparing a response.
///
/// # Migrating exhaustive matches
///
/// Handle the new `ChooseSticker` variant. A match covering only the previous
/// ten actions is no longer exhaustive:
///
/// ```compile_fail,E0004
/// use teloxide_core::types::ChatAction;
///
/// fn handle(action: ChatAction) {
///     match action {
///         ChatAction::Typing
///         | ChatAction::UploadPhoto
///         | ChatAction::RecordVideo
///         | ChatAction::UploadVideo
///         | ChatAction::RecordVoice
///         | ChatAction::UploadVoice
///         | ChatAction::UploadDocument
///         | ChatAction::FindLocation
///         | ChatAction::RecordVideoNote
///         | ChatAction::UploadVideoNote => {}
///     }
/// }
/// ```
///
/// Add the new case to keep the match exhaustive:
///
/// ```
/// use teloxide_core::types::ChatAction;
///
/// fn handle(action: ChatAction) {
///     match action {
///         ChatAction::Typing
///         | ChatAction::UploadPhoto
///         | ChatAction::RecordVideo
///         | ChatAction::UploadVideo
///         | ChatAction::RecordVoice
///         | ChatAction::UploadVoice
///         | ChatAction::UploadDocument
///         | ChatAction::ChooseSticker
///         | ChatAction::FindLocation
///         | ChatAction::RecordVideoNote
///         | ChatAction::UploadVideoNote => {}
///     }
/// }
/// ```
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatAction {
    Typing,
    UploadPhoto,
    RecordVideo,
    UploadVideo,
    RecordVoice,
    UploadVoice,
    UploadDocument,
    ChooseSticker,
    FindLocation,
    RecordVideoNote,
    UploadVideoNote,
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn every_documented_action_has_the_exact_wire_name() {
        for (wire, action) in DOCUMENTED {
            assert_eq!(serde_json::to_string(&action).unwrap(), format!("\"{wire}\""));
            assert_eq!(serde_json::from_str::<ChatAction>(&format!("\"{wire}\"")).unwrap(), action);
        }
    }

    #[test]
    fn undocumented_actions_are_rejected() {
        for wire in ["record_audio", "upload_audio", "choose_stickers", "", "Typing"] {
            assert!(
                serde_json::from_str::<ChatAction>(&format!("\"{wire}\"")).is_err(),
                "accepted undocumented action {wire:?}"
            );
        }
    }
}
