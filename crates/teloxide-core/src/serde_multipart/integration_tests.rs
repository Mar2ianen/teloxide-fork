use std::collections::{BTreeMap, BTreeSet};

use http_body_util::BodyExt as _;
use reqwest::{header::CONTENT_TYPE, Client};
use serde_json::Value;

use super::to_form_ref;
use crate::{
    payloads::{EditStory, PostStory, SendPaidMedia, SendPoll},
    types::{
        BusinessConnectionId, ChatId, InputFile, InputMediaAnimation, InputMediaLivePhoto,
        InputMediaSticker, InputMediaVideo, InputPaidMedia, InputPaidMediaVideo, InputPollMedia,
        InputPollOption, InputPollOptionMedia, InputStoryContent, InputStoryContentPhoto,
        InputStoryContentVideo, Seconds, StoryId,
    },
};

fn file(contents: &'static [u8], name: &'static str) -> InputFile {
    InputFile::memory(contents).file_name(name)
}

fn populated_poll() -> SendPoll {
    let options = vec![
        InputPollOption::new("sticker").media(InputPollOptionMedia::Sticker(InputMediaSticker {
            media: file(b"sticker", "sticker.bin"),
            emoji: None,
        })),
        InputPollOption::new("live").media(InputPollOptionMedia::LivePhoto(
            InputMediaLivePhoto::new(
                file(b"option-live-video", "option-live-video.bin"),
                file(b"option-live-photo", "option-live-photo.bin"),
            ),
        )),
    ];

    let mut payload = SendPoll::new(ChatId(1), "question", options);
    payload.media = Some(InputPollMedia::Video(
        InputMediaVideo::new(file(b"video", "video.bin"))
            .thumbnail(file(b"thumbnail", "thumbnail.bin"))
            .cover(file(b"cover", "cover.bin")),
    ));
    payload.explanation_media = Some(InputPollMedia::Animation(
        InputMediaAnimation::new(file(b"animation", "animation.bin"))
            .thumbnail(file(b"animation-thumbnail", "animation-thumbnail.bin")),
    ));
    payload
}

fn populated_paid_media() -> SendPaidMedia {
    let video = InputPaidMedia::Video(Box::new(
        InputPaidMediaVideo::new(file(b"video", "paid-video.bin"))
            .thumbnail(file(b"thumbnail", "paid-thumbnail.bin"))
            .cover(file(b"cover", "paid-cover.bin")),
    ));

    SendPaidMedia::new(ChatId(1), 1, vec![video])
}

fn multipart_parts(body: &[u8], boundary: &str) -> BTreeMap<String, Vec<u8>> {
    let delimiter = format!("--{boundary}");
    let body = String::from_utf8_lossy(body);
    let mut parts = BTreeMap::new();

    for raw_part in body.split(&delimiter).skip(1) {
        let raw_part = raw_part.trim_start_matches("\r\n").trim_end_matches("\r\n");
        if raw_part.is_empty() || raw_part == "--" {
            continue;
        }

        let raw_part = raw_part.strip_suffix("--").unwrap_or(raw_part);
        let (headers, contents) = raw_part.split_once("\r\n\r\n").expect("multipart part");
        let name = headers
            .split("; ")
            .find_map(|item| item.strip_prefix("name=\"").and_then(|v| v.strip_suffix('"')))
            .expect("multipart part name")
            .to_owned();

        assert!(parts.insert(name, contents.as_bytes().to_vec()).is_none(), "duplicate part");
    }

    parts
}

fn collect_attach_ids(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(value) => {
            if let Some(id) = value.strip_prefix("attach://") {
                into.push(id.to_owned());
            }
        }
        Value::Array(values) => values.iter().for_each(|value| collect_attach_ids(value, into)),
        Value::Object(values) => values.values().for_each(|value| collect_attach_ids(value, into)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

// This crosses the serializer/reqwest boundary and validates the final wire
// representation.
#[tokio::test]
async fn send_poll_attach_ids_match_multipart_file_parts() {
    let form = to_form_ref(&populated_poll()).unwrap().await;
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();

    let boundary = request.headers()[CONTENT_TYPE]
        .to_str()
        .unwrap()
        .split("boundary=")
        .nth(1)
        .expect("multipart boundary")
        .to_owned();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart_parts(&body, &boundary);

    let mut attach_ids = Vec::new();
    for field in ["media", "explanation_media", "options"] {
        let json = parts.get(field).unwrap_or_else(|| panic!("missing {field} part"));
        collect_attach_ids(&serde_json::from_slice(json).unwrap(), &mut attach_ids);
    }

    let file_part_ids: BTreeSet<_> = parts
        .keys()
        .filter(|name| {
            !matches!(
                name.as_str(),
                "chat_id" | "question" | "options" | "media" | "explanation_media"
            )
        })
        .cloned()
        .collect();
    let attach_id_set: BTreeSet<_> = attach_ids.iter().cloned().collect();

    assert_eq!(attach_ids.len(), attach_id_set.len(), "duplicate attach:// id");
    assert_eq!(attach_ids.len(), 8);
    assert_eq!(attach_id_set, file_part_ids);
}

#[tokio::test]
async fn multipart_preserves_all_input_file_sources() {
    use crate::{
        payloads::SendMediaGroup,
        types::{InputMedia, InputMediaPhoto},
    };

    let url: url::Url = "https://example.com/ёж?name=%2B".parse().unwrap();
    let file_id = "file_id-123";
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let payload = SendMediaGroup::new(
        ChatId(1),
        [
            InputFile::url(url.clone()),
            InputFile::file_id(file_id.into()),
            InputFile::memory(&b"memory bytes"[..]).file_name("memory.txt"),
            InputFile::file(path),
            InputFile::read(&b"reader bytes"[..]).file_name("reader.txt"),
        ]
        .map(|file| InputMedia::Photo(InputMediaPhoto::new(file))),
    );

    let mut owned = payload.clone();
    for form in [to_form_ref(&payload).unwrap().await, super::to_form(&mut owned).unwrap().await] {
        let boundary = form.boundary().to_owned();
        let mut request =
            Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
        let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
        let parts = multipart_parts(&body, &boundary);
        let media: Value = serde_json::from_slice(&parts["media"]).unwrap();
        let media = media.as_array().unwrap();
        assert_eq!(media.len(), 5);
        assert_eq!(media[0]["media"], url.as_str());
        assert_eq!(media[1]["media"], file_id);
        let mut ids = BTreeSet::new();
        let path_bytes = std::fs::read(path).unwrap();
        for (entry, expected) in media[2..].iter().zip([
            &b"memory bytes"[..],
            path_bytes.as_slice(),
            &b"reader bytes"[..],
        ]) {
            let id = entry["media"].as_str().unwrap().strip_prefix("attach://").unwrap();
            assert!(ids.insert(id));
            assert_eq!(parts[id], expected);
        }
        assert_eq!(parts.len(), 2 + ids.len(), "no extra parts for URL or FileId");
    }
}

// This protects the complete paid-video path: nested InputFile values, JSON
// attach references, and the corresponding multipart file parts.
#[tokio::test]
async fn send_paid_media_video_attach_ids_match_multipart_file_parts() {
    let form = to_form_ref(&populated_paid_media()).unwrap().await;
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();

    let boundary = request.headers()[CONTENT_TYPE]
        .to_str()
        .unwrap()
        .split("boundary=")
        .nth(1)
        .expect("multipart boundary")
        .to_owned();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart_parts(&body, &boundary);

    let media = parts.get("media").expect("missing media part");
    let mut attach_ids = Vec::new();
    collect_attach_ids(&serde_json::from_slice(media).unwrap(), &mut attach_ids);

    let file_part_ids: BTreeSet<_> = parts
        .keys()
        .filter(|name| !matches!(name.as_str(), "chat_id" | "star_count" | "media"))
        .cloned()
        .collect();
    let attach_id_set: BTreeSet<_> = attach_ids.iter().cloned().collect();

    assert_eq!(attach_ids.len(), attach_id_set.len(), "duplicate attach:// id");
    assert_eq!(attach_ids.len(), 3);
    assert_eq!(attach_id_set, file_part_ids);
}

#[tokio::test]
async fn post_story_attach_id_matches_multipart_file_part() {
    let payload = PostStory::new(
        BusinessConnectionId("business".to_owned()),
        InputStoryContent::Photo(InputStoryContentPhoto {
            photo: file(b"story-photo", "story-photo.bin"),
        }),
        Seconds::from_seconds(6 * 3600),
    );
    let form = to_form_ref(&payload).unwrap().await;
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let boundary = request.headers()[CONTENT_TYPE]
        .to_str()
        .unwrap()
        .split("boundary=")
        .nth(1)
        .expect("multipart boundary")
        .to_owned();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart_parts(&body, &boundary);
    let mut attach_ids = Vec::new();
    collect_attach_ids(
        &serde_json::from_slice(parts.get("content").expect("missing content part")).unwrap(),
        &mut attach_ids,
    );
    let files: BTreeSet<_> = parts
        .keys()
        .filter(|name| {
            !matches!(name.as_str(), "business_connection_id" | "content" | "active_period")
        })
        .cloned()
        .collect();
    assert_eq!(attach_ids.len(), 1);
    assert_eq!(attach_ids.into_iter().collect::<BTreeSet<_>>(), files);
}

#[tokio::test]
async fn edit_story_attach_id_matches_multipart_file_part() {
    let payload = EditStory::new(
        BusinessConnectionId("business".to_owned()),
        StoryId(1),
        InputStoryContent::Video(InputStoryContentVideo {
            video: file(b"story-video", "story-video.bin"),
            duration: None,
            cover_frame_timestamp: None,
            is_animation: None,
        }),
    );
    let form = to_form_ref(&payload).unwrap().await;
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let boundary = request.headers()[CONTENT_TYPE]
        .to_str()
        .unwrap()
        .split("boundary=")
        .nth(1)
        .expect("multipart boundary")
        .to_owned();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart_parts(&body, &boundary);
    let mut attach_ids = Vec::new();
    collect_attach_ids(
        &serde_json::from_slice(parts.get("content").expect("missing content part")).unwrap(),
        &mut attach_ids,
    );
    let files: BTreeSet<_> = parts
        .keys()
        .filter(|name| !matches!(name.as_str(), "business_connection_id" | "story_id" | "content"))
        .cloned()
        .collect();
    assert_eq!(attach_ids.len(), 1);
    assert_eq!(attach_ids.into_iter().collect::<BTreeSet<_>>(), files);
}

#[tokio::test]
async fn multipart_preserves_empty_json_objects() {
    use serde::Serialize;

    use crate::requests::{MultipartPayload, Payload};

    #[derive(Serialize)]
    struct Empty {}

    #[derive(Serialize)]
    struct Optional {
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<u32>,
    }

    #[derive(Serialize)]
    struct TestPayload {
        empty: Empty,
        skipped: Optional,
        array: Vec<u32>,
        populated: Optional,
    }

    impl Payload for TestPayload {
        const NAME: &'static str = "test";
        type Output = bool;
    }

    impl MultipartPayload for TestPayload {
        fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
        fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
    }

    let mut payload = TestPayload {
        empty: Empty {},
        skipped: Optional { value: None },
        array: Vec::new(),
        populated: Optional { value: Some(7) },
    };

    for form in [to_form_ref(&payload).unwrap().await, super::to_form(&mut payload).unwrap().await]
    {
        let boundary = form.boundary().to_owned();
        let mut request =
            Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
        let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
        let parts = multipart_parts(&body, &boundary);
        assert_eq!(parts.len(), 4);
        for (field, expected) in [
            ("empty", serde_json::json!({})),
            ("skipped", serde_json::json!({})),
            ("array", serde_json::json!([])),
            ("populated", serde_json::json!({"value": 7})),
        ] {
            let bytes = &parts[field];
            let parsed = serde_json::from_slice::<Value>(bytes).unwrap_or_else(|error| {
                panic!("{field}: {error}: {:?}", String::from_utf8_lossy(bytes))
            });
            assert_eq!(parsed, expected, "{field}");
        }
    }
}

#[tokio::test]
async fn json_parts_escape_keys_and_preserve_nested_values() {
    use serde::{ser::SerializeStruct, Serialize, Serializer};

    use crate::requests::{MultipartPayload, Payload};

    struct Nested;

    impl Serialize for Nested {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut state = serializer.serialize_struct("Nested", 2)?;
            state.serialize_field("we\"ird\\key", "héllo\n")?;
            state.serialize_field("count", &2u32)?;
            state.end()
        }
    }

    #[derive(Serialize)]
    struct TestPayload {
        nested: Nested,
        sequence: Vec<Nested>,
    }

    impl Payload for TestPayload {
        const NAME: &'static str = "test";
        type Output = bool;
    }

    impl MultipartPayload for TestPayload {
        fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
        fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
    }

    let payload = TestPayload { nested: Nested, sequence: vec![Nested, Nested] };
    let form = to_form_ref(&payload).unwrap().await;
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart_parts(&body, &boundary);

    let object = r#"{"we\"ird\\key":"héllo\n","count":2}"#;
    assert_eq!(parts["nested"], object.as_bytes());
    assert_eq!(parts["sequence"], format!("[{object},{object}]").as_bytes());
    // The escaped form parses back to the original key and values.
    let parsed: Value = serde_json::from_slice(&parts["nested"]).unwrap();
    assert_eq!(parsed["we\"ird\\key"], "héllo\n");
}
