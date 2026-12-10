//! Positive decode coverage for every `InputRichBlock` tag through the
//! public `InputMessageContent` decoder: independently constructed typed
//! values must round-trip through JSON and CBOR with structural equality,
//! in first/middle/last tag positions, plus HTML/Markdown source arms and
//! negative discriminator fixtures.

use teloxide_core::types::{
    InputFile, InputMediaAnimation, InputMediaAudio, InputMediaDocument, InputMediaPhoto,
    InputMediaVideo, InputMediaVoiceNote, InputMessageContent, InputRichBlock,
    InputRichBlockAnchor, InputRichBlockAnimation, InputRichBlockAudio,
    InputRichBlockBlockQuotation, InputRichBlockButtons, InputRichBlockCollage,
    InputRichBlockDetails, InputRichBlockDivider, InputRichBlockDocument,
    InputRichBlockExpandableBlockQuotation, InputRichBlockFooter, InputRichBlockList,
    InputRichBlockListItem, InputRichBlockMap, InputRichBlockMathematicalExpression,
    InputRichBlockParagraph, InputRichBlockPhoto, InputRichBlockPreformatted,
    InputRichBlockPullQuotation, InputRichBlockSectionHeading, InputRichBlockSlideshow,
    InputRichBlockTable, InputRichBlockThinking, InputRichBlockVideo, InputRichBlockVoiceNote,
    InputRichMessage, InputRichMessageContent, Location, RichBlockCaption, RichBlockTableCell,
    RichMessageButton, RichText,
};

fn text(value: &str) -> RichText {
    RichText::Text(value.to_owned())
}

fn remote(name: &str) -> InputFile {
    InputFile::file_id(name.to_owned().into())
}

fn caption() -> RichBlockCaption {
    RichBlockCaption { text: text("cap"), credit: Some(text("me")) }
}

fn paragraph(value: &str) -> InputRichBlock {
    InputRichBlock::Paragraph(InputRichBlockParagraph { text: text(value) })
}

/// One populated instance of every block variant, in declaration order.
fn all_blocks() -> Vec<InputRichBlock> {
    vec![
        paragraph("p"),
        InputRichBlock::Heading(InputRichBlockSectionHeading { text: text("h"), size: 2 }),
        InputRichBlock::Pre(InputRichBlockPreformatted {
            text: text("code"),
            language: Some("rust".to_owned()),
        }),
        InputRichBlock::Footer(InputRichBlockFooter { text: text("f") }),
        InputRichBlock::Divider(InputRichBlockDivider {}),
        InputRichBlock::MathematicalExpression(InputRichBlockMathematicalExpression {
            expression: "x^2".to_owned(),
        }),
        InputRichBlock::Anchor(InputRichBlockAnchor { name: "sec".to_owned() }),
        InputRichBlock::List(InputRichBlockList {
            items: vec![InputRichBlockListItem {
                blocks: vec![paragraph("item")],
                has_checkbox: Some(true),
                is_checked: Some(false),
                value: Some(3),
                type_field: None,
            }],
        }),
        InputRichBlock::Blockquote(InputRichBlockBlockQuotation {
            blocks: vec![paragraph("q")],
            credit: Some(text("cq")),
        }),
        InputRichBlock::ExpandableBlockquote(InputRichBlockExpandableBlockQuotation {
            blocks: vec![paragraph("eq")],
            credit: None,
        }),
        InputRichBlock::Pullquote(InputRichBlockPullQuotation {
            text: text("pq"),
            credit: Some(text("pc")),
        }),
        InputRichBlock::Collage(InputRichBlockCollage {
            blocks: vec![InputRichBlock::Photo(InputRichBlockPhoto {
                photo: InputMediaPhoto::new(remote("collage-photo")),
                caption: None,
            })],
            caption: Some(caption()),
        }),
        InputRichBlock::Slideshow(InputRichBlockSlideshow {
            blocks: vec![InputRichBlock::Photo(InputRichBlockPhoto {
                photo: InputMediaPhoto::new(remote("slideshow-photo")),
                caption: None,
            })],
            caption: None,
        }),
        InputRichBlock::Table(InputRichBlockTable {
            cells: vec![vec![RichBlockTableCell {
                text: Some(text("cell")),
                is_header: Some(true),
                colspan: Some(2),
                rowspan: None,
                align: "left".to_owned(),
                valign: "top".to_owned(),
            }]],
            is_bordered: Some(true),
            is_striped: None,
            is_compact: Some(false),
            caption: Some(text("table cap")),
        }),
        InputRichBlock::Buttons(InputRichBlockButtons {
            buttons: vec![RichMessageButton::url(text("Go"), "https://example.com")],
            align: Some("center".to_owned()),
        }),
        InputRichBlock::Document(InputRichBlockDocument {
            document: InputMediaDocument::new(remote("doc")),
            caption: Some(caption()),
        }),
        InputRichBlock::Details(InputRichBlockDetails {
            summary: text("sum"),
            blocks: vec![paragraph("body")],
            is_open: Some(true),
        }),
        InputRichBlock::Map(InputRichBlockMap {
            location: Location {
                longitude: 2.5,
                latitude: 1.25,
                horizontal_accuracy: Some(3.75),
                live_period: None,
                heading: None,
                proximity_alert_radius: None,
            },
            zoom: 10,
            width: 200,
            height: 120,
            caption: Some(caption()),
        }),
        InputRichBlock::Animation(InputRichBlockAnimation {
            animation: InputMediaAnimation::new(remote("anim")),
            caption: None,
        }),
        InputRichBlock::Audio(InputRichBlockAudio {
            audio: InputMediaAudio::new(remote("audio")),
            caption: Some(caption()),
        }),
        InputRichBlock::Photo(InputRichBlockPhoto {
            photo: InputMediaPhoto::new(remote("photo")),
            caption: Some(caption()),
        }),
        InputRichBlock::Video(InputRichBlockVideo {
            video: InputMediaVideo::new(remote("video")),
            caption: None,
        }),
        InputRichBlock::VoiceNote(InputRichBlockVoiceNote {
            voice_note: InputMediaVoiceNote::new(remote("voice")),
            caption: Some(caption()),
        }),
        // Draft-only block: decodes like any other tag through this path.
        InputRichBlock::Thinking(InputRichBlockThinking { text: text("thinking") }),
    ]
}

fn envelope(blocks: Vec<InputRichBlock>) -> InputMessageContent {
    InputMessageContent::Rich(InputRichMessageContent::new(InputRichMessage::blocks(blocks)))
}

#[test]
fn every_block_tag_round_trips_through_json_and_cbor() {
    let blocks = all_blocks();
    assert_eq!(blocks.len(), 24, "fixture must cover every declared variant");

    // Whole-tree round-trips (also exercises nested blocks in
    // blockquote/list/collage/slideshow/details).
    let whole = envelope(blocks.clone());
    let wire = serde_json::to_string(&whole).unwrap();
    assert_eq!(serde_json::from_str::<InputMessageContent>(&wire).unwrap(), whole);
    let bytes = serde_cbor::to_vec(&whole).unwrap();
    assert_eq!(serde_cbor::from_slice::<InputMessageContent>(&bytes).unwrap(), whole);

    // Each tag alone (first=only position) round-trips identically.
    for block in &blocks {
        let single = envelope(vec![block.clone()]);
        let wire = serde_json::to_string(&single).unwrap();
        assert_eq!(
            serde_json::from_str::<InputMessageContent>(&wire).unwrap(),
            single,
            "json: {wire}"
        );
        let bytes = serde_cbor::to_vec(&single).unwrap();
        assert_eq!(
            serde_cbor::from_slice::<InputMessageContent>(&bytes).unwrap(),
            single,
            "cbor: {wire}"
        );
    }
}

#[test]
fn block_tags_decode_in_first_middle_and_last_positions() {
    let heading =
        InputRichBlock::Heading(InputRichBlockSectionHeading { text: text("h"), size: 1 });
    let divider = InputRichBlock::Divider(InputRichBlockDivider {});
    for blocks in [
        vec![heading.clone()],
        vec![paragraph("a"), heading.clone()],
        vec![heading.clone(), paragraph("b")],
        vec![paragraph("a"), divider.clone(), paragraph("b")],
        vec![divider.clone(), paragraph("a"), heading.clone()],
        vec![paragraph("a"), heading.clone(), divider],
    ] {
        let expected = envelope(blocks);
        let wire = serde_json::to_string(&expected).unwrap();
        assert_eq!(serde_json::from_str::<InputMessageContent>(&wire).unwrap(), expected, "{wire}");
    }
}

#[test]
fn html_and_markdown_source_arms_decode_separately() {
    for message in [InputRichMessage::html("<p>hi</p>"), InputRichMessage::markdown("**hi**")] {
        let expected = InputMessageContent::Rich(InputRichMessageContent::new(message));
        let wire = serde_json::to_string(&expected).unwrap();
        assert_eq!(serde_json::from_str::<InputMessageContent>(&wire).unwrap(), expected, "{wire}");
        let bytes = serde_cbor::to_vec(&expected).unwrap();
        assert_eq!(serde_cbor::from_slice::<InputMessageContent>(&bytes).unwrap(), expected);
    }
}

#[test]
fn unknown_duplicate_and_conflicting_tags_are_rejected() {
    for wire in [
        // Unknown discriminator tag.
        r#"{"rich_message":{"blocks":[{"type":"no_such_block"}]}}"#,
        // Duplicate discriminator keys in one block object.
        r#"{"rich_message":{"blocks":[{"type":"divider","type":"divider"}]}}"#,
        // Conflicting shapes: rich blocks alongside a legacy text field.
        r#"{"rich_message":{"blocks":[{"type":"divider"}]},"message_text":"legacy"}"#,
    ] {
        assert!(serde_json::from_str::<InputMessageContent>(wire).is_err(), "must reject: {wire}");
    }
}
