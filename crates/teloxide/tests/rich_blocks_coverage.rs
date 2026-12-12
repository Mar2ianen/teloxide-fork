//! Positive decode coverage for every `InputRichBlock` tag through the
//! public `InputMessageContent` decoder: independently constructed typed
//! values must round-trip through JSON and CBOR with structural equality,
//! in first/middle/last tag positions, plus HTML/Markdown source arms and
//! negative discriminator fixtures.

use serde::{ser::SerializeMap, Serialize, Serializer};
use teloxide::types::{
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
    RichBlockCaption { text: text("cap"), credit: Some(Box::new(text("me"))) }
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
                text: Some(Box::new(text("cell"))),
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
            zoom: Some(10),
            width: Some(200),
            height: Some(120),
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
fn every_block_tag_round_trips() {
    let blocks = all_blocks();
    assert_eq!(blocks.len(), 24, "fixture must cover every declared variant");

    // Whole-tree round-trips (also exercises nested blocks in
    // blockquote/list/collage/slideshow/details).
    let whole = envelope(blocks.clone());
    let wire = serde_json::to_string(&whole).unwrap();
    assert_eq!(serde_json::from_str::<InputMessageContent>(&wire).unwrap(), whole);
    #[cfg(feature = "cbor-serializer")]
    {
        let bytes = serde_cbor::to_vec(&whole).unwrap();
        assert_eq!(serde_cbor::from_slice::<InputMessageContent>(&bytes).unwrap(), whole);
    }

    // Each tag alone (first=only position) round-trips identically.
    for block in &blocks {
        let single = envelope(vec![block.clone()]);
        let wire = serde_json::to_string(&single).unwrap();
        assert_eq!(
            serde_json::from_str::<InputMessageContent>(&wire).unwrap(),
            single,
            "json: {wire}"
        );
        #[cfg(feature = "cbor-serializer")]
        {
            let bytes = serde_cbor::to_vec(&single).unwrap();
            assert_eq!(
                serde_cbor::from_slice::<InputMessageContent>(&bytes).unwrap(),
                single,
                "cbor: {wire}"
            );
        }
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
        #[cfg(feature = "cbor-serializer")]
        {
            let bytes = serde_cbor::to_vec(&expected).unwrap();
            assert_eq!(serde_cbor::from_slice::<InputMessageContent>(&bytes).unwrap(), expected);
        }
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
        // A JSON decoder cannot resolve an outbound multipart attachment.
        r#"{"rich_message":{"blocks":[{"type":"document","document":{"media":"attach://local-upload"}}]}}"#,
    ] {
        assert!(serde_json::from_str::<InputMessageContent>(wire).is_err(), "must reject: {wire}");
    }
}

/// Exhaustive tag inventory: adding a variant without a fixture arm
/// fails compilation here, unlike a bare length assertion.
fn block_tag(block: &InputRichBlock) -> &'static str {
    match block {
        InputRichBlock::Paragraph(_) => "paragraph",
        InputRichBlock::Heading(_) => "heading",
        InputRichBlock::Pre(_) => "pre",
        InputRichBlock::Footer(_) => "footer",
        InputRichBlock::Divider(_) => "divider",
        InputRichBlock::MathematicalExpression(_) => "mathematical_expression",
        InputRichBlock::Anchor(_) => "anchor",
        InputRichBlock::List(_) => "list",
        InputRichBlock::Blockquote(_) => "blockquote",
        InputRichBlock::ExpandableBlockquote(_) => "expandable_blockquote",
        InputRichBlock::Pullquote(_) => "pullquote",
        InputRichBlock::Collage(_) => "collage",
        InputRichBlock::Slideshow(_) => "slideshow",
        InputRichBlock::Table(_) => "table",
        InputRichBlock::Buttons(_) => "buttons",
        InputRichBlock::Document(_) => "document",
        InputRichBlock::Details(_) => "details",
        InputRichBlock::Map(_) => "map",
        InputRichBlock::Animation(_) => "animation",
        InputRichBlock::Audio(_) => "audio",
        InputRichBlock::Photo(_) => "photo",
        InputRichBlock::Video(_) => "video",
        InputRichBlock::VoiceNote(_) => "voice_note",
        InputRichBlock::Thinking(_) => "thinking",
    }
}

const ALL_TAGS: [&str; 24] = [
    "paragraph",
    "heading",
    "pre",
    "footer",
    "divider",
    "mathematical_expression",
    "anchor",
    "list",
    "blockquote",
    "expandable_blockquote",
    "pullquote",
    "collage",
    "slideshow",
    "table",
    "buttons",
    "document",
    "details",
    "map",
    "animation",
    "audio",
    "photo",
    "video",
    "voice_note",
    "thinking",
];

// Use the serializers' map API to control the order of the actual wire entries
// without writing a JSON parser or a CBOR encoder.
struct OrderedFields<'a, V>(&'a [(&'a str, &'a V)]);

impl<V: Serialize> Serialize for OrderedFields<'_, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

#[derive(Serialize)]
struct WireEnvelope<T> {
    rich_message: WireBlocks<T>,
}

#[derive(Serialize)]
struct WireBlocks<T> {
    blocks: [T; 1],
}

fn with_ordered_block<'a, V>(fields: &'a [(&'a str, &'a V)]) -> WireEnvelope<OrderedFields<'a, V>> {
    WireEnvelope { rich_message: WireBlocks { blocks: [OrderedFields(fields)] } }
}

#[test]
fn every_tag_decodes_with_type_key_first_middle_and_last() {
    for block in all_blocks() {
        let expected = envelope(vec![block.clone()]);
        let value = serde_json::to_value(&expected).unwrap();
        let fields = value["rich_message"]["blocks"][0].as_object().unwrap();
        let tag = ("type", fields.get("type").unwrap());
        let ordinary: Vec<_> = fields
            .iter()
            .filter(|(key, _)| key.as_str() != "type")
            .map(|(key, value)| (key.as_str(), value))
            .collect();
        let mut positions = vec![0, ordinary.len() / 2, ordinary.len()];
        positions.dedup();
        for pos in positions {
            let mut fields = ordinary.clone();
            fields.insert(pos, tag);
            let wire = serde_json::to_string(&with_ordered_block(&fields)).unwrap();
            let decoded: InputMessageContent = serde_json::from_str(&wire)
                .unwrap_or_else(|e| panic!("tag {} pos {pos}: {e}: {wire}", block_tag(&block)));
            assert_eq!(decoded, expected, "tag {} pos {pos}", block_tag(&block));

            #[cfg(feature = "cbor-serializer")]
            {
                let values: Vec<_> = fields.iter().map(|(_, v)| json_to_cbor_plain(v)).collect();
                let cbor_fields: Vec<_> =
                    fields.iter().zip(&values).map(|((key, _), v)| (*key, v)).collect();
                let bytes = serde_cbor::to_vec(&with_ordered_block(&cbor_fields)).unwrap();
                assert_eq!(
                    serde_cbor::from_slice::<InputMessageContent>(&bytes).unwrap(),
                    expected,
                    "CBOR tag {} pos {pos}",
                    block_tag(&block)
                );
            }
        }
    }
}

#[test]
fn every_tag_decodes_from_independent_raw_wire_fixtures() {
    // Hand-written wire objects (key order deliberately varied: type
    // last for most, first/middle for a few), paired by index with the
    // independently constructed typed values in `all_blocks()`.
    let raw: [&str; 24] = [
        r#"{"text":"p","type":"paragraph"}"#,
        r#"{"size":2,"type":"heading","text":"h"}"#,
        r#"{"type":"pre","language":"rust","text":"code"}"#,
        r#"{"text":"f","type":"footer"}"#,
        r#"{"type":"divider"}"#,
        r#"{"expression":"x^2","type":"mathematical_expression"}"#,
        r#"{"name":"sec","type":"anchor"}"#,
        r#"{"items":[{"value":3,"blocks":[{"text":"item","type":"paragraph"}],"is_checked":false,"has_checkbox":true}],"type":"list"}"#,
        r#"{"credit":"cq","blocks":[{"type":"paragraph","text":"q"}],"type":"blockquote"}"#,
        r#"{"blocks":[{"text":"eq","type":"paragraph"}],"type":"expandable_blockquote"}"#,
        r#"{"credit":"pc","type":"pullquote","text":"pq"}"#,
        r#"{"caption":{"credit":"me","text":"cap"},"blocks":[{"caption":null,"photo":{"media":"collage-photo"},"type":"photo"}],"type":"collage"}"#,
        r#"{"type":"slideshow","caption":null,"blocks":[{"type":"photo","photo":{"media":"slideshow-photo"},"caption":null}]}"#,
        r#"{"caption":"table cap","is_compact":false,"is_striped":null,"is_bordered":true,"cells":[[{"valign":"top","align":"left","rowspan":null,"colspan":2,"is_header":true,"text":"cell"}]],"type":"table"}"#,
        r#"{"align":"center","buttons":[{"url":"https://example.com","text":"Go"}],"type":"buttons"}"#,
        r#"{"caption":{"text":"cap","credit":"me"},"document":{"media":"doc"},"type":"document"}"#,
        r#"{"is_open":true,"blocks":[{"type":"paragraph","text":"body"}],"summary":"sum","type":"details"}"#,
        r#"{"caption":{"text":"cap","credit":"me"},"height":120,"width":200,"zoom":10,"location":{"latitude":1.25,"longitude":2.5,"horizontal_accuracy":3.75},"type":"map"}"#,
        r#"{"caption":null,"animation":{"media":"anim"},"type":"animation"}"#,
        r#"{"audio":{"media":"audio"},"caption":{"credit":"me","text":"cap"},"type":"audio"}"#,
        r#"{"photo":{"media":"photo"},"type":"photo","caption":{"text":"cap","credit":"me"}}"#,
        r#"{"video":{"media":"video"},"caption":null,"type":"video"}"#,
        r#"{"voice_note":{"media":"voice"},"type":"voice_note","caption":{"credit":"me","text":"cap"}}"#,
        r#"{"text":"thinking","type":"thinking"}"#,
    ];
    let blocks = all_blocks();
    assert_eq!(blocks.len(), ALL_TAGS.len());
    for ((object, block), tag) in raw.iter().zip(&blocks).zip(ALL_TAGS) {
        assert_eq!(block_tag(block), tag);
        let wire = format!(r#"{{"rich_message":{{"blocks":[{object}]}}}}"#);
        let decoded: InputMessageContent =
            serde_json::from_str(&wire).unwrap_or_else(|e| panic!("{tag}: {e}: {wire}"));
        assert_eq!(decoded, envelope(vec![block.clone()]), "{tag}");
    }
}

#[cfg(feature = "cbor-serializer")]
fn json_to_cbor_plain(value: &serde_json::Value) -> serde_cbor::Value {
    match value {
        serde_json::Value::Object(map) => serde_cbor::Value::Map(
            map.iter()
                .map(|(k, v)| (serde_cbor::Value::Text(k.clone()), json_to_cbor_plain(v)))
                .collect(),
        ),
        serde_json::Value::Array(items) => {
            serde_cbor::Value::Array(items.iter().map(json_to_cbor_plain).collect())
        }
        serde_json::Value::String(s) => serde_cbor::Value::Text(s.clone()),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                serde_cbor::Value::Integer(i.into())
            } else if let Some(u) = n.as_u64() {
                serde_cbor::Value::Integer(u.into())
            } else {
                serde_cbor::Value::Float(n.as_f64().unwrap())
            }
        }
        serde_json::Value::Bool(b) => serde_cbor::Value::Bool(*b),
        serde_json::Value::Null => serde_cbor::Value::Null,
    }
}

#[test]
fn preformatted_optional_language_accepts_omission_and_preserves_a_value() {
    for (wire, language) in [
        (r#"{"text":"code","type":"pre"}"#, None),
        (r#"{"text":"code","language":"rust","type":"pre"}"#, Some("rust")),
    ] {
        let wire = format!(r#"{{"rich_message":{{"blocks":[{wire}]}}}}"#);
        let expected = envelope(vec![InputRichBlock::Pre(InputRichBlockPreformatted {
            text: text("code"),
            language: language.map(str::to_owned),
        })]);
        assert_eq!(serde_json::from_str::<InputMessageContent>(&wire).unwrap(), expected);
    }
}

#[test]
fn nested_block_type_key_last_decodes() {
    // Independent literal fixture: the nested paragraph carries its
    // discriminator after its payload field.
    let wire = r#"{"rich_message":{"blocks":[{"type":"blockquote","blocks":[{"text":"q","type":"paragraph"}],"credit":"cq"}]}}"#;
    let decoded: InputMessageContent = serde_json::from_str(wire).unwrap();
    let expected = envelope(vec![InputRichBlock::Blockquote(InputRichBlockBlockQuotation {
        blocks: vec![paragraph("q")],
        credit: Some(text("cq")),
    })]);
    assert_eq!(decoded, expected);
}
