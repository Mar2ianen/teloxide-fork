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
