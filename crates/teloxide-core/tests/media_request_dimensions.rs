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
    let json = serde_json::to_value(video).unwrap();
    assert_eq!(json["width"], 65_536);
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

#[test]
fn media_metadata_keeps_the_same_numeric_values_across_request_forms() {
    use teloxide_core::{
        payloads::{
            SendAnimation, SendAnimationSetters, SendAudio, SendAudioSetters, SendVideo,
            SendVideoNote, SendVideoNoteSetters, SendVideoSetters, SendVoice, SendVoiceSetters,
        },
        types::{ChatId, InputMedia, InputPaidMedia, InputRichMessageMediaContent, Seconds},
    };

    let chat = ChatId(42);
    // Client.h at Bot API 10.5 (5df614c9): standalone and nested media
    // conversion clamp length to 10,000px and the common duration to 86,400s.
    // These assertions exercise Rust wire representation, not server acceptance.
    for value in [
        None,
        Some(0),
        Some(255),
        Some(256),
        Some(65_535),
        Some(65_536),
        Some(86_399),
        Some(86_400),
    ] {
        let duration = value.map(Seconds::from_seconds);
        let width = value.map(|_| 10_000);
        let height = value.map(|_| 9_999);

        let mut send_video = SendVideo::new(file()).chat_id(chat);
        let mut send_animation = SendAnimation::new(file()).chat_id(chat);
        let mut send_audio = SendAudio::new(file()).chat_id(chat);
        let mut send_voice = SendVoice::new(file()).chat_id(chat);
        let mut video = InputMediaVideo::new(file());
        let mut animation = InputMediaAnimation::new(file());
        let mut audio = InputMediaAudio::new(file());
        let mut voice = InputMediaVoiceNote::new(file());
        let mut paid = InputPaidMediaVideo::new(file());
        if let Some(value) = value {
            send_video = send_video.duration(value).width(10_000).height(9_999);
            send_animation = send_animation.duration(value).width(10_000).height(9_999);
            send_audio = send_audio.duration(value);
            send_voice = send_voice.duration(value);
            video = video.duration(value).width(10_000).height(9_999);
            animation = animation.duration(value).width(10_000).height(9_999);
            audio = audio.duration(value);
            voice = voice.duration(value);
            paid = paid.duration(duration.unwrap()).width(10_000).height(9_999);
        }
        let fields = |json: serde_json::Value, dimensions: &[(&str, Option<u32>)]| {
            assert_eq!(json.get("duration"), value.map(serde_json::Value::from).as_ref(), "{json}");
            for &(key, value) in dimensions {
                assert_eq!(json.get(key), value.map(serde_json::Value::from).as_ref(), "{json}");
            }
        };
        let sizes = [("width", width), ("height", height)];
        for json in [
            serde_json::to_value(send_video).unwrap(),
            serde_json::to_value(send_animation).unwrap(),
            serde_json::to_value(InputMedia::Video(video)).unwrap(),
            serde_json::to_value(InputMedia::Animation(animation)).unwrap(),
            serde_json::to_value(InputPaidMedia::Video(Box::new(paid))).unwrap(),
        ] {
            fields(json, &sizes);
        }
        for json in [
            serde_json::to_value(send_audio).unwrap(),
            serde_json::to_value(send_voice).unwrap(),
            serde_json::to_value(InputMedia::Audio(audio)).unwrap(),
            serde_json::to_value(InputRichMessageMediaContent::VoiceNote(voice)).unwrap(),
        ] {
            fields(json, &[]);
        }
    }

    // Video notes reach a narrower TDLib leaf than the generic Bot API clamp:
    // duration 0..=60 seconds and a positive side length of at most 640px.
    let note = SendVideoNote::new(file()).chat_id(chat);
    let absent = serde_json::to_value(note.clone()).unwrap();
    assert!(absent.get("duration").is_none());
    assert!(absent.get("length").is_none());
    for (duration, length) in [(0, 1), (59, 639), (60, 640)] {
        let wire = serde_json::to_value(note.clone().duration(duration).length(length)).unwrap();
        assert_eq!(wire["duration"], duration);
        assert_eq!(wire["length"], length);
    }
}

#[test]
fn inline_and_returned_media_use_integer_seconds_but_story_keeps_fractions() {
    use serde_json::json;
    use teloxide_core::types::{
        InlineQueryResult, InlineQueryResultVideo, InputStoryContent, InputStoryContentVideo,
        Seconds, Video,
    };

    let media_url = "https://example.test/video.mp4".parse().unwrap();
    let thumbnail_url = "https://example.test/thumb.jpg".parse().unwrap();
    let inline = InlineQueryResultVideo::new(
        "v",
        media_url,
        "video/mp4".parse().unwrap(),
        thumbnail_url,
        "v",
    );
    let absent = serde_json::to_value(InlineQueryResult::Video(inline.clone())).unwrap();
    for key in ["video_width", "video_height", "video_duration"] {
        assert!(absent.get(key).is_none());
    }
    for duration in [255, 65_535, 65_536] {
        let inline = inline
            .clone()
            .video_width(10_000)
            .video_height(9_999)
            .video_duration(Seconds::from_seconds(duration));
        let actual = serde_json::to_value(InlineQueryResult::Video(inline)).unwrap();
        assert_eq!(actual["video_width"], 10_000);
        assert_eq!(actual["video_height"], 9_999);
        assert_eq!(actual["video_duration"], duration);

        let wire = json!({
            "file_id": "video", "file_unique_id": "unique",
            "width": 10_000, "height": 9_999, "duration": duration,
        });
        let returned: Video = serde_json::from_value(wire).unwrap();
        assert_eq!(returned.width, 10_000);
        assert_eq!(returned.height, 9_999);
        assert_eq!(returned.duration, Seconds::from_seconds(duration));
    }

    for duration in [None, Some(1.25), Some(59.75)] {
        let story = InputStoryContent::Video(InputStoryContentVideo {
            video: file(),
            duration,
            cover_frame_timestamp: Some(0.5),
            is_animation: None,
        });
        let actual = serde_json::to_value(story).unwrap();
        assert_eq!(actual.get("duration"), duration.map(serde_json::Value::from).as_ref());
        assert_eq!(actual["cover_frame_timestamp"], 0.5);
    }
}
