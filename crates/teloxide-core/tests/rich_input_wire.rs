use teloxide_core::types::{InputMessageContent, InputRichMessage};

const MARKER_LATITUDE: &str = r#"{"$serde_json::private::Number":"12.5"}"#;

fn rich_with_map(latitude: &str) -> String {
    format!(
        r#"{{"blocks":[{{"type":"map","location":{{"latitude":{latitude},"longitude":3.125}},"zoom":10,"width":200,"height":120}}]}}"#
    )
}

fn decode_rich(wire: &str) -> Result<InputRichMessage, serde_json::Error> {
    let content = format!(r#"{{"rich_message":{wire}}}"#);
    match serde_json::from_str::<InputMessageContent>(&content)? {
        InputMessageContent::Rich(content) => Ok(content.rich_message),
        _ => unreachable!("the envelope contains only the rich_message discriminator"),
    }
}

#[test]
fn rich_blocks_reject_marker_shaped_numeric_fields() {
    let wire = rich_with_map(MARKER_LATITUDE);
    assert!(
        decode_rich(&wire).is_err(),
        "object-shaped latitude must not decode as f64, including with arbitrary_precision"
    );
}

#[test]
fn rich_blocks_reject_duplicate_decoded_numeric_keys() {
    let wire = r#"{"blocks":[{"type":"map","location":{"latitude":12.5,"\u006catitude":13.5,"longitude":3.125},"zoom":10,"width":200,"height":120}]}"#;
    assert!(decode_rich(wire).is_err());
}

#[test]
fn rich_blocks_keep_genuine_fractional_numbers() {
    let wire = rich_with_map("12.5");
    let rich = decode_rich(&wire).unwrap();
    let value = serde_json::to_value(&rich).unwrap();
    assert_eq!(value["blocks"][0]["location"]["latitude"], 12.5);
    assert_eq!(value["blocks"][0]["location"]["longitude"], 3.125);

    let wide = rich_with_map("1.234567890123456789e100");
    let rich = decode_rich(&wide).unwrap();
    let value = serde_json::to_value(rich).unwrap();
    let expected = serde_json::from_str::<f64>("1.234567890123456789e100").unwrap();
    assert_eq!(value["blocks"][0]["location"]["latitude"].as_f64(), Some(expected));
}

#[test]
fn input_message_content_accepts_type_later_fallback() {
    let wire = r#"{"blocks":[{"location":{"latitude":12.5,"longitude":3.125},"zoom":10,"width":200,"height":120,"type":"map"}]}"#;
    let rich = decode_rich(wire).unwrap();
    assert!(rich.blocks_ref().is_some());

    let malformed = r#"{"blocks":[{"location":{"latitude":{"$serde_json::private::Number":"12.5"},"longitude":3.125},"zoom":10,"width":200,"height":120,"type":"map"}]}"#;
    assert!(decode_rich(malformed).is_err());
}

#[test]
fn conflicting_content_shapes_are_rejected_before_decoding_rich_payload() {
    let wire = r#"{"message_text":"text","rich_message":{"blocks":[{"type":"unknown"}]}}"#;
    let error = serde_json::from_str::<InputMessageContent>(wire).unwrap_err();
    assert!(error.to_string().contains("conflicting shapes"), "{error}");
}

#[test]
fn normalized_value_cannot_recover_marker_shaped_rich_numeric_input() {
    let wire = rich_with_map(MARKER_LATITUDE);
    let envelope = format!(r#"{{"rich_message":{wire}}}"#);
    let value: serde_json::Value = serde_json::from_str(&envelope).unwrap();
    if value["rich_message"]["blocks"][0]["location"]["latitude"].as_f64() == Some(12.5) {
        // arbitrary_precision normalizes this object before the type decoder
        // receives the Value; raw-text decoding remains the authoritative
        // rejection boundary.
        assert!(serde_json::from_value::<InputMessageContent>(value).is_ok());
    } else {
        assert!(value["rich_message"]["blocks"][0]["location"]["latitude"].is_object());
        assert!(serde_json::from_value::<InputMessageContent>(value).is_err());
    }
}

#[test]
fn existing_ron_struct_and_inline_geo_paths_keep_working() {
    use teloxide_core::types::InlineQueryResult;

    let plain: InputMessageContent = ron::from_str(r#"(message_text:"hello")"#).unwrap();
    assert!(matches!(plain, InputMessageContent::Text(text) if text.message_text == "hello"));

    for wire in [
        r#"{"type":"article","id":"a","title":"t","input_message_content":{"latitude":1.25,"longitude":2.5,"horizontal_accuracy":null}}"#,
        r#"{"id":"a","title":"t","input_message_content":{"latitude":1.25,"longitude":2.5,"horizontal_accuracy":null},"type":"article"}"#,
    ] {
        let InlineQueryResult::Article(article) = serde_json::from_str(wire).unwrap() else {
            panic!("expected article");
        };
        let InputMessageContent::Location(location) = article.input_message_content else {
            panic!("expected location");
        };
        assert_eq!((location.latitude, location.longitude), (1.25, 2.5));
        assert_eq!(location.horizontal_accuracy, None);
    }
}

#[test]
fn legacy_geo_input_message_content_decodes_by_shape_in_ron() {
    let location: InputMessageContent = ron::from_str("(latitude:1.25,longitude:2.5)").unwrap();
    assert!(matches!(
        location,
        InputMessageContent::Location(location)
            if (location.latitude, location.longitude) == (1.25, 2.5)
    ));
    let venue: InputMessageContent =
        ron::from_str(r#"(latitude:1.25,longitude:2.5,title:"Library",address:"Main Street")"#)
            .unwrap();
    assert!(matches!(
        venue,
        InputMessageContent::Venue(venue)
            if (venue.latitude, venue.longitude) == (1.25, 2.5)
            && venue.title == "Library"
            && venue.address == "Main Street"
    ));
    assert!(ron::from_str::<InputMessageContent>(
        r#"(latitude:1.25,longitude:2.5,address:"Main Street")"#
    )
    .is_err());
}

#[test]
fn public_geo_decoders_preserve_signed_zero_instead_of_normalizing_it() {
    use teloxide_core::types::InlineQueryResult;

    fn assert_location(content: InputMessageContent, expected: f64) {
        let InputMessageContent::Location(location) = content else {
            panic!("expected location, got {content:?}");
        };
        assert_eq!(location.latitude.to_bits(), expected.to_bits());
        assert_eq!(location.longitude.to_bits(), expected.to_bits());
    }

    for (number, expected) in [("-0", -0.0), ("-0.0", -0.0), ("0", 0.0), ("0.0", 0.0)] {
        let content = format!(r#"{{"latitude":{number},"longitude":{number}}}"#);
        assert_location(serde_json::from_str(&content).unwrap(), expected);
        for wire in [
            format!(
                r#"{{"type":"article","id":"a","title":"T","input_message_content":{content}}}"#
            ),
            format!(
                r#"{{"id":"a","title":"T","input_message_content":{content},"type":"article"}}"#
            ),
        ] {
            let InlineQueryResult::Article(article) = serde_json::from_str(&wire).unwrap() else {
                panic!("expected article");
            };
            assert_location(article.input_message_content, expected);
        }
    }
    assert_location(ron::from_str("(latitude:-0.0,longitude:-0.0)").unwrap(), -0.0);
}

#[test]
fn concrete_inline_article_preserves_rich_content_in_both_field_orders() {
    use teloxide_core::types::{InlineQueryResult, InlineQueryResultArticle};

    for (number, expected) in [("-0.0", -0.0f64), ("1.25", 1.25)] {
        let map = rich_with_map(number);
        for wire in [
            format!(r#"{{"id":"a","title":"T","input_message_content":{{"rich_message":{map}}}}}"#),
            format!(r#"{{"input_message_content":{{"rich_message":{map}}},"title":"T","id":"a"}}"#),
        ] {
            let article: InlineQueryResultArticle = serde_json::from_str(&wire).unwrap();
            let InputMessageContent::Rich(content) = &article.input_message_content else {
                panic!("expected rich article content");
            };
            let decoded = serde_json::to_value(&content.rich_message).unwrap();
            let location = &decoded["blocks"][0]["location"];
            assert_eq!(location["latitude"].as_f64().unwrap().to_bits(), expected.to_bits());
            assert_eq!(location["longitude"], 3.125);

            // The enum's outgoing representation embeds the same structured
            // object; this does not assert enum deserialization support.
            let outgoing = serde_json::to_value(InlineQueryResult::Article(article)).unwrap();
            assert_eq!(outgoing["type"], "article");
            assert_eq!(outgoing["input_message_content"]["rich_message"], decoded);
        }
    }
}

#[test]
fn tagged_inline_article_preserves_rich_text_sources() {
    use teloxide_core::types::InlineQueryResult;

    for source in [r#""html":"<b>Hello</b>""#, r#""markdown":"**Hello**""#] {
        let content = format!(
            r#""input_message_content":{{"rich_message":{{{source},"is_rtl":false,"skip_entity_detection":true,"future_field":"ignored"}}}}"#
        );
        for wire in [
            format!(r#"{{"type":"article","id":"a","title":"T","description":"D",{content}}}"#),
            format!(r#"{{{content},"title":"T","id":"a","description":"D","type":"article"}}"#),
        ] {
            let result: InlineQueryResult = serde_json::from_str(&wire).unwrap();
            let encoded = serde_json::to_value(result).unwrap();
            let rich = &encoded["input_message_content"]["rich_message"];
            assert_eq!(encoded["description"], "D");
            assert_eq!(rich["is_rtl"], false);
            assert_eq!(rich["skip_entity_detection"], true);
            let expected: serde_json::Value =
                serde_json::from_str(&format!("{{{source}}}")).unwrap();
            for (key, value) in expected.as_object().unwrap() {
                assert_eq!(&rich[key], value);
            }
        }
    }
}

#[test]
fn tagged_inline_article_rich_map_preserves_coordinates_and_caption() {
    use teloxide_core::types::{InlineQueryResult, InlineQueryResultArticle};

    // Detect serde_json feature unification using its public number API.
    let precise = "0.1234567890123456789012345";
    let arbitrary_precision = precise.parse::<serde_json::Number>().unwrap().to_string() == precise;

    for number in ["1.25", "-0.0"] {
        let map = format!(
            r#"{{"type":"map","location":{{"latitude":{number},"longitude":-2.5}},"zoom":12,"width":200,"caption":{{"text":"Library","credit":{{"type":"italic","text":"City"}}}}}}"#
        );
        let rich = format!(r#"{{"blocks":[{{"type":"blockquote","blocks":[{map}]}}]}}"#);
        let content = format!(r#""input_message_content":{{"rich_message":{rich}}}"#);
        let wire = format!(r#"{{"id":"map","title":"Map",{content}}}"#);
        // The unbuffered concrete type still supports fractions under AP.
        let article: InlineQueryResultArticle = serde_json::from_str(&wire).unwrap();
        let wanted = InlineQueryResult::Article(article);

        for wire in [
            format!(r#"{{"type":"article","id":"map","title":"Map",{content}}}"#),
            format!(r#"{{"id":"map","title":"Map",{content},"type":"article"}}"#),
        ] {
            match serde_json::from_str::<InlineQueryResult>(&wire) {
                Ok(actual) => assert_same_inline_map(&actual, &wanted),
                Err(error) if arbitrary_precision => {
                    // #913: permit only today's tagged-replay limitation.
                    // A future decoder can succeed without weakening this test.
                    assert!(
                        error.to_string().contains("invalid type: map, expected f64"),
                        "{error}"
                    );
                }
                Err(error) => panic!("default JSON rejected an ordinary Rich map: {error}"),
            }
        }

        let ron = ron::to_string(&wanted).unwrap();
        assert_same_inline_map(&ron::from_str(&ron).unwrap(), &wanted);
        let mut cbor = Vec::new();
        ciborium::into_writer(&wanted, &mut cbor).unwrap();
        assert_same_inline_map(&ciborium::from_reader(cbor.as_slice()).unwrap(), &wanted);
    }

    fn assert_same_inline_map(actual: &InlineQueryResult, expected: &InlineQueryResult) {
        assert_eq!(actual, expected);
        // Float PartialEq alone cannot distinguish the two zero signs.
        let latitude = |value| {
            serde_json::to_value(value).unwrap()["input_message_content"]["rich_message"]["blocks"]
                [0]["blocks"][0]["location"]["latitude"]
                .as_f64()
                .unwrap()
                .to_bits()
        };
        assert_eq!(latitude(actual), latitude(expected));
    }
}

#[test]
fn tagged_inline_article_rich_text_sources_roundtrip_ron_and_cbor() {
    use teloxide_core::types::{
        InlineQueryResult, InlineQueryResultArticle, InputRichMessageContent,
    };

    for message in [InputRichMessage::html("<b>Hello</b>"), InputRichMessage::markdown("**Hello**")]
    {
        let expected = InlineQueryResult::Article(InlineQueryResultArticle::new(
            "a",
            "T",
            InputMessageContent::Rich(InputRichMessageContent::new(message)),
        ));

        let ron = ron::to_string(&expected).unwrap();
        let decoded: InlineQueryResult = ron::from_str(&ron).unwrap();
        assert_eq!(decoded, expected, "{ron}");

        let mut cbor = Vec::new();
        ciborium::into_writer(&expected, &mut cbor).unwrap();
        let decoded: InlineQueryResult = ciborium::from_reader(cbor.as_slice()).unwrap();
        assert_eq!(decoded, expected);
    }
}

#[test]
fn tagged_article_rich_text_matches_direct_nullable_and_duplicate_flags() {
    use teloxide_core::types::InlineQueryResult;
    for (fields, valid) in [
        (r#""html":"Hello","blocks":null,"media":null,"future_flag":true"#, true),
        (r#""markdown":"Hello","is_rtl":true,"is_rtl":false"#, false),
        (r#""html":"Hello","skip_entity_detection":false,"skip_entity_detection":true"#, false),
    ] {
        let wire = format!(r#"{{"rich_message":{{{fields}}}}}"#);
        let direct = serde_json::from_str::<InputMessageContent>(&wire);
        let tagged =
            format!(r#"{{"type":"article","id":"a","title":"T","input_message_content":{wire}}}"#);
        let replayed = serde_json::from_str::<InlineQueryResult>(&tagged);
        assert_eq!(direct.is_ok(), valid);
        assert_eq!(replayed.is_ok(), valid);
        if let Ok(InlineQueryResult::Article(article)) = replayed {
            assert_eq!(article.input_message_content, direct.unwrap());
        }
    }
}

#[test]
fn tagged_inline_rich_text_handles_cached_remote_and_ignored_content() {
    use teloxide_core::types::InlineQueryResult;

    let caption = r#""input_message_content":{"rich_message":{"html":"<b>Hello</b>"}}"#;
    for (fields, cached) in [
        (r#""id":"p","photo_file_id":"file","caption":"caption""#, true),
        (
            r#""id":"p","photo_url":"https://example.test/photo","thumbnail_url":"https://example.test/thumbnail""#,
            false,
        ),
    ] {
        for json in [
            format!(r#"{{"type":"photo",{fields},{caption}}}"#),
            format!(r#"{{{caption},{fields},"type":"photo"}}"#),
        ] {
            let result: InlineQueryResult = serde_json::from_str(&json).unwrap();
            assert_eq!(matches!(result, InlineQueryResult::CachedPhoto(_)), cached);
            assert_eq!(matches!(result, InlineQueryResult::Photo(_)), !cached);
            let ron = ron::to_string(&result).unwrap();
            assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), result);
            let mut cbor = Vec::new();
            ciborium::into_writer(&result, &mut cbor).unwrap();
            assert_eq!(
                ciborium::from_reader::<InlineQueryResult, _>(cbor.as_slice()).unwrap(),
                result
            );
            let encoded = serde_json::to_value(result).unwrap();
            assert_eq!(encoded["input_message_content"]["rich_message"]["html"], "<b>Hello</b>");
        }
    }

    let missing = r#"{"type":"photo","id":"p","photo_file_id":"file"}"#;
    let InlineQueryResult::CachedPhoto(photo) = serde_json::from_str(missing).unwrap() else {
        panic!("expected cached photo");
    };
    assert!(photo.input_message_content.is_none());

    let game = r#"{"input_message_content":42,"id":"g","game_short_name":"game","type":"game"}"#;
    assert!(matches!(serde_json::from_str(game), Ok(InlineQueryResult::Game(_))));
}

#[test]
fn tagged_inline_decode_restores_direct_rich_mode_on_error() {
    use teloxide_core::types::InlineQueryResult;
    let rejected = r#"{"type":"photo","id":"p","photo_file_id":"file","input_message_content":{"rich_message":{"html":"Hello","markdown":"Hello"}}}"#;
    assert!(serde_json::from_str::<InlineQueryResult>(rejected).is_err());
    let ordinary_wire = rich_with_map("-0.0");
    let rich = decode_rich(&ordinary_wire).unwrap();
    let encoded = serde_json::to_value(rich).unwrap();
    assert_eq!(
        encoded["blocks"][0]["location"]["latitude"].as_f64().unwrap().to_bits(),
        (-0.0f64).to_bits()
    );
}

#[test]
fn tagged_inline_rich_media_roundtrips_with_nested_tags_in_both_orders() {
    use teloxide_core::types::InlineQueryResult;
    for video in [
        r#"{"type":"video","media":"video-file","width":320,"duration":2}"#,
        r#"{"media":"video-file","width":320,"duration":2,"type":"video"}"#,
    ] {
        let wire = format!(
            r#"{{"id":"a","title":"T","input_message_content":{{"rich_message":{{"html":"Hello","media":[{{"id":"p","media":{{"type":"photo","media":"photo-file"}}}},{{"id":"v","media":{video}}}]}}}},"type":"article"}}"#
        );
        let value: InlineQueryResult = serde_json::from_str(&wire).unwrap();
        let exported = serde_json::to_value(&value).unwrap();
        let media = &exported["input_message_content"]["rich_message"]["media"];
        assert_eq!(media[0]["media"]["media"], "photo-file");
        assert_eq!(media[1]["media"]["width"], 320);
        assert_eq!(media[1]["media"]["duration"], 2);
        let ron = ron::to_string(&value).unwrap();
        assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), value);
        let mut cb = Vec::new();
        ciborium::into_writer(&value, &mut cb).unwrap();
        assert_eq!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(), value);
    }
}

#[test]
fn tagged_inline_rich_media_keeps_typed_integer_and_duplicate_checks() {
    use teloxide_core::types::InlineQueryResult;
    for video in [
        r#"{"type":"video","media":"video-file","width":320.25}"#,
        r#"{"type":"video","media":"video-file","width":4294967296}"#,
        r#"{"type":"video","media":"video-file","width":320,"width":640}"#,
        r#"{"type":"video","media":"video-file","future":{"key":"one","key":"two"}}"#,
    ] {
        let wire = format!(
            r#"{{"type":"article","id":"a","title":"T","input_message_content":{{"rich_message":{{"html":"Hello","media":[{{"id":"v","media":{video}}}]}}}}}}"#
        );
        assert!(serde_json::from_str::<InlineQueryResult>(&wire).is_err());
    }
}

#[test]
fn tagged_inline_rich_media_accepts_remaining_reference_kinds() {
    use teloxide_core::types::InlineQueryResult;
    for kind in ["animation", "audio", "document", "voice_note"] {
        let wire = format!(
            r#"{{"type":"article","id":"a","title":"T","input_message_content":{{"rich_message":{{"markdown":"Hello","media":[{{"id":"m","media":{{"type":"{kind}","media":"ordinary-file","caption":"caption"}}}}]}}}}}}"#
        );
        let value: InlineQueryResult = serde_json::from_str(&wire).unwrap();
        let exported = serde_json::to_value(&value).unwrap();
        let media = &exported["input_message_content"]["rich_message"]["media"][0]["media"];
        assert_eq!(media["type"], kind);
        assert_eq!(media["media"], "ordinary-file");
        assert_eq!(media["caption"], "caption");
        let ron = ron::to_string(&value).unwrap();
        assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), value);
        let mut cb = Vec::new();
        ciborium::into_writer(&value, &mut cb).unwrap();
        assert_eq!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(), value);
    }
}

#[test]
fn tagged_inline_rich_media_does_not_normalize_nonintegral_ron_or_cbor() {
    use ciborium::Value;
    use teloxide_core::types::InlineQueryResult;
    let valid = r#"{"type":"article","id":"a","title":"T","input_message_content":{"rich_message":{"html":"Hello","media":[{"id":"v","media":{"type":"video","media":"file","width":320,"future":"note"}}]}}}"#;
    let decoded: InlineQueryResult = serde_json::from_str(valid).unwrap();

    let ron = ron::to_string(&decoded).unwrap();
    let fractional =
        ron.replace("width:Some(320)", "width:Some(320.5)").replace("width:320", "width:320.5");
    assert_ne!(fractional, ron);
    assert!(ron::from_str::<InlineQueryResult>(&fractional).is_err());

    fn make_width_fractional(v: &mut Value) -> bool {
        match v {
            Value::Map(items) => items.iter_mut().any(|(key, value)| {
                if key.as_text() == Some("width") {
                    *value = Value::Float(320.5);
                    true
                } else {
                    make_width_fractional(value)
                }
            }),
            Value::Array(items) => items.iter_mut().any(make_width_fractional),
            _ => false,
        }
    }

    let mut cb = Vec::new();
    ciborium::into_writer(&decoded, &mut cb).unwrap();
    let mut model = ciborium::from_reader::<Value, _>(cb.as_slice()).unwrap();
    assert!(make_width_fractional(&mut model));
    cb.clear();
    ciborium::into_writer(&model, &mut cb).unwrap();
    assert!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).is_err());
}

#[test]
fn tagged_inline_rich_plain_blocks_match_direct_wire_and_roundtrip() {
    use teloxide_core::types::InlineQueryResult;
    for heading in [
        r#"{"type":"heading","text":"Title","size":2}"#,
        r#"{"text":"Title","size":2,"type":"heading"}"#,
    ] {
        let wire = format!(
            r#"{{"rich_message":{{"blocks":[{heading},{{"type":"paragraph","text":"Hello"}},{{"type":"footer","text":"End"}},{{"type":"pre","text":"line","language":"rust"}},{{"type":"anchor","name":"section"}},{{"type":"divider"}},{{"type":"mathematical_expression","expression":"x+1"}}]}}}}"#
        );
        let direct = serde_json::from_str::<InputMessageContent>(&wire).unwrap();
        let outer =
            format!(r#"{{"id":"a","input_message_content":{wire},"title":"T","type":"article"}}"#);
        let result: InlineQueryResult = serde_json::from_str(&outer).unwrap();
        let InlineQueryResult::Article(article) = &result else { panic!("expected article") };
        assert_eq!(article.input_message_content, direct);
        let ron = ron::to_string(&result).unwrap();
        assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), result);
        let mut cb = Vec::new();
        ciborium::into_writer(&result, &mut cb).unwrap();
        assert_eq!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(), result);
    }
}

#[test]
fn tagged_inline_rich_plain_blocks_reject_noninteger_and_duplicate_sizes() {
    use teloxide_core::types::InlineQueryResult;
    for heading in [
        r#"{"type":"heading","text":"Title","size":2.5}"#,
        r#"{"type":"heading","text":"Title","size":256}"#,
        r#"{"type":"heading","text":"Title","size":2,"size":3}"#,
    ] {
        let outer = format!(
            r#"{{"type":"article","id":"a","title":"T","input_message_content":{{"rich_message":{{"blocks":[{heading}]}}}}}}"#
        );
        assert!(serde_json::from_str::<InlineQueryResult>(&outer).is_err());
    }
}

use teloxide_core::types as fixture_types;

#[path = "fixtures/rich_inline_round_trip.rs"]
mod rich_inline_fixture;

#[test]
fn rich_inline_round_trip_with_referenced_media_and_flat_blocks() {
    assert!(rich_inline_fixture::rich_inline_round_trip());
}

#[test]
fn tagged_inline_rich_quote_preserves_nested_styles_across_formats() {
    use teloxide_core::types::InlineQueryResult;
    for italics in
        [r#"{"type":"italic","text":"and italic"}"#, r#"{"text":"and italic","type":"italic"}"#]
    {
        let wire = format!(
            r#"{{"rich_message":{{"blocks":[{{"type":"blockquote","credit":{{"type":"underline","text":"Source"}},"blocks":[{{"type":"paragraph","text":["Plain",{{"type":"bold","text":["bold",{italics}]}}]}},{{"type":"heading","text":"Heading","size":2}}]}}]}}}}"#
        );
        let direct = serde_json::from_str::<InputMessageContent>(&wire).unwrap();
        let outer =
            format!(r#"{{"id":"a","input_message_content":{wire},"title":"T","type":"article"}}"#);
        let result: InlineQueryResult = serde_json::from_str(&outer).unwrap();
        let InlineQueryResult::Article(article) = &result else { panic!("expected article") };
        assert_eq!(article.input_message_content, direct);
        let ron = ron::to_string(&result).unwrap();
        assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), result);
        let mut cb = Vec::new();
        ciborium::into_writer(&result, &mut cb).unwrap();
        assert_eq!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(), result);
    }
}

#[test]
fn tagged_inline_rich_quote_rejects_duplicate_nested_fields() {
    use teloxide_core::types::InlineQueryResult;
    let wire = r#"{"type":"article","id":"a","title":"T","input_message_content":{"rich_message":{"blocks":[{"type":"blockquote","blocks":[{"type":"paragraph","text":{"type":"bold","text":"one","text":"two"}}]}]}}}"#;
    assert!(serde_json::from_str::<InlineQueryResult>(wire).is_err());
}

#[test]
fn tagged_inline_rich_details_and_quotes_preserve_optional_fields_across_formats() {
    use teloxide_core::types::InlineQueryResult;
    let pullquote = r#"{"type":"pullquote","text":{"type":"italic","text":"Quote"},"credit":["First ","Last"]}"#;
    let expandable =
        format!(r#"{{"blocks":[{pullquote}],"credit":null,"type":"expandable_blockquote"}}"#);
    for optional in ["", r#","is_open":null"#, r#","is_open":false"#, r#","is_open":true"#] {
        let wire = format!(
            r#"{{"rich_message":{{"blocks":[{{"summary":{{"type":"bold","text":"Details"}},"blocks":[{expandable}],"type":"details"{optional}}}]}}}}"#
        );
        let direct = serde_json::from_str::<InputMessageContent>(&wire).unwrap();
        for outer in [
            format!(r#"{{"type":"article","id":"a","input_message_content":{wire},"title":"T"}}"#),
            format!(r#"{{"id":"a","input_message_content":{wire},"title":"T","type":"article"}}"#),
        ] {
            let result: InlineQueryResult = serde_json::from_str(&outer).unwrap();
            let InlineQueryResult::Article(article) = &result else { panic!("expected article") };
            assert_eq!(article.input_message_content, direct);
            let ron = ron::to_string(&result).unwrap();
            assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), result);
            let mut cb = Vec::new();
            ciborium::into_writer(&result, &mut cb).unwrap();
            assert_eq!(
                ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(),
                result
            );
        }
    }
}

#[test]
fn tagged_inline_rich_gallery_preserves_supported_children_and_caption() {
    use teloxide_core::types::InlineQueryResult;
    let plain = r#"{"type":"paragraph","text":"First"}"#;
    let styled = r#"{"text":{"type":"italic","text":"Second"},"type":"paragraph"}"#;
    for kind in ["collage", "slideshow"] {
        for caption in [
            "",
            r#","caption":null"#,
            r#","caption":{"text":["Gallery ",{"type":"bold","text":"caption"}],"credit":{"type":"italic","text":"Credit"}}"#,
        ] {
            let wire = format!(
                r#"{{"rich_message":{{"blocks":[{{"blocks":[{plain},{styled}],"type":"{kind}"{caption}}}]}}}}"#
            );
            let direct = serde_json::from_str::<InputMessageContent>(&wire).unwrap();
            for outer in [
                format!(
                    r#"{{"type":"article","id":"a","input_message_content":{wire},"title":"T"}}"#
                ),
                format!(
                    r#"{{"id":"a","input_message_content":{wire},"title":"T","type":"article"}}"#
                ),
            ] {
                let result = serde_json::from_str::<InlineQueryResult>(&outer).unwrap();
                let InlineQueryResult::Article(article) = &result else {
                    panic!("expected article")
                };
                assert_eq!(article.input_message_content, direct);
                let ron = ron::to_string(&result).unwrap();
                assert_eq!(ron::from_str::<InlineQueryResult>(&ron).unwrap(), result);
                let mut cb = Vec::new();
                ciborium::into_writer(&result, &mut cb).unwrap();
                assert_eq!(
                    ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(),
                    result
                );
            }
        }
    }
}

#[test]
fn tagged_inline_rich_list_and_table_keep_typed_values_across_formats() {
    use teloxide_core::types::InlineQueryResult;
    let wire = r#"{"rich_message":{"blocks":[{"items":[{"blocks":[{"type":"paragraph","text":"Item"}],"has_checkbox":true,"is_checked":false,"value":-2,"type":"square"},{"blocks":[{"type":"table","cells":[[{"text":{"type":"bold","text":"Header"},"is_header":true,"colspan":2,"align":"left","valign":"top"},{"text":null,"rowspan":1,"align":"right","valign":"bottom"}]],"is_bordered":true,"is_striped":false,"caption":["A ","table"]}]}],"type":"list"}]}}"#;
    let direct = serde_json::from_str::<InputMessageContent>(wire).unwrap();
    let outer =
        format!(r#"{{"id":"a","input_message_content":{wire},"title":"T","type":"article"}}"#);
    let result = serde_json::from_str::<InlineQueryResult>(&outer).unwrap();
    let InlineQueryResult::Article(article) = &result else { panic!("expected article") };
    assert_eq!(article.input_message_content, direct);
    assert_eq!(
        serde_json::from_str::<InlineQueryResult>(&serde_json::to_string(&result).unwrap())
            .unwrap(),
        result
    );
    assert_eq!(
        ron::from_str::<InlineQueryResult>(&ron::to_string(&result).unwrap()).unwrap(),
        result
    );
    let mut cb = Vec::new();
    ciborium::into_writer(&result, &mut cb).unwrap();
    assert_eq!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(), result);
    for invalid in [
        outer.replace(r#""value":-2"#, r#""value":-2.5"#),
        outer.replace(r#""colspan":2"#, r#""colspan":-1"#),
        outer.replace(r#""colspan":2"#, r#""colspan":2,"colspan":3"#),
    ] {
        assert!(serde_json::from_str::<InlineQueryResult>(&invalid).is_err());
    }
}

#[test]
fn tagged_inline_rich_preserves_string_only_text_forms_across_formats() {
    use serde_json::json;
    use teloxide_core::types::InlineQueryResult;
    let mut text = vec![
        json!({"type": "custom_emoji", "custom_emoji_id": "42", "alternative_text": "🌻"}),
        json!({"type": "mathematical_expression", "expression": "x^2"}),
        json!({"type": "anchor", "name": "start"}),
    ];
    for kind in ["subscript", "superscript", "marked", "code"] {
        text.push(json!({"type": kind, "text": ["a", {"type": "italic", "text": "b"}]}));
    }
    for (kind, field, value) in [
        ("url", "url", "https://example.com/"),
        ("email_address", "email_address", "test@example.com"),
        ("phone_number", "phone_number", "+123456789"),
        ("bank_card_number", "bank_card_number", "example"),
        ("ton_address", "address", "example"),
        ("mention", "username", "example"),
        ("hashtag", "hashtag", "example"),
        ("cashtag", "cashtag", "EXAMPLE"),
        ("bot_command", "bot_command", "start"),
        ("anchor_link", "anchor_name", "start"),
        ("reference", "name", "ref"),
        ("reference_link", "reference_name", "ref"),
    ] {
        text.push(
            json!({"type": kind, "text": {"type": "marked", "text": "example"}, (field): value}),
        );
    }
    let wire = json!({"rich_message":{"blocks":[{"type":"paragraph","text":text}]}});
    let direct = serde_json::from_str::<InputMessageContent>(&wire.to_string()).unwrap();
    let outer = json!({"type":"article","id":"a","input_message_content":wire,"title":"T"});
    let result = serde_json::from_str::<InlineQueryResult>(&outer.to_string()).unwrap();
    let InlineQueryResult::Article(article) = &result else { panic!("expected article") };
    assert_eq!(article.input_message_content, direct);
    assert_eq!(serde_json::to_value(&result).unwrap(), outer);
    assert_eq!(
        ron::from_str::<InlineQueryResult>(&ron::to_string(&result).unwrap()).unwrap(),
        result
    );
    let mut cb = Vec::new();
    ciborium::into_writer(&result, &mut cb).unwrap();
    assert_eq!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(), result);

    let invalid = outer.to_string().replace(r#""custom_emoji_id":"42""#, r#""custom_emoji_id":42"#);
    assert!(serde_json::from_str::<InlineQueryResult>(&invalid).is_err());
}

#[test]
fn tagged_inline_rich_media_blocks_match_direct_wire_across_formats() {
    use serde_json::json;
    use teloxide_core::types::InlineQueryResult;
    for kind in ["animation", "audio", "document", "photo", "video", "voice_note"] {
        let media = if kind == "video" {
            json!({"media":"example-file", "width":320, "caption":"media caption"})
        } else {
            json!({"media":"example-file", "caption":"media caption"})
        };
        let wire = json!({"rich_message":{"blocks":[{"type":kind, (kind):media,
            "caption":{"text":{"type":"marked","text":"block caption"},"credit":["A","B"]}}]}});
        let direct = serde_json::from_str::<InputMessageContent>(&wire.to_string()).unwrap();
        let outer = json!({"type":"article","id":"a","input_message_content":wire,"title":"T"});
        let result = serde_json::from_str::<InlineQueryResult>(&outer.to_string()).unwrap();
        let InlineQueryResult::Article(article) = &result else { panic!("expected article") };
        assert_eq!(article.input_message_content, direct);
        assert_eq!(
            ron::from_str::<InlineQueryResult>(&ron::to_string(&result).unwrap()).unwrap(),
            result
        );
        let mut cb = Vec::new();
        ciborium::into_writer(&result, &mut cb).unwrap();
        assert_eq!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(), result);
        if kind == "video" {
            let malformed = outer.to_string().replace(r#""width":320"#, r#""width":320.5"#);
            assert!(serde_json::from_str::<InlineQueryResult>(&malformed).is_err());
        }
    }
}

#[test]
fn tagged_inline_rich_buttons_clock_and_user_keep_typed_fields() {
    use serde_json::json;
    use teloxide_core::types::InlineQueryResult;
    let wire = json!({"rich_message":{"blocks":[
        {"type":"buttons","align":"left","buttons":[
            {"text":[{"type":"date_time","text":"epoch","unix_time":-1,"date_time_format":"t"}],
             "callback_data":"open","style":"primary"},
            {"text":{"type":"text_mention","text":"Example","user":{
                "id":123,"is_bot":false,"first_name":"Example"
            }},"copy_text":{"text":"sample"}}
        ]},
        {"type":"paragraph","text":{"type":"button","button":{
            "text":{"type":"bold","text":"Details"},"url":"https://example.com/"
        }}}
    ]}});
    let direct = serde_json::from_str::<InputMessageContent>(&wire.to_string()).unwrap();
    let outer = json!({"type":"article","id":"a","input_message_content":wire,"title":"T"});
    let result = serde_json::from_str::<InlineQueryResult>(&outer.to_string()).unwrap();
    let InlineQueryResult::Article(article) = &result else { panic!("expected article") };
    assert_eq!(article.input_message_content, direct);
    assert_eq!(
        ron::from_str::<InlineQueryResult>(&ron::to_string(&result).unwrap()).unwrap(),
        result
    );
    let mut cb = Vec::new();
    ciborium::into_writer(&result, &mut cb).unwrap();
    assert_eq!(ciborium::from_reader::<InlineQueryResult, _>(cb.as_slice()).unwrap(), result);

    let json = outer.to_string();
    for invalid in [
        json.replace(r#""unix_time":-1"#, r#""unix_time":-1.5"#),
        json.replace(r#""id":123"#, r#""id":-123"#),
        json.replace(r#""type":"bold""#, r#""type":"future_text""#),
    ] {
        assert!(serde_json::from_str::<InlineQueryResult>(&invalid).is_err());
    }
}
