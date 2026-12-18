use ciborium::value::Value as Cbor;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use teloxide_core::types::{InlineQueryResult, InlineQueryResultArticle, InputMessageContent};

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
