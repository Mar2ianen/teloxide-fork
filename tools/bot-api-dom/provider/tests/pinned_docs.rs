use std::{collections::BTreeSet, fs};
use tba_parser::{get, MethodArgs, ObjectData, Type};

#[test]
#[ignore = "requires externally provisioned TBA_DOCS_HTML"]
fn pinned_docs_are_consumable_without_serialization() {
    let source = fs::read_to_string(std::env::var("TBA_DOCS_HTML").unwrap()).unwrap();
    let schema = get(&source).unwrap();
    assert_eq!(schema.version.to_string(), "10.5.0");
    assert_eq!(schema.methods.len(), 194);
    assert_eq!(schema.objects.len(), 426);
    assert_eq!(
        schema
            .methods
            .iter()
            .map(|m| &m.name)
            .collect::<BTreeSet<_>>()
            .len(),
        schema.methods.len(),
    );
    let get_me = schema.methods.iter().find(|m| m.name == "getMe").unwrap();
    assert!(matches!(get_me.args, MethodArgs::No));
    assert_eq!(get_me.return_type, Type::Object("BotFullInfo".to_owned()));
    let bot_full_info = schema
        .objects
        .iter()
        .find(|o| o.name == "BotFullInfo")
        .unwrap();
    let ObjectData::Fields(fields) = &bot_full_info.data else {
        panic!("BotFullInfo has no fields")
    };
    let is_bot = fields.iter().find(|f| f.name == "is_bot").unwrap();
    assert!(is_bot.required);
    use tba_parser::semantics::{literal, Literal};
    assert_eq!(literal("BotFullInfo", is_bot), Some(Literal::Bool(true)));
    // A bool const is a type-level fact, independent of the owning
    // object (mirroring the string-const arm): the same field shape
    // under another owner still carries the literal.
    assert_eq!(literal("User", is_bot), Some(Literal::Bool(true)));
    // But a prose default is not a literal: default-only bool -> None.
    let mut default_only = is_bot.clone();
    default_only.kind = Type::Bool { const_value: None, default: Some(true) };
    default_only.description = "Defaults to True".to_owned();
    assert_eq!(literal("BotFullInfo", &default_only), None);
    let inaccessible = schema
        .objects
        .iter()
        .find(|o| o.name == "InaccessibleMessage")
        .unwrap();
    let ObjectData::Fields(fields) = &inaccessible.data else {
        panic!("no fields")
    };
    let date = fields.iter().find(|f| f.name == "date").unwrap();
    assert_eq!(
        literal("InaccessibleMessage", date),
        Some(Literal::Integer(0))
    );
    let multipart = schema
        .methods
        .iter()
        .filter(|m| matches!(m.args, MethodArgs::WithMultipart(_)))
        .count();
    assert_eq!(multipart, 31);
}

#[test]
#[ignore = "requires externally provisioned TBA_DOCS_HTML"]
fn enrichment_uses_existing_parser_fields() {
    use tba_parser::semantics::{field_rules, Condition, FieldRule};
    let source = fs::read_to_string(std::env::var("TBA_DOCS_HTML").unwrap()).unwrap();
    let schema = get(&source).unwrap();
    let direct = schema
        .methods
        .iter()
        .find(|m| m.name == "sendMessage")
        .unwrap();
    let (MethodArgs::Yes(args) | MethodArgs::WithMultipart(args)) = &direct.args else {
        panic!("sendMessage has no arguments")
    };
    let direct_topic = args
        .iter()
        .find(|a| a.name == "direct_messages_topic_id")
        .unwrap();
    assert!(!direct_topic.required);
    assert!(
        field_rules(&direct_topic.kind, &direct_topic.description).contains(
            &FieldRule::RequiredWhen(Condition::DestinationIsDirectMessagesChat)
        )
    );
    let input_media = schema
        .objects
        .iter()
        .find(|o| o.name == "InputMediaDocument")
        .unwrap();
    let ObjectData::Fields(fields) = &input_media.data else {
        panic!("no fields")
    };
    let media = fields.iter().find(|f| f.name == "media").unwrap();
    assert!(field_rules(&media.kind, &media.description).contains(&FieldRule::MultipartReference));
    assert!(
        !field_rules(&media.kind, "A string identifier").contains(&FieldRule::MultipartReference)
    );
}
