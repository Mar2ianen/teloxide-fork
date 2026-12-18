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
fn passport_unspecified_types_convert_to_the_expected_tdapi_objects() {
    use teloxide_core::types::{
        PassportElementError, PassportElementErrorKind, PassportElementErrorUnspecified,
        PassportElementErrorUnspecifiedType as Type,
    };

    // Constructor IDs from the pinned generated TDAPI header, not from the Rust wire value.
    let cases = [
        (Type::PersonalDetails, -1_032_136_365),
        (Type::Passport, -436_360_376),
        (Type::DriverLicense, 1_827_298_379),
        (Type::IdentityCard, -502_356_132),
        (Type::InternalPassport, -793_781_959),
        (Type::Address, 496_327_874),
        (Type::UtilityBill, 627_084_906),
        (Type::BankStatement, 574_095_667),
        (Type::RentalAgreement, -2_060_583_280),
        (Type::PassportRegistration, -159_478_209),
        (Type::TemporaryRegistration, 1_092_498_527),
        (Type::PhoneNumber, -995_361_172),
        (Type::Email, -79_321_405),
    ];
    let mut batch = Batch::new(&["primitives"]);
    for (element_type, constructor_id) in cases {
        let message = "Synthetic field needs review";
        let hash = "aA=="; // one synthetic byte: 'h'
        let error = PassportElementError::new(
            message,
            PassportElementErrorKind::Unspecified(PassportElementErrorUnspecified::new(
                element_type,
                hash,
            )),
        );
        let json = serde_json::to_string(&error).unwrap();
        let actual = batch.request(&format!("tba-passport-unspecified\n{json}")).unwrap();
        assert_eq!(
            actual,
            format!("{constructor_id} {} {}", hex("h"), hex(message)),
            "{element_type:?}",
        );
    }
    batch.finish().unwrap();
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

#[test]
fn private_use_text_and_entities_survive_json_wire_roundtrip() {
    use teloxide_core::{
        payloads::SendMessage,
        types::{ChatId, Message},
    };

    let text = "Ж\u{e7a8}🦀\u{f1617}\u{100000}e\u{301}";
    let entities = vec![
        MessageEntity::bold(1, 1),
        MessageEntity::new(MessageEntityKind::Code, 4, 2),
        MessageEntity::italic(6, 2),
    ];
    // Include both raw UTF-8 and escaped UTF-16 surrogate pairs on the wire.
    // The expected offsets above are fixed independently of the SDK.
    let escaped = r#""\u0416\ue7a8\ud83e\udd80\udb85\ude17\udbc0\udc00e\u0301""#;
    let literal = serde_json::to_string(text).unwrap();
    let entity_json = r#"[{"type":"bold","offset":1,"length":1},{"type":"code","offset":4,"length":2},{"type":"italic","offset":6,"length":2}]"#;

    for wire_text in [literal.as_str(), escaped] {
        let wire = format!(
            r#"{{"message_id":1,"date":0,"chat":{{"id":1,"type":"private","first_name":"Fixture"}},"text":{wire_text},"entities":{entity_json}}}"#
        );
        let message: Message = serde_json::from_str(&wire).unwrap();
        assert_eq!(message.text(), Some(text));
        assert_eq!(message.entities(), Some(entities.as_slice()));
        let serialized = serde_json::to_string(&message).unwrap();
        let decoded: Message = serde_json::from_str(&serialized).unwrap();
        assert_eq!(decoded.text(), Some(text));
        assert_eq!(decoded.entities(), Some(entities.as_slice()));
    }

    let mut payload = SendMessage::new(text);
    payload.chat_id = Some(ChatId(1).into());
    payload.entities = Some(entities);
    let request: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&payload).unwrap()).unwrap();
    assert_eq!(request["text"], text);
    assert_eq!(
        request["entities"],
        serde_json::from_str::<serde_json::Value>(entity_json).unwrap()
    );
}


#[test]
fn signed_discounts_survive_official_invoice_and_shipping_price_conversion() {
    use serde_json::to_value;
    use teloxide_core::{
        payloads::{CreateInvoiceLink, SendInvoice},
        types::{ChatId, InputMessageContentInvoice, LabeledPrice, ShippingOption},
    };

    let mut batch = Batch::new(&["primitives"]);
    // These are normal fiat component shapes, never Stars invoices. Run only
    // the local official converters and generic TDLib total check, not a Bot
    // API server, provider request or currency-specific transaction.
    for (parts, total) in [
        (vec![("Product", 1500), ("Discount", -250)], 1250),
        (vec![("Product", 900), ("Tax", 50), ("Discount", -300)], 650),
        (
            vec![("Product", 800), ("Included", 0), ("Discount", -25)],
            775,
        ),
    ] {
        let prices: Vec<_> = parts
            .iter()
            .map(|&(label, amount)| LabeledPrice::new(label, 0).amount(amount))
            .collect();
        let mut expected = total.to_string();
        for (label, amount) in parts {
            write!(expected, " {} {amount}", hex(label)).unwrap();
        }

        let send = SendInvoice::new(
            ChatId(1),
            "Product",
            "Description",
            "receipt",
            "USD",
            prices.clone(),
        );
        let link =
            CreateInvoiceLink::new("Product", "Description", "receipt", "USD", prices.clone());
        let inline = InputMessageContentInvoice::new::<_, _, _, String, _, _>(
            "Product",
            "Description",
            "receipt",
            "USD",
            prices.clone(),
        );
        for (route, wire) in [
            ("sendInvoice", to_value(send).unwrap()),
            ("createInvoiceLink", to_value(link).unwrap()),
            ("inline invoice", to_value(inline).unwrap()),
        ] {
            let actual = batch
                .request(&format!("tba-invoice-prices\n{}", wire["prices"]))
                .unwrap();
            assert_eq!(actual, expected, "{route}");
        }

        let shipping = ShippingOption::new("fixture", "Delivery", prices);
        let wire = to_value(shipping).unwrap();
        let actual = batch
            .request(&format!("tba-shipping-prices\n{wire}"))
            .unwrap();
        assert_eq!(
            actual,
            format!("{} {} {expected}", hex("fixture"), hex("Delivery"))
        );
    }
    batch.finish().unwrap();
}
