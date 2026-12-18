//! Ordinary tagged-wire selection baselines, not a future overlap policy.
use ciborium::value::Value as Cbor;
use serde_json::{json, Map, Value};
use teloxide_core::types::*;

type Fields = Map<String, Value>;
type Decoder = fn(&str) -> serde_json::Result<InlineQueryResult>;

struct Family {
    tag: &'static str,
    cache_key: &'static str,
    remote_key: &'static str,
    shared: Fields,
    remote: Fields,
    decode_cached: Decoder,
    decode_remote: Decoder,
}

fn families() -> [Family; 7] {
    fn object(value: Value) -> Fields {
        value.as_object().unwrap().clone()
    }
    macro_rules! family {
        ($tag:literal, $key:literal, $remote_key:literal, $shared:tt, $remote:tt,
         $cached_dto:ty, $cached:ident, $remote_dto:ty, $non_cached:ident) => {
            Family {
                tag: $tag,
                cache_key: $key,
                remote_key: $remote_key,
                shared: object(json!($shared)),
                remote: object(json!($remote)),
                decode_cached: |text| {
                    serde_json::from_str::<$cached_dto>(text).map(InlineQueryResult::$cached)
                },
                decode_remote: |text| {
                    serde_json::from_str::<$remote_dto>(text).map(InlineQueryResult::$non_cached)
                },
            }
        };
    }
    [
        family!("audio", "audio_file_id", "audio_url", {}, {
            "audio_url":"https://example.test/clip.mp3", "title":"Clip"
        }, InlineQueryResultCachedAudio, CachedAudio, InlineQueryResultAudio, Audio),
        family!("document", "document_file_id", "document_url", {"title":"Document"}, {
            "document_url":"https://example.test/file.pdf", "mime_type":"application/pdf"
        }, InlineQueryResultCachedDocument, CachedDocument, InlineQueryResultDocument, Document),
        family!("gif", "gif_file_id", "gif_url", {}, {
            "gif_url":"https://example.test/clip.gif", "thumbnail_url":"https://example.test/thumb.jpg"
        }, InlineQueryResultCachedGif, CachedGif, InlineQueryResultGif, Gif),
        family!("mpeg4_gif", "mpeg4_file_id", "mpeg4_url", {}, {
            "mpeg4_url":"https://example.test/clip.mp4", "thumbnail_url":"https://example.test/thumb.jpg"
        }, InlineQueryResultCachedMpeg4Gif, CachedMpeg4Gif, InlineQueryResultMpeg4Gif, Mpeg4Gif),
        family!("photo", "photo_file_id", "photo_url", {}, {
            "photo_url":"https://example.test/photo.jpg", "thumbnail_url":"https://example.test/thumb.jpg"
        }, InlineQueryResultCachedPhoto, CachedPhoto, InlineQueryResultPhoto, Photo),
        family!("video", "video_file_id", "video_url", {"title":"Video"}, {
            "video_url":"https://example.test/video.mp4", "mime_type":"video/mp4",
            "thumbnail_url":"https://example.test/thumb.jpg"
        }, InlineQueryResultCachedVideo, CachedVideo, InlineQueryResultVideo, Video),
        family!("voice", "voice_file_id", "voice_url", {"title":"Voice"}, {
            "voice_url":"https://example.test/voice.ogg"
        }, InlineQueryResultCachedVoice, CachedVoice, InlineQueryResultVoice, Voice),
    ]
}

#[derive(Clone, Copy, Debug)]
enum Shape {
    CachedOnly,
    RemoteOnly,
    BothComplete,
    IncompleteCached,
}

const SHAPES: [Shape; 4] =
    [Shape::CachedOnly, Shape::RemoteOnly, Shape::BothComplete, Shape::IncompleteCached];

impl Family {
    fn fields(&self, shape: Shape) -> Fields {
        let mut fields = self.shared.clone();
        fields.insert("id".into(), json!("result"));
        if !matches!(shape, Shape::CachedOnly) {
            fields.extend(self.remote.clone());
        }
        match shape {
            Shape::CachedOnly | Shape::BothComplete => {
                fields.insert(self.cache_key.into(), json!("cached-file"));
            }
            Shape::IncompleteCached => {
                fields.insert(self.cache_key.into(), Value::Null);
            }
            Shape::RemoteOnly => {}
        }
        fields
    }

    fn expected(&self, shape: Shape, fields: &Fields) -> InlineQueryResult {
        let text = serde_json::to_string(fields).unwrap();
        let cached = (self.decode_cached)(&text);
        let remote = (self.decode_remote)(&text);

        match shape {
            Shape::CachedOnly => {
                assert!(remote.is_err(), "unexpected complete remote {}", self.tag);
                cached.unwrap()
            }
            Shape::RemoteOnly | Shape::IncompleteCached => {
                assert!(cached.is_err(), "unexpected complete cached {}", self.tag);
                remote.unwrap()
            }
            Shape::BothComplete => {
                // Both actual concrete DTOs must accept the same input before
                // the observed cached preference makes this an overlap case.
                assert!(remote.is_ok(), "remote is not complete {}", self.tag);
                cached.unwrap()
            }
        }
    }

    fn assert_result(&self, decoded: InlineQueryResult, expected: InlineQueryResult, wire: &str) {
        assert_eq!(decoded, expected, "{}: {wire}", self.tag);
        let chosen = serde_json::to_value(decoded).unwrap();
        assert_ne!(
            chosen.get(self.cache_key).is_some(),
            chosen.get(self.remote_key).is_some(),
            "{} did not serialize as exactly one branch: {wire}",
            self.tag,
        );
    }
}

fn ordered(tag: &str, fields: &Fields, tag_first: bool) -> Vec<(String, Value)> {
    let mut ordered: Vec<_> =
        fields.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
    let tag = ("type".into(), json!(tag));
    if tag_first {
        ordered.insert(0, tag);
    } else {
        ordered.push(tag);
    }
    ordered
}

fn json_text(fields: &[(String, Value)]) -> String {
    let body = fields
        .iter()
        .map(|(key, value)| format!("{}:{value}", serde_json::to_string(key).unwrap()))
        .collect::<Vec<_>>()
        .join(",");
    format!("{{{body}}}")
}

fn native_cbor(fields: &[(String, Value)]) -> InlineQueryResult {
    let body = fields
        .iter()
        .map(|(key, value)| {
            let value = match value {
                Value::String(value) => Cbor::Text(value.clone()),
                Value::Null => Cbor::Null,
                _ => unreachable!("fixture has only strings and null"),
            };
            (Cbor::Text(key.clone()), value)
        })
        .collect();
    let mut buffer = Vec::new();
    ciborium::into_writer(&Cbor::Map(body), &mut buffer).unwrap();
    ciborium::from_reader(buffer.as_slice()).unwrap()
}

fn ron_text(fields: &[(String, Value)]) -> String {
    let body = fields
        .iter()
        .map(|(key, value)| {
            let value = match value {
                Value::String(value) => ron::to_string(value).unwrap(),
                Value::Null => "None".into(),
                _ => unreachable!("fixture has only strings and null"),
            };
            format!("{key}:{value}")
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("({body})")
}

#[test]
fn shared_tag_precedence_json_and_cbor_in_both_tag_orders() {
    for family in families() {
        for shape in SHAPES {
            let fields = family.fields(shape);
            let expected = family.expected(shape, &fields);
            for tag_first in [true, false] {
                let ordered = ordered(family.tag, &fields, tag_first);
                let text = json_text(&ordered);
                let json = serde_json::from_str::<InlineQueryResult>(&text)
                    .unwrap_or_else(|error| panic!("{} {shape:?}: {text}: {error}", family.tag));
                family.assert_result(json, expected.clone(), &text);
                family.assert_result(native_cbor(&ordered), expected.clone(), &text);
            }
        }
    }
}

#[test]
fn shared_tag_precedence_native_ron_supported_shapes() {
    for family in families() {
        for shape in SHAPES {
            let fields = family.fields(shape);
            let expected = family.expected(shape, &fields);
            for tag_first in [true, false] {
                let wire = ron_text(&ordered(family.tag, &fields, tag_first));
                let decoded = ron::from_str::<InlineQueryResult>(&wire)
                    .unwrap_or_else(|error| panic!("{} {shape:?}: {wire}: {error}", family.tag));
                family.assert_result(decoded, expected.clone(), &wire);
            }
        }
    }
}
