use teloxide_core::types::{InlineQueryResult, InputMessageContent};

#[test]
fn text_content_round_trips_in_ron_struct_syntax() {
    for wire in [
        r#"(message_text:"x")"#,
        r#"(message_text:"x",link_preview_options:Some((is_disabled:true)))"#,
    ] {
        let content: InputMessageContent = ron::from_str(wire).unwrap();
        let serialized = ron::to_string(&content).unwrap();
        assert_eq!(ron::from_str::<InputMessageContent>(&serialized).unwrap(), content);
    }
}

#[test]
fn nested_ron_struct_decodes_in_both_type_orders() {
    let first =
        r#"{"type":"article","id":"id","title":"t","input_message_content":(message_text:"x")}"#;
    let last =
        r#"{"id":"id","title":"t","input_message_content":(message_text:"x"),"type":"article"}"#;

    let first: InlineQueryResult = ron::from_str(first).unwrap();
    let last: InlineQueryResult = ron::from_str(last).unwrap();
    let InlineQueryResult::Article(article) = &first else {
        panic!("expected article");
    };
    assert!(matches!(
        &article.input_message_content,
        InputMessageContent::Text(text) if text.message_text == "x"
    ));
    assert_eq!(last, first);
}

#[test]
fn repeated_ordinary_input_message_content_fields_are_rejected() {
    let json = r#"{"message_text":"first","message_text":"second"}"#;
    let ron = r#"(message_text:"first",message_text:"second")"#;
    let json_error = serde_json::from_str::<InputMessageContent>(json).unwrap_err();
    let ron_error = ron::from_str::<InputMessageContent>(ron).unwrap_err();
    for error in [json_error.to_string(), ron_error.to_string()] {
        assert!(error.contains("duplicate field `message_text`"), "{error}");
    }
}

#[test]
fn standalone_venue_preserves_all_place_metadata() {
    use serde_json::json;
    use teloxide_core::types::InputMessageContentVenue;

    let expected = InputMessageContent::Venue(InputMessageContentVenue {
        foursquare_id: Some("venue-1".into()),
        foursquare_type: Some("food/icecream".into()),
        google_place_id: Some("place-2".into()),
        google_place_type: Some("ice_cream_shop".into()),
        ..InputMessageContentVenue::new(1.25, -2.5, "T", "A")
    });
    let wire = json!({
        "latitude": 1.25, "longitude": -2.5, "title": "T", "address": "A",
        "foursquare_id": "venue-1", "foursquare_type": "food/icecream",
        "google_place_id": "place-2", "google_place_type": "ice_cream_shop"
    });
    assert_eq!(serde_json::to_value(&expected).unwrap(), wire);
    assert_eq!(serde_json::from_value::<InputMessageContent>(wire).unwrap(), expected);
    let ron = ron::to_string(&expected).unwrap();
    assert_eq!(ron::from_str::<InputMessageContent>(&ron).unwrap(), expected);
}

#[test]
fn nested_venue_preserves_place_metadata_with_either_tag_order_in_json_and_ron() {
    use serde_json::json;
    use teloxide_core::types::{InlineQueryResultArticle, InputMessageContentVenue};

    let content = InputMessageContent::Venue(InputMessageContentVenue {
        foursquare_id: Some("venue-1".into()),
        foursquare_type: Some("food/icecream".into()),
        google_place_id: Some("place-2".into()),
        google_place_type: Some("ice_cream_shop".into()),
        ..InputMessageContentVenue::new(1.25, -2.5, "T", "A")
    });
    let wire_json = json!({
        "latitude": 1.25, "longitude": -2.5, "title": "T", "address": "A",
        "foursquare_id": "venue-1", "foursquare_type": "food/icecream",
        "google_place_id": "place-2", "google_place_type": "ice_cream_shop"
    });
    let wire_ron = ron::to_string(&content).unwrap();
    let expected =
        InlineQueryResult::Article(InlineQueryResultArticle::new("id", "title", content));

    for type_first in [true, false] {
        let fixture = |venue: &dyn std::fmt::Display| {
            let fields = format!(r#""id":"id","title":"title","input_message_content":{venue}"#);
            if type_first {
                format!(r#"{{"type":"article",{fields}}}"#)
            } else {
                format!(r#"{{{fields},"type":"article"}}"#)
            }
        };
        assert_eq!(
            serde_json::from_str::<InlineQueryResult>(&fixture(&wire_json)).unwrap(),
            expected
        );
        assert_eq!(ron::from_str::<InlineQueryResult>(&fixture(&wire_ron)).unwrap(), expected);
    }
}

#[test]
fn nested_location_preserves_fractional_optional_fields_with_either_tag_order() {
    use teloxide_core::types::InlineQueryResultArticle;

    let json = r#"{"latitude":-1.25,"longitude":2.5,"horizontal_accuracy":3.125,"heading":4,"proximity_alert_radius":5}"#;
    let ron = r#"(latitude:-1.25,longitude:2.5,horizontal_accuracy:Some(3.125),heading:Some(4),proximity_alert_radius:Some(5))"#;
    let location: InputMessageContent = serde_json::from_str(json).unwrap();
    let InputMessageContent::Location(coords) = &location else {
        panic!("expected Location without Venue markers");
    };
    assert_eq!(
        (coords.latitude, coords.longitude, coords.horizontal_accuracy),
        (-1.25, 2.5, Some(3.125))
    );
    assert_eq!(ron::from_str::<InputMessageContent>(ron).unwrap(), location);

    let expected =
        InlineQueryResult::Article(InlineQueryResultArticle::new("id", "title", location));
    for (content, from_ron) in [(json, false), (ron, true)] {
        let fields = format!(r#""id":"id","title":"title","input_message_content":{content}"#);
        for wire in [
            format!(r#"{{"type":"article",{fields}}}"#),
            format!(r#"{{{fields},"type":"article"}}"#),
        ] {
            let decoded: InlineQueryResult = if from_ron {
                ron::from_str(&wire).unwrap()
            } else {
                serde_json::from_str(&wire).unwrap()
            };
            assert_eq!(decoded, expected, "{wire}");
        }
    }
}
