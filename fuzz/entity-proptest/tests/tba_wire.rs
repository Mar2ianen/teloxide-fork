#![cfg(feature = "tba-oracle")]

pub mod support;

use proptest::{prelude::*, test_runner::{RngSeed, TestRunner}};
use std::{cell::RefCell, fmt::Write};
use teloxide_core::types::{BotCommand, CustomEmojiId, MessageEntity, MessageEntityKind};

use support::{Batch, OracleError};

fn hex(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

#[test]
fn registered_commands_preserve_wire_fields() {
    let batch = RefCell::new(Batch::new(&["primitives"]));
    let mut runner = TestRunner::new(ProptestConfig {
        cases: 256,
        rng_seed: RngSeed::Fixed(178),
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let result = runner.run(&("[a-z0-9_]{1,32}", "[a-zА-Я😀 ]{1,32}", prop::option::of(any::<bool>())),
        |(name, description, ephemeral)| {
            let mut command = BotCommand::new(name, description);
            command.is_ephemeral = ephemeral;
            let json = serde_json::to_string(&command).unwrap();
            let actual = batch.borrow_mut().request(&format!("tba-command\n{json}")).unwrap();
            let expected = format!("{} {} {}", hex(&command.command), hex(&command.description),
                u8::from(ephemeral.unwrap_or(false)));
            prop_assert_eq!(actual, expected);
            Ok(())
        });
    batch.into_inner().finish().unwrap();
    result.unwrap();
}

#[test]
fn explicit_entities_wire_conversion() {
    let mut batch = Batch::new(&["primitives"]);
    let cases = [
        (MessageEntity::bold(3, 2), "bold 3 2".to_owned()),
        (MessageEntity::italic(3, 2), "italic 3 2".to_owned()),
        (MessageEntity::pre(Some("rust".into()), 3, 2), format!("pre 3 2 {}", hex("rust"))),
        (MessageEntity::text_link("https://example.com/".parse().unwrap(), 3, 2),
            format!("text_link 3 2 {}", hex("https://example.com/"))),
        (MessageEntity::custom_emoji(CustomEmojiId("5368324170671202286".into()), 3, 2),
            "custom_emoji 3 2 5368324170671202286".to_owned()),
        (MessageEntity::new(MessageEntityKind::DateTime {
            unix_time: Some(1647531900), date_time_format: Some("Dt".into()),
        }, 3, 2), "date_time 3 2 1647531900 18".to_owned()),
        (MessageEntity::new(MessageEntityKind::Url, 3, 2), "ignored".to_owned()),
    ];
    for (entity, expected) in cases {
        let input = serde_json::to_string(&entity).unwrap();
        assert_eq!(batch.request(&format!("tba-entity\n{input}")).unwrap(), expected);
    }
    for input in [
        r#"{"type":"bold","offset":3}"#,
        r#"{"type":"custom_emoji","offset":3,"length":2}"#,
        r#"{"type":"date_time","offset":3,"length":2,"unix_time":1,"date_time_format":"x"}"#,
    ] {
        assert!(matches!(batch.request(&format!("tba-entity\n{input}")), Err(OracleError::Rejected(_))),
            "{input}");
    }
    batch.finish().unwrap();
}
