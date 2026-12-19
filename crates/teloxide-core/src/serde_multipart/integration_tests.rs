use std::collections::{BTreeMap, BTreeSet};

#[path = "../../tests/support/multipart.rs"]
mod multipart;

use multipart::raw_parts;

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
    let form = to_form_ref(&populated_poll()).unwrap().await.unwrap();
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
async fn multipart_binary_contents_and_duplicate_filenames_preserved() {
    // Hunt (multipart wire differential): binary payloads containing
    // header-like CRLF pairs, NUL/non-UTF8 bytes and a trailing CRLF
    // survive byte-exactly, and two files sharing one filename (with
    // quote/semicolon/non-ASCII) still get distinct attach ids whose
    // parts map back in JSON order. The filename header bytes carry
    // the quote backslash-escaped by the multipart encoder.
    use crate::{
        payloads::SendMediaGroup,
        types::{InputMediaGroupItem, InputMediaPhoto},
    };
    let binary: &[u8] = b"\xff\x00binary\r\n\r\ninside\r\n--not-a-boundary\r\ntrailing\r\n";
    let second: &[u8] = b"second file\xff";
    let filename = "a\"b;ё🦀.txt";
    let payload = SendMediaGroup::new(
        ChatId(1),
        [
            InputMediaGroupItem::Photo(InputMediaPhoto::new(
                InputFile::memory(binary).file_name(filename),
            )),
            InputMediaGroupItem::Photo(InputMediaPhoto::new(
                InputFile::memory(second).file_name(filename),
            )),
        ],
    );
    let form = to_form_ref(&payload).unwrap().await.unwrap();
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();

    let expected_header = "filename=\"a\\\"b;ё🦀.txt\"";
    let header_count = body
        .windows(expected_header.len())
        .filter(|window| *window == expected_header.as_bytes())
        .count();
    assert_eq!(header_count, 2, "both file parts retain their original filename");

    let parts = multipart::raw_parts(&body, &boundary);
    let by_name: BTreeMap<&str, &[u8]> =
        parts.iter().map(|(name, _, contents)| (name.as_str(), contents.as_slice())).collect();
    let media: Value = serde_json::from_slice(by_name["media"]).unwrap();
    let entries = media.as_array().unwrap();
    assert_eq!(entries.len(), 2);
    let mut ids = BTreeSet::new();
    for (entry, expected) in entries.iter().zip([binary, second]) {
        let id = entry["media"].as_str().unwrap().strip_prefix("attach://").unwrap();
        assert!(ids.insert(id.to_owned()), "duplicate attach id");
        assert_eq!(by_name[id], expected, "part contents for {id}");
    }
    assert_eq!(by_name.len(), 2 + ids.len(), "chat_id + media + one part per file");
}

// Album composition follows the pinned Bot API sendMediaGroup description.
// Synthetic bytes verify request encoding, not Telegram's codec/size
// acceptance.
#[tokio::test]
async fn media_group_wire_binds_parts_for_separate_visual_audio_and_document_albums() {
    use crate::{
        payloads::SendMediaGroup,
        types::{InputMediaAudio, InputMediaDocument, InputMediaGroupItem, InputMediaPhoto},
    };

    type Slot = (usize, &'static str, &'static [u8], &'static str);

    async fn assert_album(
        album: Vec<InputMediaGroupItem>,
        kinds: &[&str],
        slots: &[Slot],
        inline: Option<(usize, &str)>,
    ) {
        let payload = SendMediaGroup::new(ChatId(1), album);
        let mut owned = payload.clone();
        let client = Client::new();
        for form in [
            to_form_ref(&payload).unwrap().await.unwrap(),
            super::to_form(&mut owned).unwrap().await.unwrap(),
        ] {
            let boundary = form.boundary().to_owned();
            let mut request =
                client.post("http://localhost.invalid").multipart(form).build().unwrap();
            let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
            let parts = raw_parts(&body, &boundary);
            let by_name: BTreeMap<_, _> = parts
                .iter()
                .map(|(name, filename, bytes)| (name.as_str(), (filename, bytes)))
                .collect();
            assert_eq!(parts.len(), by_name.len(), "duplicate multipart field");
            assert_eq!(parts.len(), 2 + slots.len(), "no orphan file parts");

            let entries: Vec<Value> = serde_json::from_slice(by_name["media"].1).unwrap();
            let actual: Vec<_> = entries.iter().map(|e| e["type"].as_str().unwrap()).collect();
            assert_eq!(actual, kinds);
            if let Some((index, remote_id)) = inline {
                assert_eq!(entries[index]["media"], remote_id, "remote ID must remain inline");
            }

            let mut ids = BTreeSet::new();
            for &(index, field, expected_bytes, expected_filename) in slots {
                let id = entries[index][field]
                    .as_str()
                    .and_then(|value| value.strip_prefix("attach://"))
                    .unwrap_or_else(|| panic!("media[{index}].{field} must reference a file part"));
                assert!(ids.insert(id), "unexpectedly shared attachment id");
                let (filename, bytes) = by_name
                    .get(id)
                    .unwrap_or_else(|| panic!("media[{index}].{field} references missing {id}"));
                assert_eq!(filename.as_str(), expected_filename, "media[{index}].{field}");
                assert_eq!(bytes.as_slice(), expected_bytes, "media[{index}].{field}");
            }
            assert!(by_name.contains_key("chat_id"));
        }
    }

    assert_album(
        vec![
            InputMediaGroupItem::Photo(InputMediaPhoto::new(file(b"photo", "photo.jpg"))),
            InputMediaGroupItem::LivePhoto(InputMediaLivePhoto::new(
                file(b"live-motion", "live.mp4"),
                file(b"live-still", "live.jpg"),
            )),
            InputMediaGroupItem::Video(
                InputMediaVideo::new(file(b"video", "clip.mp4"))
                    .thumbnail(file(b"video-thumbnail", "thumb.jpg"))
                    .cover(file(b"video-cover", "cover.jpg")),
            ),
        ],
        &["photo", "live_photo", "video"],
        &[
            (0, "media", b"photo", "photo.jpg"),
            (1, "media", b"live-motion", "live.mp4"),
            (1, "photo", b"live-still", "live.jpg"),
            (2, "media", b"video", "clip.mp4"),
            (2, "thumbnail", b"video-thumbnail", "thumb.jpg"),
            (2, "cover", b"video-cover", "cover.jpg"),
        ],
        None,
    )
    .await;

    assert_album(
        vec![
            InputMediaGroupItem::Audio(
                InputMediaAudio::new(file(b"audio", "song.mp3"))
                    .thumbnail(file(b"audio-thumbnail", "song.jpg")),
            ),
            InputMediaGroupItem::Audio(InputMediaAudio::new(InputFile::file_id(
                "remote-audio".into(),
            ))),
        ],
        &["audio", "audio"],
        &[(0, "media", b"audio", "song.mp3"), (0, "thumbnail", b"audio-thumbnail", "song.jpg")],
        Some((1, "remote-audio")),
    )
    .await;

    assert_album(
        vec![
            InputMediaGroupItem::Document(
                InputMediaDocument::new(file(b"document", "article.pdf"))
                    .thumbnail(file(b"document-thumbnail", "article.jpg")),
            ),
            InputMediaGroupItem::Document(InputMediaDocument::new(InputFile::file_id(
                "remote-doc".into(),
            ))),
        ],
        &["document", "document"],
        &[
            (0, "media", b"document", "article.pdf"),
            (0, "thumbnail", b"document-thumbnail", "article.jpg"),
        ],
        Some((1, "remote-doc")),
    )
    .await;
}

#[tokio::test]
async fn edit_message_media_thumbnail_attach_ids_match_file_parts() {
    // Hunt (multipart wire differential): EditMessageMedia carries a
    // single media OBJECT (not array) whose main file and thumbnail
    // attach:// references must both resolve to multipart parts with
    // byte-exact contents.
    use crate::{
        payloads::EditMessageMedia,
        types::{InputMedia, InputMediaVideo, MessageId},
    };
    let payload = EditMessageMedia::new(
        ChatId(1),
        MessageId(42),
        InputMedia::Video(
            InputMediaVideo::new(file(b"video-bytes", "clip.mp4"))
                .thumbnail(file(b"thumb-bytes", "thumb.jpg")),
        ),
    );
    let form = to_form_ref(&payload).unwrap().await.unwrap();
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart::raw_parts(&body, &boundary);
    let by_name: BTreeMap<&str, &[u8]> =
        parts.iter().map(|(name, _, contents)| (name.as_str(), contents.as_slice())).collect();

    let media: Value = serde_json::from_slice(by_name["media"]).unwrap();
    assert!(media.is_object(), "edit media is a single object: {media}");
    let media_id = media["media"].as_str().unwrap().strip_prefix("attach://").unwrap();
    let thumb_id = media["thumbnail"].as_str().unwrap().strip_prefix("attach://").unwrap();
    assert_ne!(media_id, thumb_id);
    assert_eq!(by_name[media_id], b"video-bytes");
    assert_eq!(by_name[thumb_id], b"thumb-bytes");
    assert_eq!(
        by_name.len(),
        5,
        "chat_id + message_id + media JSON parts plus exactly the two file parts"
    );
}

#[tokio::test]
async fn multipart_preserves_all_input_file_sources() {
    use crate::{
        payloads::SendMediaGroup,
        types::{InputMediaGroupItem, InputMediaPhoto},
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
        .map(|file| InputMediaGroupItem::Photo(InputMediaPhoto::new(file))),
    );

    let mut owned = payload.clone();
    for form in [
        to_form_ref(&payload).unwrap().await.unwrap(),
        super::to_form(&mut owned).unwrap().await.unwrap(),
    ] {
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

// Exhaust the ordered product of all five InputFile sources at four media
// positions, through both ownership paths. ASCII upload fixtures are used
// here because multipart_parts explicitly decodes its test body as UTF-8.
#[tokio::test]
async fn multipart_source_product_preserves_the_wire_mapping() {
    use crate::{
        payloads::SendMediaGroup,
        types::{InputMediaGroupItem, InputMediaPhoto},
    };

    let url = "https://example.com/image?query=%2B".parse::<url::Url>().unwrap();
    let client = Client::new();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let path_bytes = std::fs::read(path).unwrap();
    let make = |kind, index| match kind {
        0 => InputFile::url(url.clone()),
        1 => InputFile::file_id(format!("remote-{index}").into()),
        2 => InputFile::memory(format!("memory-{index}").into_bytes()),
        3 => InputFile::file(path),
        4 => InputFile::read(&b"reader fixture"[..]),
        _ => unreachable!(),
    };

    for case in 0..5_usize.pow(4) {
        let kinds = [case % 5, case / 5 % 5, case / 25 % 5, case / 125 % 5];
        let payload = || {
            SendMediaGroup::new(
                ChatId(1),
                kinds.into_iter().enumerate().map(|(index, kind)| {
                    InputMediaGroupItem::Photo(InputMediaPhoto::new(make(kind, index)))
                }),
            )
        };
        let mut owned = payload();
        let borrowed = payload();
        for form in [
            to_form_ref(&borrowed).unwrap().await.unwrap(),
            super::to_form(&mut owned).unwrap().await.unwrap(),
        ] {
            let boundary = form.boundary().to_owned();
            let mut request =
                client.post("http://localhost.invalid").multipart(form).build().unwrap();
            let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
            let parts = multipart_parts(&body, &boundary);
            let media: Value = serde_json::from_slice(&parts["media"]).unwrap();
            let media = media.as_array().unwrap();
            assert_eq!(media.len(), kinds.len(), "case {case}");
            let mut ids = BTreeSet::new();
            for (index, (entry, kind)) in media.iter().zip(kinds).enumerate() {
                let wire = entry["media"].as_str().unwrap();
                let expected = match kind {
                    0 => {
                        assert_eq!(wire, url.as_str(), "case {case}, slot {index}");
                        continue;
                    }
                    1 => {
                        assert_eq!(wire, format!("remote-{index}"), "case {case}, slot {index}");
                        continue;
                    }
                    2 => format!("memory-{index}").into_bytes(),
                    3 => path_bytes.clone(),
                    4 => b"reader fixture".to_vec(),
                    _ => unreachable!(),
                };
                let id = wire.strip_prefix("attach://").unwrap();
                assert!(ids.insert(id), "case {case}, duplicated attachment ID");
                assert_eq!(parts[id], expected, "case {case}, slot {index}");
            }
            assert_eq!(parts.len(), 2 + ids.len(), "case {case}, unexpected parts");
        }
    }
}

// This protects the complete paid-video path: nested InputFile values, JSON
// attach references, and the corresponding multipart file parts.
#[tokio::test]
async fn send_paid_media_video_attach_ids_match_multipart_file_parts() {
    let form = to_form_ref(&populated_paid_media()).unwrap().await.unwrap();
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
    let form = to_form_ref(&payload).unwrap().await.unwrap();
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
    let form = to_form_ref(&payload).unwrap().await.unwrap();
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

    for form in [
        to_form_ref(&payload).unwrap().await.unwrap(),
        super::to_form(&mut payload).unwrap().await.unwrap(),
    ] {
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

#[test]
fn unsupported_custom_payload_shapes_return_typed_errors() {
    use std::collections::BTreeMap;

    use serde::Serialize;

    use crate::requests::{MultipartPayload, Payload};

    macro_rules! payload {
        ($name:ident, $body:tt) => {
            #[derive(Serialize)]
            struct $name $body

            impl Payload for $name {
                const NAME: &'static str = "test";
                type Output = bool;
            }

            impl MultipartPayload for $name {
                fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
                fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
            }
        };
    }

    payload!(TuplePayload, { value: (u32, u32) });
    payload!(UnitPayload, { value: () });
    payload!(NonePayload, { value: Option<u32> });
    payload!(MapPayload, { value: BTreeMap<String, u32> });
    payload!(BadKeyPayload, {
        #[serde(flatten)]
        extra: BTreeMap<u32, String>,
    });

    fn unsupported<T>(result: Result<T, super::error::Error>) {
        assert!(matches!(result, Err(super::error::Error::UnsupportedShape(_))));
    }

    unsupported(to_form_ref(&TuplePayload { value: (1, 2) }));
    unsupported(to_form_ref(&UnitPayload { value: () }));
    unsupported(to_form_ref(&NonePayload { value: None }));
    unsupported(to_form_ref(&MapPayload { value: BTreeMap::from([("k".to_owned(), 1)]) }));
    unsupported(to_form_ref(&BadKeyPayload { extra: BTreeMap::from([(1, "x".to_owned())]) }));
}

#[tokio::test]
async fn failing_custom_key_returns_public_multipart_error() {
    use serde::{
        ser::{Error as _, SerializeMap as _},
        Serialize, Serializer,
    };

    use crate::{
        requests::{MultipartPayload, MultipartRequest, Payload, Request},
        Bot,
    };

    struct FailingKey;

    impl Serialize for FailingKey {
        fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(S::Error::custom("fixture key error"))
        }
    }

    struct CustomPayload;

    impl Serialize for CustomPayload {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_entry(&FailingKey, &"value")?;
            map.end()
        }
    }

    impl Payload for CustomPayload {
        const NAME: &'static str = "test";
        type Output = bool;
    }

    impl MultipartPayload for CustomPayload {
        fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
        fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
    }

    // A non-HTTP endpoint prevents any accidental network call.
    let url = reqwest::Url::parse("ftp://127.0.0.1:0").unwrap();
    let request = MultipartRequest::new(Bot::new("test-token").set_api_url(url), CustomPayload);

    for error in [request.send_ref().await.unwrap_err(), request.send().await.unwrap_err()] {
        assert!(error.is_multipart_serialization_error());
        assert!(error.to_string().contains("fixture key error"));
    }
}

#[test]
fn unfinished_top_level_map_entries_return_typed_errors() {
    use serde::{ser::SerializeMap as _, Serialize, Serializer};

    use crate::requests::{MultipartPayload, Payload};

    struct ManualMap(&'static str);

    impl Serialize for ManualMap {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(2))?;
            match self.0 {
                "pending" => {
                    map.serialize_key(&"k")?;
                    map.end()
                }
                "second-key" => {
                    map.serialize_key(&"k1")?;
                    map.serialize_key(&"k2")?;
                    map.serialize_value(&"v")?;
                    map.end()
                }
                "value-first" => {
                    map.serialize_value(&"v")?;
                    map.end()
                }
                _ => {
                    map.serialize_entry(&"k1", &"v1")?;
                    map.serialize_entry(&"k2", &"v2")?;
                    map.end()
                }
            }
        }
    }

    impl Payload for ManualMap {
        const NAME: &'static str = "test";
        type Output = bool;
    }

    impl MultipartPayload for ManualMap {
        fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
        fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
    }

    for mode in ["pending", "second-key", "value-first"] {
        assert!(
            matches!(to_form_ref(&ManualMap(mode)), Err(super::error::Error::UnsupportedShape(_))),
            "{mode}"
        );
    }
}

#[tokio::test]
async fn manual_map_payload_serializes_ordered_entries() {
    use serde::{ser::SerializeMap as _, Serialize, Serializer};

    use crate::requests::{MultipartPayload, Payload};

    struct ManualMap;

    impl Serialize for ManualMap {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry(&"k1", &"v1")?;
            map.serialize_entry(&"k2", &"v2")?;
            map.end()
        }
    }

    impl Payload for ManualMap {
        const NAME: &'static str = "test";
        type Output = bool;
    }

    impl MultipartPayload for ManualMap {
        fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
        fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
    }

    let form = to_form_ref(&ManualMap).unwrap().await.unwrap();
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart_parts(&body, &boundary);
    assert_eq!(parts["k1"], b"v1");
    assert_eq!(parts["k2"], b"v2");
    let wire = std::str::from_utf8(&body).unwrap();
    let first = wire.find("name=\"k1\"").unwrap();
    let second = wire.find("name=\"k2\"").unwrap();
    assert!(first < second, "{wire}");
}

#[tokio::test]
async fn string_key_flatten_map_still_serializes() {
    use std::collections::BTreeMap;

    use serde::Serialize;

    use crate::requests::{MultipartPayload, Payload};

    #[derive(Serialize)]
    struct FlattenPayload {
        name: String,
        #[serde(flatten)]
        extra: BTreeMap<String, String>,
    }

    impl Payload for FlattenPayload {
        const NAME: &'static str = "test";
        type Output = bool;
    }

    impl MultipartPayload for FlattenPayload {
        fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
        fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
    }

    let payload = FlattenPayload {
        name: "n".to_owned(),
        extra: BTreeMap::from([("k1".to_owned(), "v1".to_owned())]),
    };
    let form = to_form_ref(&payload).unwrap().await.unwrap();
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart_parts(&body, &boundary);
    assert_eq!(parts["name"], b"n");
    assert_eq!(parts["k1"], b"v1");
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
    let form = to_form_ref(&payload).unwrap().await.unwrap();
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

#[tokio::test]
async fn json_parts_discard_failed_values_before_continuing() {
    use serde::{
        ser::{SerializeSeq, SerializeStruct},
        Serialize, Serializer,
    };

    use crate::requests::{MultipartPayload, Payload};

    struct FailsAfterWriting;

    impl Serialize for FailsAfterWriting {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut state = serializer.serialize_seq(Some(2))?;
            state.serialize_element(&"partial")?;
            Err(serde::ser::Error::custom("fixture serialization error"))
        }
    }

    struct RecoverObject(bool);

    impl Serialize for RecoverObject {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut state = serializer.serialize_struct("RecoverObject", 2)?;
            if self.0 {
                state.serialize_field("before", &1)?;
            }
            assert!(state.serialize_field("failed", &FailsAfterWriting).is_err());
            state.serialize_field("after", &2)?;
            state.end()
        }
    }

    struct RecoverArray(bool);

    impl Serialize for RecoverArray {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut state = serializer.serialize_seq(None)?;
            if self.0 {
                state.serialize_element(&1)?;
            }
            assert!(state.serialize_element(&FailsAfterWriting).is_err());
            state.serialize_element(&2)?;
            state.end()
        }
    }

    #[derive(Serialize)]
    struct TestPayload {
        first_object: RecoverObject,
        later_object: RecoverObject,
        first_array: RecoverArray,
        later_array: RecoverArray,
    }

    impl Payload for TestPayload {
        const NAME: &'static str = "test";
        type Output = bool;
    }

    impl MultipartPayload for TestPayload {
        fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
        fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
    }

    let payload = TestPayload {
        first_object: RecoverObject(false),
        later_object: RecoverObject(true),
        first_array: RecoverArray(false),
        later_array: RecoverArray(true),
    };
    let form = to_form_ref(&payload).unwrap().await.unwrap();
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = multipart_parts(&body, &boundary);
    for (field, expected) in [
        ("first_object", r#"{"after":2}"#),
        ("later_object", r#"{"before":1,"after":2}"#),
        ("first_array", "[2]"),
        ("later_array", "[1,2]"),
    ] {
        assert_eq!(String::from_utf8_lossy(&parts[field]), expected, "{field}");
    }
}

#[tokio::test]
async fn multipart_map_rejects_bad_transitions_and_keeps_recovery_defined() {
    use serde::{ser::SerializeMap, Serializer};

    use super::{error::Error, serializers::MultipartSerializer};

    let new_map = || MultipartSerializer::new().serialize_map(None).unwrap();
    let mut map = new_map();
    assert!(matches!(map.serialize_value("no key"), Err(Error::UnsupportedShape(_))));
    map.serialize_key("keep").unwrap();
    assert!(matches!(map.serialize_key("overwrite"), Err(Error::UnsupportedShape(_))));
    map.serialize_value("value").unwrap();
    let form = map.end().unwrap();
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let bytes = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let expected = BTreeMap::from([("keep".into(), b"value".to_vec())]);
    assert_eq!(multipart_parts(&bytes, &boundary), expected);

    let mut map = new_map();
    map.serialize_key("dangling").unwrap();
    assert!(matches!(map.end(), Err(Error::UnsupportedShape(_))));

    let mut map = new_map();
    map.serialize_key("bad value").unwrap();
    assert!(matches!(map.serialize_value(&()), Err(Error::UnsupportedShape(_))));
    map.serialize_entry("new key", "new value").unwrap();
    assert!(map.end().is_ok());
}

#[tokio::test]
async fn unfinished_map_returns_public_multipart_error() {
    use serde::{ser::SerializeMap, Serialize, Serializer};

    use crate::{
        requests::{MultipartPayload, MultipartRequest, Payload, Request},
        Bot,
    };

    struct DanglingKey;

    impl Serialize for DanglingKey {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_key("dangling")?;
            map.end()
        }
    }

    impl Payload for DanglingKey {
        const NAME: &'static str = "test";
        type Output = bool;
    }

    impl MultipartPayload for DanglingKey {
        fn copy_files(&self, _: &mut dyn FnMut(InputFile)) {}
        fn move_files(&mut self, _: &mut dyn FnMut(InputFile)) {}
    }

    // Reject before transport; this scheme cannot issue an HTTP request.
    let url = reqwest::Url::parse("ftp://127.0.0.1:0").unwrap();
    let request = MultipartRequest::new(Bot::new("test-token").set_api_url(url), DanglingKey);
    for error in [request.send_ref().await.unwrap_err(), request.send().await.unwrap_err()] {
        assert!(error.is_multipart_serialization_error());
        assert!(error.to_string().contains("map ended before the pending key's value"));
    }
}

/// Parts by (name, filename, contents), allowing duplicate names.
/// Asserts every `attach://` reference in the media JSON resolves to a
/// file part with the same name (multiset equality), rather than mere
/// counts matching.
fn assert_attach_ids_match_parts(ids: &[String], parts: &[(String, String, Vec<u8>)]) {
    let mut expected: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut actual: Vec<&str> = parts
        .iter()
        .filter(|(name, _, _)| name != "media" && name != "chat_id")
        .map(|(name, _, _)| name.as_str())
        .collect();
    expected.sort_unstable();
    actual.sort_unstable();
    assert_eq!(expected, actual, "attach ids must match part names exactly");
}

async fn media_group_wire(files: Vec<InputFile>) -> (Vec<String>, Vec<(String, String, Vec<u8>)>) {
    use crate::{
        payloads::SendMediaGroup,
        types::{InputMediaGroupItem, InputMediaPhoto},
    };

    let payload = SendMediaGroup::new(
        ChatId(1),
        files.into_iter().map(|file| InputMediaGroupItem::Photo(InputMediaPhoto::new(file))),
    );
    let form = to_form_ref(&payload).unwrap().await.unwrap();
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = raw_parts(&body, &boundary);
    let media = parts.iter().find(|(name, _, _)| name == "media").expect("media part");
    let media_json: Value = serde_json::from_slice(&media.2).unwrap();
    let mut ids = Vec::new();
    collect_attach_ids(&media_json, &mut ids);
    (ids, parts)
}

fn file_parts(parts: &[(String, String, Vec<u8>)]) -> Vec<&(String, String, Vec<u8>)> {
    parts.iter().filter(|(name, _, _)| name != "media" && name != "chat_id").collect()
}

#[tokio::test]
async fn clone_before_id_initialization_gets_independent_attachment() {
    let file = InputFile::memory(&b"same-bytes"[..]).file_name("a.bin");
    let clone = file.clone();
    let (ids, parts) = media_group_wire(vec![file, clone]).await;
    assert_attach_ids_match_parts(&ids, &parts);
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1], "pre-init clones are independent attachments");
    let files = file_parts(&parts);
    assert_eq!(files.len(), 2);
    assert_ne!(files[0].0, files[1].0);
    assert_eq!(files[0].2, b"same-bytes");
    assert_eq!(files[1].2, b"same-bytes");
}

#[tokio::test]
async fn album_rebinds_clones_after_shared_id_initialization() {
    let file = InputFile::memory(&b"same-bytes"[..]).file_name("a.bin");
    // First use initializes the lazy attachment id (as a prior
    // serialization would).
    let _ = file.id();
    // An explicit filename override does not change identity.
    let clone = file.clone().file_name("other.bin");
    let (ids, parts) = media_group_wire(vec![file, clone]).await;
    assert_attach_ids_match_parts(&ids, &parts);
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1], "each album occurrence needs its own reference");
    let files = file_parts(&parts);
    assert_eq!(files.len(), 2);
    assert_ne!(files[0].0, files[1].0);
    assert_eq!(files[0].2, files[1].2);
    let mut filenames: Vec<&str> = files.iter().map(|part| part.1.as_str()).collect();
    filenames.sort_unstable();
    assert_eq!(filenames, ["a.bin", "other.bin"]);
}

#[tokio::test]
async fn distinct_instances_never_share_attachment_identity() {
    // Identical bytes and filename in distinct instances are independent
    // attachments (no content-based deduplication).
    let first = InputFile::memory(&b"same-bytes"[..]).file_name("a.bin");
    let second = InputFile::memory(&b"same-bytes"[..]).file_name("a.bin");
    let (ids, parts) = media_group_wire(vec![first, second]).await;
    assert_attach_ids_match_parts(&ids, &parts);
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert_eq!(file_parts(&parts).len(), 2);
}

#[tokio::test]
async fn owned_path_preserves_clone_before_init_independence() {
    use crate::{
        payloads::SendMediaGroup,
        types::{InputMediaGroupItem, InputMediaPhoto},
    };

    let file = InputFile::memory(&b"owned-bytes"[..]).file_name("owned.bin");
    let clone = file.clone();
    let mut payload = SendMediaGroup::new(
        ChatId(1),
        [file, clone]
            .into_iter()
            .map(|file| InputMediaGroupItem::Photo(InputMediaPhoto::new(file))),
    );
    let form = super::to_form(&mut payload).unwrap().await.unwrap();
    let boundary = form.boundary().to_owned();
    let mut request =
        Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
    let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
    let parts = raw_parts(&body, &boundary);
    let media = parts.iter().find(|(name, _, _)| name == "media").expect("media part");
    let media_json: Value = serde_json::from_slice(&media.2).unwrap();
    let mut ids = Vec::new();
    collect_attach_ids(&media_json, &mut ids);
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    let files = file_parts(&parts);
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|part| part.2 == b"owned-bytes"));
}

#[tokio::test]
async fn binary_payloads_ending_in_crlf_or_dashes_survive_byte_framing() {
    // Byte-level framing must preserve contents that end with framing-
    // like suffixes (and non-UTF-8 bytes) exactly.
    let first = InputFile::memory(&b"data\r\n--"[..]).file_name("first.bin");
    let second = InputFile::memory(&b"data\r\n\xff\xfe"[..]).file_name("second.bin");
    let (ids, parts) = media_group_wire(vec![first, second]).await;
    assert_attach_ids_match_parts(&ids, &parts);
    let files = file_parts(&parts);
    assert_eq!(files.len(), 2);
    let mut contents: Vec<&[u8]> = files.iter().map(|part| part.2.as_slice()).collect();
    contents.sort_unstable();
    assert_eq!(contents, [&b"data\r\n--"[..], &b"data\r\n\xff\xfe"[..]]);
}

#[tokio::test]
async fn media_group_rebinds_before_borrowed_and_owned_encoding() {
    use crate::{
        requests::{HasPayload, MultipartPayload, Requester},
        types::{InputMediaGroupItem as Item, InputMediaPhoto},
        Bot,
    };

    async fn parts(form: reqwest::multipart::Form) -> Vec<(String, String, Vec<u8>)> {
        let boundary = form.boundary().to_owned();
        let mut req =
            Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
        let body = req.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
        raw_parts(&body, &boundary)
    }

    let bytes = InputFile::memory(&b"same bytes\x00\xff"[..]);
    let preinit = bytes.clone().file_name("before.bin");
    let cached = serde_json::to_value(&bytes).unwrap();
    let left = bytes.clone().file_name("left.bin");
    let right = bytes.file_name("right.bin");
    assert_eq!(serde_json::to_value(&left).unwrap(), cached);
    assert_eq!(serde_json::to_value(&right).unwrap(), cached);
    assert_ne!(serde_json::to_value(&preinit).unwrap(), cached);

    let reader = InputFile::read(&b"reader replay"[..]);
    let _ = serde_json::to_value(&reader).unwrap();
    let distinct = file(b"other bytes", "cover.bin");
    let media: [Item; 6] = [
        InputMediaVideo::new(left).thumbnail(right).cover(distinct).into(),
        InputMediaPhoto::new(preinit).into(),
        InputMediaPhoto::new(reader.clone().file_name("read-a.bin")).into(),
        InputMediaPhoto::new(reader.file_name("read-b.bin")).into(),
        InputMediaPhoto::new(InputFile::file_id("previous-file".into())).into(),
        InputMediaPhoto::new(InputFile::url("https://example.test/album.png".parse().unwrap()))
            .into(),
    ];
    let bot = Bot::new("123:offline");
    let original = bot.send_media_group(ChatId(1), media);
    let unchanged = serde_json::to_value(original.payload_ref()).unwrap();

    assert!(original.payload_ref().prepare_multipart().is_some());
    let mut owned = original.payload_ref().clone();

    let expected = [
        (0, "media", "left.bin", &b"same bytes\x00\xff"[..]),
        (0, "thumbnail", "right.bin", &b"same bytes\x00\xff"[..]),
        (0, "cover", "cover.bin", &b"other bytes"[..]),
        (1, "media", "before.bin", &b"same bytes\x00\xff"[..]),
        (2, "media", "read-a.bin", &b"reader replay"[..]),
        (3, "media", "read-b.bin", &b"reader replay"[..]),
    ];
    // Collect each request body before preparing the next one to assert
    // successive reader replay, not simultaneous consumption.
    let forms = [
        parts(to_form_ref(original.payload_ref()).unwrap().await.unwrap()).await,
        parts(super::to_form(&mut owned).unwrap().await.unwrap()).await,
    ];
    assert_eq!(serde_json::to_value(original.payload_ref()).unwrap(), unchanged);
    for actual in forms {
        let media: Value =
            serde_json::from_slice(&actual.iter().find(|(name, _, _)| name == "media").unwrap().2)
                .unwrap();
        assert_eq!(media[4]["media"], "previous-file");
        assert_eq!(media[5]["media"], "https://example.test/album.png");
        let mut seen = BTreeSet::new();
        for (index, slot, filename, bytes) in expected {
            let name = media[index][slot].as_str().unwrap().strip_prefix("attach://").unwrap();
            assert!(seen.insert(name), "{index}/{slot}: shared reference {name}");
            let mut matching = actual.iter().filter(|(key, _, _)| key == name);
            let (_, actual_name, actual_bytes) = matching.next().unwrap();
            assert_eq!(actual_name, filename);
            assert_eq!(actual_bytes, bytes);
            assert!(matching.next().is_none());
        }
        assert_eq!(actual.len(), 2 + expected.len(), "no orphan file parts");
    }
}

#[test]
fn album_without_a_collision_uses_original_payload() {
    use crate::{payloads::SendMediaGroup, requests::MultipartPayload, types::InputMediaPhoto};

    let album = |files: [InputFile; 2]| {
        SendMediaGroup::new(ChatId(1), files.map(|file| InputMediaPhoto::new(file).into()))
    };
    let both_remote = album([
        InputFile::file_id("first".into()),
        InputFile::url("https://example.test/second.jpg".parse().unwrap()),
    ]);
    assert!(both_remote.prepare_multipart().is_none());

    let source = file(b"same", "clone.bin");
    let cold_clone = source.clone();
    let before = serde_json::to_value(&source).unwrap();
    let cold = album([source, cold_clone]);
    assert!(cold.prepare_multipart().is_none());
    assert_eq!(serde_json::to_value(&cold).unwrap()["media"][0]["media"], before);

    let independent = album([file(b"same", "same.bin"), file(b"same", "same.bin")]);
    let standalone = serde_json::to_value(&independent).unwrap();
    assert!(independent.prepare_multipart().is_none());
    assert_eq!(serde_json::to_value(&independent).unwrap(), standalone);
}

#[test]
fn legal_maximum_sticker_vector_avoids_a_snapshot_without_collisions() {
    use crate::{
        payloads::CreateNewStickerSet,
        requests::MultipartPayload,
        types::{InputSticker, StickerFormat, UserId},
    };

    let stickers = (0..50).map(|_| InputSticker {
        sticker: InputFile::memory(&b"identical source bytes in independent files"[..]),
        format: StickerFormat::Static,
        emoji_list: vec!["🙂".into()],
        mask_position: None,
        keywords: Vec::new(),
    });
    let payload = CreateNewStickerSet::new(UserId(1), "fixture_by_demo_bot", "Fixture", stickers);
    assert!(payload.prepare_multipart().is_none());
}

#[test]
fn maximum_poll_slot_count_with_independent_uploads_uses_original_payload() {
    use crate::{requests::MultipartPayload, types::PollType};

    let video = || {
        InputMediaVideo::new(file(b"video", "video.bin"))
            .thumbnail(file(b"thumb", "thumb.bin"))
            .cover(file(b"cover", "cover.bin"))
    };
    let options = (0..12).map(|id| {
        InputPollOption::new(format!("Option {id}")).media(InputPollOptionMedia::Video(video()))
    });
    let mut poll = SendPoll::new(ChatId(1), "Quiz", options);
    poll.type_ = Some(PollType::Quiz);
    poll.correct_option_ids = Some(vec![0]);
    poll.description = Some("Description".into());
    poll.media = Some(InputPollMedia::Video(video()));
    poll.explanation = Some("Explanation".into());
    poll.explanation_media = Some(InputPollMedia::Video(video()));
    let mut count = 0;
    poll.copy_attachments(&mut |_| count += 1);
    assert_eq!(count, 42);
    assert!(poll.prepare_multipart().is_none());
}

#[tokio::test]
async fn rich_and_inline_occurrences_bind_exact_filenames_and_bytes() {
    use crate::{
        payloads::{
            AnswerGuestQuery, AnswerInlineQuery, AnswerWebAppQuery, EditMessageText,
            SavePreparedInlineMessage, SendRichMessage, SendRichMessageSetters,
        },
        requests::MultipartPayload,
        types::{
            InlineQueryId, InlineQueryResult, InlineQueryResultArticle, InputMediaPhoto,
            InputMessageContent, InputRichBlock, InputRichBlockBlockQuotation, InputRichBlockPhoto,
            InputRichMessage, InputRichMessageContent, MessageId, UserId,
        },
    };

    async fn assert_form<T: MultipartPayload + serde::Serialize>(
        mut payload: T,
        json_field: &str,
        roots: &[&str],
        owned: bool,
    ) {
        let form = if owned {
            super::to_form(&mut payload).unwrap().await.unwrap()
        } else {
            super::to_form_ref(&payload).unwrap().await.unwrap()
        };
        let boundary = form.boundary().to_owned();
        let mut request =
            Client::new().post("http://localhost.invalid").multipart(form).build().unwrap();
        let body = request.body_mut().take().unwrap().collect().await.unwrap().to_bytes();
        let parts = raw_parts(&body, &boundary);
        let wire: Value = serde_json::from_slice(
            &parts.iter().find(|(name, _, _)| name == json_field).unwrap().2,
        )
        .unwrap();
        let mut names = BTreeSet::new();
        for root in roots {
            let rich = wire.pointer(root).expect("rich message slot");
            for (index, filename, bytes) in [
                (0, "primary.bin", b"reused".as_slice()),
                (1, "override.bin", b"reused".as_slice()),
                (2, "fresh.bin", b"distinct".as_slice()),
            ] {
                let ptr = format!("/blocks/{index}/blocks/0/photo/media");
                let name = rich
                    .pointer(&ptr)
                    .unwrap_or_else(|| panic!("missing {ptr} in {rich}"))
                    .as_str()
                    .unwrap()
                    .strip_prefix("attach://")
                    .unwrap();
                assert!(names.insert(name), "one name per occurrence");
                let mut matching = parts.iter().filter(|(field, _, _)| field == name);
                let (_, actual_name, actual_bytes) = matching.next().expect("referenced part");
                assert!(matching.next().is_none(), "must not append another part with same name");
                assert_eq!(actual_name, filename);
                assert_eq!(actual_bytes, bytes);
            }
            assert_eq!(rich.pointer("/blocks/3/blocks/0/photo/media").unwrap(), "remote-file-id");
        }
        let attachment_count = parts.iter().filter(|(_, filename, _)| !filename.is_empty()).count();
        assert_eq!(attachment_count, roots.len() * 3);
    }

    fn rich(primed: bool) -> InputRichMessage {
        let upload = file(b"reused", "primary.bin");
        if primed {
            let _ = serde_json::to_string(&upload).unwrap();
        }
        let renamed = upload.clone().file_name("override.bin");
        InputRichMessage::blocks(
            [
                upload,
                renamed,
                file(b"distinct", "fresh.bin"),
                InputFile::file_id("remote-file-id".into()),
            ]
            .map(|upload| {
                InputRichBlock::Blockquote(InputRichBlockBlockQuotation {
                    blocks: vec![InputRichBlock::Photo(InputRichBlockPhoto {
                        photo: InputMediaPhoto::new(upload),
                        caption: None,
                    })],
                    credit: None,
                })
            }),
        )
    }

    fn article(id: &str, rich: InputRichMessage) -> InlineQueryResult {
        InlineQueryResult::Article(InlineQueryResultArticle::new(
            id,
            "Rich",
            InputMessageContent::Rich(InputRichMessageContent::new(rich)),
        ))
    }

    for owned in [false, true] {
        for primed in [false, true] {
            let rich = rich(primed);
            assert_form(
                SendRichMessage::new(rich.clone()).chat_id(ChatId(1)),
                "rich_message",
                &[""],
                owned,
            )
            .await;
            assert_form(
                EditMessageText::rich(ChatId(1), MessageId(1), rich.clone()),
                "rich_message",
                &[""],
                owned,
            )
            .await;
            assert_form(
                AnswerGuestQuery::new("guest", article("guest", rich.clone())),
                "result",
                &["/input_message_content/rich_message"],
                owned,
            )
            .await;
            assert_form(
                AnswerWebAppQuery::new("web", article("web", rich.clone())),
                "result",
                &["/input_message_content/rich_message"],
                owned,
            )
            .await;
            assert_form(
                SavePreparedInlineMessage::new(UserId(1), article("prepared", rich.clone())),
                "result",
                &["/input_message_content/rich_message"],
                owned,
            )
            .await;
            assert_form(
                AnswerInlineQuery::new(
                    InlineQueryId("query".into()),
                    [article("first", rich.clone()), article("second", rich)],
                ),
                "results",
                &["/0/input_message_content/rich_message", "/1/input_message_content/rich_message"],
                owned,
            )
            .await;
        }
    }
}
