//! Semantic facts from the same parsed documentation; no second HTML pass.

use crate::Type;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldRule {
    RequiredUnlessEphemeralReply,
    MultipartReference,
    RequiredWhen(Condition),
    ArrayLengthWhen { len: usize, condition: Condition },
    StrictlyIncreasing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    MissingField(&'static str),
    MissingAll(&'static [&'static str]),
    PresentField(&'static str),
    BooleanField { name: &'static str, value: bool },
    DestinationIsDirectMessagesChat,
    HtmlInlineVideoResult,
    PaymentInTelegramStars,
}

pub fn field_rules(ty: &Type, description: &str) -> Vec<FieldRule> {
    let mut rules = Vec::new();
    if description
        .contains("required unless the message is sent as an ephemeral reply to a callback query")
    {
        rules.push(FieldRule::RequiredUnlessEphemeralReply);
    }
    if matches!(ty, Type::String { .. })
        && description.contains("attach://")
        && description.contains("multipart/form-data")
    {
        rules.push(FieldRule::MultipartReference);
    }
    // Match reviewed conditional clauses, not a generic "optional" hint.
    // These describe wire requirements; no Rust type or policy is chosen here.
    let clauses = description.to_ascii_lowercase();
    for field in [
        "ephemeral_message_id",
        "message_id",
        "inline_message_id",
        "user_id",
        "chat_id",
        "rich_message",
        "text",
    ] {
        if clauses.contains(&format!("required if {field} is not specified"))
            || clauses.contains(&format!("required if {field} isn't specified"))
        {
            rules.push(FieldRule::RequiredWhen(Condition::MissingField(field)));
        }
    }
    if clauses.contains("required if chat_id and message_id are not specified") {
        rules.push(FieldRule::RequiredWhen(Condition::MissingAll(&[
            "chat_id",
            "message_id",
        ])));
    }
    if clauses.contains("required if business_connection_id is specified") {
        rules.push(FieldRule::RequiredWhen(Condition::PresentField(
            "business_connection_id",
        )));
    }
    for (spelling, value) in [("true", true), ("false", false)] {
        if clauses.contains(&format!("required if ok is {spelling}")) {
            rules.push(FieldRule::RequiredWhen(Condition::BooleanField {
                name: "ok",
                value,
            }));
        }
    }
    if clauses.contains("required if the message") && clauses.contains("to a direct messages chat")
    {
        rules.push(FieldRule::RequiredWhen(
            Condition::DestinationIsDirectMessagesChat,
        ));
    }
    if ["html page", "html-page"].iter().any(|spelling| {
        clauses.contains(&format!(
            "required if inlinequeryresultvideo is used to send an {spelling} as a result"
        ))
    }) {
        rules.push(FieldRule::RequiredWhen(Condition::HtmlInlineVideoResult));
    }
    if clauses.contains("must contain exactly one item for payments in telegram stars") {
        rules.push(FieldRule::ArrayLengthWhen {
            len: 1,
            condition: Condition::PaymentInTelegramStars,
        });
    }
    if clauses.contains("must be specified in a strictly increasing order") {
        rules.push(FieldRule::StrictlyIncreasing);
    }
    rules
}

/// Only the exact anchored literal clauses currently reviewed. A default is not a literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Literal {
    Bool(bool),
    Integer(i64),
}

pub fn literal(object: &str, field: &crate::Field) -> Option<Literal> {
    match (
        object,
        field.name.as_str(),
        &field.kind,
        field.description.as_str(),
    ) {
        ("BotFullInfo", "is_bot", Type::Bool { .. }, "Always True") => Some(Literal::Bool(true)),
        (
            "InaccessibleMessage",
            "date",
            Type::Integer { .. },
            "Always 0. The field can be used to differentiate regular and inaccessible messages.",
        ) => Some(Literal::Integer(0)),
        _ => None,
    }
}
