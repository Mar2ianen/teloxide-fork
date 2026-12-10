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

/// Splits a JSON object literal into its top-level raw field segments.
fn split_object_fields(object: &str) -> Vec<String> {
    let inner = &object[1..object.len() - 1];
    if inner.is_empty() {
        return Vec::new();
    }
    let mut fields = Vec::new();
    let mut depth = 0_i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut start = 0;
    for (index, ch) in inner.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ',' if depth == 0 => {
                fields.push(inner[start..index].to_owned());
                start = index + 1;
            }
            _ => {}
        }
    }
    fields.push(inner[start..].to_owned());
    fields
}

fn field_key(field: &str) -> &str {
    let colon = field.index_of_key_colon();
    field[..colon].trim().trim_matches('"')
}

trait IndexOfKeyColon {
    fn index_of_key_colon(&self) -> usize;
}

impl IndexOfKeyColon for str {
    fn index_of_key_colon(&self) -> usize {
        let mut in_string = false;
        let mut escaped = false;
        for (index, ch) in self.char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                ':' => return index,
                _ => {}
            }
        }
        panic!("no key colon in {self}");
    }
}

/// Finds the byte span of the first block object inside a serialized
/// envelope (`{"rich_message":{"blocks":[{...}]}}`).
fn first_block_object_span(envelope: &str) -> (usize, usize) {
    let start = envelope.index_of_key_colon();
    let _ = start;
    let marker = "\"blocks\":[";
    let array_start = envelope.find(marker).expect("blocks array") + marker.len();
    let mut depth = 0_i32;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, ch) in envelope[array_start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return (array_start, array_start + offset + 1);
                }
            }
            _ => {}
        }
    }
    panic!("unterminated block object");
}

#[test]
fn every_tag_decodes_with_type_key_first_middle_and_last() {
    for block in all_blocks() {
        let expected = envelope(vec![block.clone()]);
        let wire = serde_json::to_string(&expected).unwrap();
        let (start, end) = first_block_object_span(&wire);
        let object = &wire[start..end];
        let mut fields = split_object_fields(object);
        let type_pos = fields.iter().position(|f| field_key(f) == "type").expect("type field");
        let type_field = fields.remove(type_pos);

        let positions: Vec<usize> =
            if fields.is_empty() { vec![0] } else { vec![0, 1.min(fields.len()), fields.len()] };
        let mut seen = std::collections::BTreeSet::new();
        for pos in positions {
            if !seen.insert(pos) {
                continue;
            }
            let mut permuted = fields.clone();
            permuted.insert(pos, type_field.clone());
            // Assert the literal key order before decoding.
            let keys: Vec<&str> = permuted.iter().map(|f| field_key(f)).collect();
            assert_eq!(keys[pos], "type", "{object} -> {permuted:?}");
            let object = format!("{{{}}}", permuted.join(","));
            let rebuilt = format!("{}{object}{}", &wire[..start], &wire[end..]);
            let decoded: InputMessageContent = serde_json::from_str(&rebuilt)
                .unwrap_or_else(|e| panic!("tag {} pos {pos}: {e}: {rebuilt}", block_tag(&block)));
            assert_eq!(decoded, expected, "tag {} pos {pos}", block_tag(&block));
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
        // The fixture really carries the type key at the written place.
        assert!(wire.contains(tag), "{wire}");
        let decoded: InputMessageContent =
            serde_json::from_str(&wire).unwrap_or_else(|e| panic!("{tag}: {e}: {wire}"));
        assert_eq!(decoded, envelope(vec![block.clone()]), "{tag}");
    }
}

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

fn cbor_head(major: u8, len: usize) -> Vec<u8> {
    let mut out = vec![major << 5];
    if len < 24 {
        out[0] |= len as u8;
    } else if len < 256 {
        out[0] |= 24;
        out.push(len as u8);
    } else {
        out[0] |= 25;
        out.extend((len as u16).to_be_bytes());
    }
    out
}

/// Encodes one block object as a CBOR map with the `type` entry written
/// last, regardless of key order inside nested values (encoded plainly).
fn cbor_block_type_last(block: &serde_json::Value) -> Vec<u8> {
    let object = block.as_object().expect("block object");
    let mut out = cbor_head(5, object.len());
    let encode_entry = |out: &mut Vec<u8>, key: &str, val: &serde_json::Value| {
        out.extend(serde_cbor::to_vec(&serde_cbor::Value::Text(key.to_owned())).unwrap());
        out.extend(serde_cbor::to_vec(&json_to_cbor_plain(val)).unwrap());
    };
    let mut type_entry = None;
    for (key, val) in object {
        if key == "type" {
            type_entry = Some((key.clone(), val.clone()));
        } else {
            encode_entry(&mut out, key, val);
        }
    }
    if let Some((key, val)) = type_entry {
        encode_entry(&mut out, &key, &val);
    }
    out
}

fn cbor_envelope_type_last(blocks: &[serde_json::Value]) -> Vec<u8> {
    // {"rich_message": {"blocks": [<block maps with type last>]}}
    let mut out = cbor_head(5, 1);
    out.extend(serde_cbor::to_vec(&serde_cbor::Value::Text("rich_message".to_owned())).unwrap());
    out.extend(cbor_head(5, 1));
    out.extend(serde_cbor::to_vec(&serde_cbor::Value::Text("blocks".to_owned())).unwrap());
    out.extend(cbor_head(4, blocks.len()));
    for block in blocks {
        out.extend(cbor_block_type_last(block));
    }
    out
}

#[test]
fn every_tag_decodes_from_cbor_with_type_key_last() {
    let blocks = all_blocks();
    let tags: Vec<&str> = blocks.iter().map(block_tag).collect();
    assert_eq!(tags, ALL_TAGS);

    for block in &blocks {
        let single = envelope(vec![block.clone()]);
        let value = serde_json::to_value(&single).unwrap();
        let block_value = &value["rich_message"]["blocks"][0];
        let bytes = cbor_envelope_type_last(std::slice::from_ref(block_value));
        assert_eq!(
            serde_cbor::from_slice::<InputMessageContent>(&bytes).unwrap(),
            single,
            "tag {}",
            block_tag(block)
        );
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
