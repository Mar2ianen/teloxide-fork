use ciborium::value::Value as Cbor;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use teloxide_core::types::{
    InlineQueryResult, InlineQueryResultArticle, InlineQueryResultLocation, InlineQueryResultVenue,
    InputMessageContent,
};

fn from_cbor<T: DeserializeOwned>(json_object: &Value) -> Result<T, String> {
    // Construct typed CBOR values directly; serializing an arbitrary-precision
    // JSON Number into the fixture would instead encode its JSON adapter map.
    fn fixture(value: &Value) -> Cbor {
        match value {
            Value::Object(fields) => Cbor::Map(
                fields.iter().map(|(key, val)| (Cbor::Text(key.clone()), fixture(val))).collect(),
            ),
            Value::String(value) => Cbor::Text(value.clone()),
            Value::Number(value) => Cbor::Float(value.as_f64().unwrap()),
            _ => panic!("unexpected fixture value: {value}"),
        }
    }

    let cbor = fixture(json_object);
    let mut buffer = Vec::new();
    ciborium::into_writer(&cbor, &mut buffer).unwrap();
    ciborium::from_reader(buffer.as_slice()).map_err(|error| error.to_string())
}

fn article(type_first: bool, content: &str) -> String {
    let body = format!(r#""id":"id","title":"title","input_message_content":{content}"#);
    if type_first {
        format!(r#"{{"type":"article",{body}}}"#)
    } else {
        format!(r#"{{{body},"type":"article"}}"#)
    }
}

#[test]
fn venue_only_fields_cannot_silently_disappear_into_location() {
    for field in ["foursquare_id", "foursquare_type", "google_place_id", "google_place_type"] {
        let wire_json = format!(r#"{{"latitude":1.25,"longitude":2.5,"{field}":"metadata"}}"#);
        let wire_ron = format!(r#"(latitude:1.25,longitude:2.5,{field}:Some("metadata"))"#);
        let content: Value = serde_json::from_str(&wire_json).unwrap();
        let concrete_article = json!({"id":"id","title":"title","input_message_content":content});
        let tagged_article = json!({
            "type":"article","id":"id","title":"title","input_message_content":content
        });

        let errors = [
            serde_json::from_str::<InputMessageContent>(&wire_json).unwrap_err().to_string(),
            ron::from_str::<InputMessageContent>(&wire_ron).unwrap_err().to_string(),
            from_cbor::<InputMessageContent>(&content).unwrap_err(),
            serde_json::from_value::<InlineQueryResultArticle>(concrete_article.clone())
                .unwrap_err()
                .to_string(),
            ron::from_str::<InlineQueryResultArticle>(&format!(
                r#"(id:"id",title:"title",input_message_content:{wire_ron})"#
            ))
            .unwrap_err()
            .to_string(),
            from_cbor::<InlineQueryResultArticle>(&concrete_article).unwrap_err(),
            from_cbor::<InlineQueryResult>(&tagged_article).unwrap_err(),
        ];
        for error in errors {
            assert!(error.contains("title") || error.contains("address"), "{field}: {error}");
        }

        for type_first in [true, false] {
            let json_error =
                serde_json::from_str::<InlineQueryResult>(&article(type_first, &wire_json))
                    .unwrap_err()
                    .to_string();
            let ron_error = ron::from_str::<InlineQueryResult>(&article(type_first, &wire_ron))
                .unwrap_err()
                .to_string();
            for error in [json_error, ron_error] {
                assert!(error.contains("title") || error.contains("address"), "{field}: {error}");
            }
        }
    }
}

#[test]
fn complete_venue_and_plain_location_keep_existing_public_wire() {
    let cases = [
        (json!({"latitude":1.25,"longitude":2.5}), r#"(latitude:1.25,longitude:2.5)"#, false),
        (
            json!({"latitude":1.25,"longitude":2.5,"title":"Library","address":"Main Street",
                "foursquare_id":"a","foursquare_type":"b","google_place_id":"c","google_place_type":"d"}),
            r#"(latitude:1.25,longitude:2.5,title:"Library",address:"Main Street",foursquare_id:Some("a"),foursquare_type:Some("b"),google_place_id:Some("c"),google_place_type:Some("d"))"#,
            true,
        ),
    ];
    for (wire, ron_wire, venue) in cases {
        let content: InputMessageContent = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(matches!(content, InputMessageContent::Venue(_)), venue);
        assert_eq!(matches!(content, InputMessageContent::Location(_)), !venue);
        assert_eq!(serde_json::to_value(&content).unwrap(), wire);
        assert_eq!(ron::from_str::<InputMessageContent>(ron_wire).unwrap(), content);
        assert_eq!(from_cbor::<InputMessageContent>(&wire).unwrap(), content);
        for type_first in [true, false] {
            let json =
                serde_json::from_str::<InlineQueryResult>(&article(type_first, &wire.to_string()))
                    .unwrap();
            let ron = ron::from_str::<InlineQueryResult>(&article(type_first, ron_wire)).unwrap();
            assert_eq!(ron, json);
            let InlineQueryResult::Article(article) = json else { panic!("expected article") };
            assert_eq!(article.input_message_content, content);
        }
    }
}

// Minimal valid variant fixtures from the typed decoder draft (#312).
const MINIMAL_INLINE_WIRES: [&str; 20] = [
    r#"{"type":"audio","id":"id","audio_file_id":"audio_file_id"}"#,
    r#"{"type":"audio","id":"id","audio_url":"https://audio-url.test/","title":"title"}"#,
    r#"{"type":"document","id":"id","title":"title","document_file_id":"document_file_id"}"#,
    r#"{"type":"document","id":"id","title":"title","document_url":"https://document-url.test/","mime_type":"application/pdf"}"#,
    r#"{"type":"gif","id":"id","gif_file_id":"gif_file_id"}"#,
    r#"{"type":"gif","id":"id","gif_url":"https://gif-url.test/","thumbnail_url":"https://thumb-url.test/"}"#,
    r#"{"type":"mpeg4_gif","id":"id","mpeg4_file_id":"mpeg4_file_id"}"#,
    r#"{"type":"mpeg4_gif","id":"id","mpeg4_url":"https://mpeg4-url.test/","thumbnail_url":"https://thumb-url.test/"}"#,
    r#"{"type":"photo","id":"id","photo_file_id":"photo_file_id"}"#,
    r#"{"type":"photo","id":"id","photo_url":"https://photo-url.test/","thumbnail_url":"https://thumb-url.test/"}"#,
    r#"{"type":"sticker","id":"id","sticker_file_id":"sticker_file_id"}"#,
    r#"{"type":"video","id":"id","video_file_id":"video_file_id","title":"title"}"#,
    r#"{"type":"video","id":"id","video_url":"https://video-url.test/","mime_type":"video/mp4","thumbnail_url":"https://thumb-url.test/","title":"title"}"#,
    r#"{"type":"voice","id":"id","voice_file_id":"voice_file_id","title":"title"}"#,
    r#"{"type":"voice","id":"id","voice_url":"https://voice-url.test/","title":"title"}"#,
    r#"{"type":"article","id":"id","title":"title","input_message_content":{"message_text":"message_text"}}"#,
    r#"{"type":"contact","id":"id","phone_number":"phone_number","first_name":"first_name"}"#,
    r#"{"type":"game","id":"id","game_short_name":"game_short_name"}"#,
    r#"{"type":"location","id":"id","latitude":1.0,"longitude":1.0,"title":"title"}"#,
    r#"{"type":"venue","id":"id","latitude":1.0,"longitude":1.0,"title":"title","address":"address"}"#,
];

fn with_tag_order(value: &Value, type_first: bool) -> String {
    let mut fields = value.as_object().unwrap().clone();
    let tag = fields.remove("type").unwrap();
    let encoded = serde_json::to_string(&fields).unwrap();
    let body = &encoded[1..encoded.len() - 1];
    if type_first {
        format!(r#"{{"type":{tag},{body}}}"#)
    } else {
        format!(r#"{{{body},"type":{tag}}}"#)
    }
}

// The tagged JSON Location/Venue union already has an independent
// arbitrary_precision buffering limitation. Decode the two concrete JSON DTOs
// here to test their nested delegate without conflating the outer tag with it.
// Both still exercise the complete outer union in RON and CBOR below.
fn decode_json_carrier(kind: &str, wire: &str) -> serde_json::Result<InlineQueryResult> {
    match kind {
        "location" => {
            serde_json::from_str::<InlineQueryResultLocation>(wire).map(InlineQueryResult::Location)
        }
        "venue" => {
            serde_json::from_str::<InlineQueryResultVenue>(wire).map(InlineQueryResult::Venue)
        }
        _ => serde_json::from_str(wire),
    }
}

#[test]
fn all_inline_delegates_keep_the_same_venue_contract() {
    // All nineteen data-bearing variants delegate to InputMessageContent.
    // Cached/remote kinds add another untagged buffer before that delegate.
    // Game is the only variant that doesn't have the field.
    let mut carriers = 0;
    for wire in MINIMAL_INLINE_WIRES {
        let template: Value = serde_json::from_str(wire).unwrap();
        let kind = template["type"].as_str().unwrap();
        for marker in ["foursquare_id", "foursquare_type", "google_place_id", "google_place_type"] {
            let venue = json!({
                "latitude":1.25, "longitude":2.5, "title":"Library", "address":"Main Street",
                (marker):"metadata"
            });
            let mut positive = template.clone();
            positive["input_message_content"] = venue;
            let first = with_tag_order(&positive, true);
            let last = with_tag_order(&positive, false);
            let expected: InlineQueryResult = decode_json_carrier(kind, &first)
                .unwrap_or_else(|error| panic!("{first}: {error}"));
            assert_eq!(decode_json_carrier(kind, &last).unwrap(), expected, "{last}");
            let encoded = serde_json::to_value(&expected).unwrap();
            let ron = ron::to_string(&expected).unwrap();
            assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), expected, "{ron}");
            assert_eq!(from_cbor::<InlineQueryResult>(&encoded).unwrap(), expected, "{encoded}");
            if kind == "game" {
                assert!(matches!(expected, InlineQueryResult::Game(_)));
                assert!(encoded.get("input_message_content").is_none());
                continue;
            }

            assert_eq!(encoded["input_message_content"][marker], "metadata", "{first}");
            assert_eq!(encoded["input_message_content"]["address"], "Main Street", "{first}");
            // Drop only the required address, keeping the identifying metadata.
            let mut incomplete = positive;
            incomplete["input_message_content"].as_object_mut().unwrap().remove("address");
            for type_first in [true, false] {
                let wire = with_tag_order(&incomplete, type_first);
                assert!(decode_json_carrier(kind, &wire).is_err(), "{wire}");
            }
            assert!(from_cbor::<InlineQueryResult>(&incomplete).is_err(), "{incomplete}");
            let incomplete_ron = ron.replace(r#"address:"Main Street","#, "");
            assert_ne!(incomplete_ron, ron);
            assert!(
                ron::from_str::<InlineQueryResult>(&incomplete_ron).is_err(),
                "{incomplete_ron}"
            );
        }
        carriers += usize::from(kind != "game");
    }
    assert_eq!(carriers, 19);
}
