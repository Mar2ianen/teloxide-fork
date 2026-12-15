use teloxide_core::types::{
    InputFile, InputMediaAnimation, InputMediaAudio, InputMediaVideo, InputMediaVoiceNote,
    InputPaidMediaVideo,
};

fn file() -> InputFile {
    InputFile::file_id("fid".into())
}

#[test]
fn request_media_dimensions_cover_u32_domain() {
    // Values above the old u16 ceiling (65,535) must be representable
    // and serialize exactly, matching the standalone send* payloads and
    // the returned media types.
    let video = InputMediaVideo::new(file()).width(65_536).height(u32::MAX).duration(100_000);
    let json = serde_json::to_value(&video).unwrap();
    assert_eq!(json["width"], 65_536);
    let decoded: InputMediaVideo = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(decoded.width, Some(65_536));
    assert_eq!(json["height"], u32::MAX);
    assert_eq!(json["duration"], 100_000);

    let animation = InputMediaAnimation::new(file()).width(70_000).height(65_535).duration(65_536);
    let json = serde_json::to_value(animation).unwrap();
    assert_eq!(json["width"], 70_000);
    assert_eq!(json["height"], 65_535);
    assert_eq!(json["duration"], 65_536);

    let audio = InputMediaAudio::new(file()).duration(1_000_000);
    let json = serde_json::to_value(audio).unwrap();
    assert_eq!(json["duration"], 1_000_000);

    let paid = InputPaidMediaVideo::new(file()).width(80_000).height(90_000);
    let json = serde_json::to_value(paid).unwrap();
    assert_eq!(json["width"], 80_000);
    assert_eq!(json["height"], 90_000);

    let voice_note = InputMediaVoiceNote::new(file()).duration(700_000);
    let json = serde_json::to_value(voice_note).unwrap();
    assert_eq!(json["duration"], 700_000);
}

#[test]
fn request_media_dimensions_absent_stay_absent() {
    let json = serde_json::to_value(InputMediaVideo::new(file())).unwrap();
    for key in ["width", "height", "duration"] {
        assert!(json.get(key).is_none(), "{key}: {json}");
    }
}
