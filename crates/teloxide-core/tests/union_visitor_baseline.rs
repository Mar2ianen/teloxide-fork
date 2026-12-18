//! Benign compatibility matrix for prospective schema-driven visitor analysis.
use ciborium::value::Value as Cbor;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use teloxide_core::types::{
    InlineQueryResult, InlineQueryResultLocation, InlineQueryResultVenue, InputMessageContent,
};

fn typed_cbor(value: &Value) -> Cbor {
    match value {
        Value::Null => Cbor::Null,
        Value::Bool(value) => Cbor::Bool(*value),
        Value::Number(value) => {
            if let Some(value) = value.as_i64() {
                Cbor::Integer(value.into())
            } else {
                Cbor::Float(value.as_f64().unwrap())
            }
        }
        Value::String(value) => Cbor::Text(value.clone()),
        Value::Array(values) => Cbor::Array(values.iter().map(typed_cbor).collect()),
        Value::Object(values) => Cbor::Map(
            values
                .iter()
                .map(|(key, value)| (Cbor::Text(key.clone()), typed_cbor(value)))
                .collect(),
        ),
    }
}

fn from_cbor<T: DeserializeOwned>(value: Cbor) -> T {
    let mut bytes = Vec::new();
    ciborium::into_writer(&value, &mut bytes).unwrap();
    ciborium::from_reader(bytes.as_slice()).unwrap()
}

fn tag_order(value: &Value, tag_first: bool) -> (String, Cbor) {
    let mut values = value.as_object().unwrap().clone();
    let tag = values.remove("type").unwrap();
    let body = serde_json::to_string(&values).unwrap();
    let body = &body[1..body.len() - 1];
    let json = if tag_first {
        format!(r#"{{"type":{tag},{body}}}"#)
    } else {
        format!(r#"{{{body},"type":{tag}}}"#)
    };
    let Cbor::Map(mut fields) = typed_cbor(&Value::Object(values)) else { unreachable!() };
    let entry = (Cbor::Text("type".to_owned()), typed_cbor(&tag));
    if tag_first {
        fields.insert(0, entry);
    } else {
        fields.push(entry);
    }
    (json, Cbor::Map(fields))
}

#[test]
fn variant_specific_fields_cannot_be_read_eagerly_before_the_result_tag() {
    let cases = [
        (
            json!({"type":"article","id":"a","title":"A","input_message_content":{"message_text":"ok"}}),
            "latitude",
        ),
        (
            json!({"type":"venue","id":"v","title":"V","address":"Street","latitude":1,"longitude":2}),
            "horizontal_accuracy",
        ),
        (json!({"type":"game","id":"g","game_short_name":"G"}), "input_message_content"),
    ];
    for (wire, ignored) in cases {
        let baseline = serde_json::from_str::<InlineQueryResult>(&wire.to_string()).unwrap();
        for extra in [Value::Null, json!("preview"), json!({"note":"draft"}), json!(["draft"])] {
            let mut input = wire.clone();
            input[ignored] = extra;
            for first in [true, false] {
                let (json, cbor) = tag_order(&input, first);
                assert_eq!(
                    serde_json::from_str::<InlineQueryResult>(&json).unwrap(),
                    baseline,
                    "{json}"
                );
                assert_eq!(from_cbor::<InlineQueryResult>(cbor), baseline);
            }
        }
    }
}

#[test]
fn known_location_treats_absent_and_explicit_null_accuracy_the_same() {
    let absent = json!({"type":"location","id":"l","title":"L","latitude":1,"longitude":2});
    let expected = InlineQueryResult::Location(InlineQueryResultLocation::new("l", "L", 1.0, 2.0));
    let mut explicit_null = absent.clone();
    explicit_null["horizontal_accuracy"] = Value::Null;
    for wire in [absent, explicit_null] {
        for first in [true, false] {
            let (json, cbor) = tag_order(&wire, first);
            assert_eq!(serde_json::from_str::<InlineQueryResult>(&json).unwrap(), expected);
            assert_eq!(from_cbor::<InlineQueryResult>(cbor), expected);
        }
    }

    let location: InlineQueryResultLocation = serde_json::from_str(
        r#"{"id":"l","title":"L","latitude":1.25,"longitude":2.5,"horizontal_accuracy":null}"#,
    )
    .unwrap();
    let venue: InlineQueryResultVenue = serde_json::from_str(
        r#"{"id":"v","title":"V","address":"Street","latitude":1.25,"longitude":2.5}"#,
    )
    .unwrap();
    assert_eq!(
        (location.latitude, location.longitude, location.horizontal_accuracy),
        (1.25, 2.5, None)
    );
    assert_eq!((venue.latitude, venue.longitude), (1.25, 2.5));
}

#[test]
fn standalone_and_nested_input_content_keep_existing_semantics() {
    let plain_text = json!({"message_text":"text"});
    let plus_ignored = json!({"message_text":"text","horizontal_accuracy":{"note":"draft"}});
    let plain_geo = json!({"latitude":1.25,"longitude":2.5});
    let plus_null = json!({"latitude":1.25,"longitude":2.5,"horizontal_accuracy":null});
    for (old, new) in [(plain_text, plus_ignored), (plain_geo, plus_null)] {
        let expected = serde_json::from_str::<InputMessageContent>(&old.to_string()).unwrap();
        assert_eq!(
            serde_json::from_str::<InputMessageContent>(&new.to_string()).unwrap(),
            expected
        );
        assert_eq!(from_cbor::<InputMessageContent>(typed_cbor(&new)), expected);
        let article = json!({"type":"article","id":"a","title":"A","input_message_content":new});
        for first in [true, false] {
            let (json, wire) = tag_order(&article, first);
            let tagged = serde_json::from_str::<InlineQueryResult>(&json).unwrap();
            let InlineQueryResult::Article(tagged) = tagged else { panic!("expected article") };
            assert_eq!(tagged.input_message_content, expected);
            let InlineQueryResult::Article(cbor) = from_cbor::<InlineQueryResult>(wire) else {
                panic!("expected article")
            };
            assert_eq!(cbor.input_message_content, expected);
        }
    }
    // A selector key's presence is significant even if its value is null.
    assert!(serde_json::from_str::<InputMessageContent>(
        r#"{"message_text":"text","latitude":null}"#,
    )
    .is_err());
}

#[test]
fn native_ron_supported_shapes_preserve_the_same_controls() {
    let expected: InputMessageContent = ron::from_str(r#"(message_text:"text")"#).unwrap();
    assert_eq!(
        ron::from_str::<InputMessageContent>(
            r#"(message_text:"text",horizontal_accuracy:"preview")"#
        )
        .unwrap(),
        expected
    );
    let absent = ron::from_str::<InputMessageContent>("(latitude:1.25,longitude:2.5)").unwrap();
    assert_eq!(
        ron::from_str::<InputMessageContent>(
            "(latitude:1.25,longitude:2.5,horizontal_accuracy:None)"
        )
        .unwrap(),
        absent
    );
    for wire in [
        json!({"type":"article","id":"a","title":"A","input_message_content":{"message_text":"ok"}}),
        json!({"type":"venue","id":"v","title":"V","address":"Street","latitude":1,"longitude":2}),
    ] {
        let typed = serde_json::from_str::<InlineQueryResult>(&wire.to_string()).unwrap();
        let ron = ron::to_string(&typed).unwrap();
        assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), typed);
        let ignored = if wire["type"] == "article" { "latitude" } else { "horizontal_accuracy" };
        let ron = format!(r#"{},{ignored}:"preview")"#, ron.strip_suffix(')').unwrap());
        assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), typed);
    }
}

#[test]
fn game_ignores_all_undeclared_geo_fields_in_wire_formats() {
    let game = json!({"type":"game","id":"g","game_short_name":"G"});
    let expected = serde_json::from_str::<InlineQueryResult>(&game.to_string()).unwrap();
    let cases = [
        (json!("preview"), r#""preview""#),
        (json!(true), "true"),
        (Value::Null, "None"),
        (json!(["draft"]), r#"["draft"]"#),
        (json!({"note":"draft"}), r#"{"note":"draft"}"#),
    ];
    let keys = ["latitude", "longitude", "horizontal_accuracy"];
    for (offset, _) in cases.iter().enumerate() {
        let mut input = game.clone();
        let mut ron_fields = Vec::new();
        for (index, key) in keys.iter().enumerate() {
            let (json_value, ron_value) = &cases[(offset + index) % cases.len()];
            input[*key] = json_value.clone();
            ron_fields.push(format!("{key}:{ron_value}"));
        }
        let fields = ron_fields.join(",");
        let ron_base = r#"id:"g",game_short_name:"G""#;
        for first in [true, false] {
            let (json, cbor) = tag_order(&input, first);
            assert_eq!(
                serde_json::from_str::<InlineQueryResult>(&json).unwrap(),
                expected,
                "{json}"
            );
            assert_eq!(from_cbor::<InlineQueryResult>(cbor), expected);
            let ron = if first {
                format!(r#"(type:"game",{ron_base},{fields})"#)
            } else {
                format!(r#"({ron_base},{fields},type:"game")"#)
            };
            assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), expected, "{ron}");
        }
    }
}
