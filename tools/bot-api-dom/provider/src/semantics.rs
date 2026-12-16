//! Semantic facts from the same parsed documentation; no second HTML pass.

use crate::Type;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldRule {
    RequiredUnlessEphemeralReply,
    MultipartReference,
    RequiredWhen(Condition),
    ArrayLengthWhen { len: usize, condition: Condition },
    StrictlyIncreasing,
    /// Closed interval for a Float wire value. The documented endpoints
    /// here are whole numbers; values between them need not be integral.
    FloatRange { min: i64, max: i64 },
    /// The client clamps the input; this is not a request-validation range.
    ClientClampRange { min: i64, max: i64 },
    IntegerEqualsWhen { value: i64, condition: Condition },
    SignedIntegerRange { min: i64, max: i64, negative_only_when: Condition },
    IntegerRangeWhen {
        min: i64,
        max: i64,
        condition: Condition,
    },
    /// Finite interval or sentinel in the ordinary case. If present, the
    /// ephemeral-only literal replaces the entire ordinary domain.
    IntegerRangeOrSpecial {
        min: i64,
        max: i64,
        special: i64,
        ephemeral_only: Option<i64>,
    },
    /// If this field is supplied, the named sibling must equal this value.
    RequiresStringFieldValue {
        name: &'static str,
        value: &'static str,
    },
    /// If this field is supplied, the total of this sibling collection may
    /// not exceed the documented limit in the enclosing currency.
    RequiresSiblingSumAtMost {
        name: &'static str,
        item_field: &'static str,
        max: i64,
    },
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
    HostedBotApi,
    StringField { name: &'static str, value: &'static str },
    IntegerFieldEquals { name: &'static str, value: i64 },
    IntegerFieldAtMost { name: &'static str, max: i64 },
    RefundTransaction,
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
    if matches!(ty, Type::Integer { .. }) {
        numeric_field_rules(&clauses, &mut rules);
        contextual_integer_rules(&clauses, &mut rules);
    }
    if matches!(ty, Type::Float) {
        if let Some((min, max)) = documented_float_range(&clauses) {
            rules.push(FieldRule::FloatRange { min, max });
        }
    }
    rules
}

fn documented_float_range(clauses: &str) -> Option<(i64, i64)> {
    let clause = clauses.strip_prefix("optional. ").unwrap_or(clauses);
    let known = [
        "the radius of uncertainty for the location, measured in meters; ",
        "the clockwise rotation angle of the rectangle, in degrees; ",
        "precise duration of the video in seconds; ",
    ];
    let range = known.iter().find_map(|prefix| clause.strip_prefix(prefix))?;
    let (min, max) = range.trim_end_matches('.').split_once('-')?;
    let (min, max) = (min.parse().ok()?, max.parse().ok()?);
    (min <= max).then_some((min, max))
}

fn numeric_field_rules(clauses: &str, rules: &mut Vec<FieldRule>) {
    fn range(text: &str, separator: &str) -> Option<(i64, i64)> {
        let (min, max) = text.split_once(separator)?;
        Some((min.parse().ok()?, max.parse().ok()?))
    }

    if let Some((min, max)) = clauses.strip_prefix(
        "the maximum allowed number of simultaneous https connections to the webhook for update delivery, ",
    )
    .and_then(|clause| clause.split_once('.'))
    .and_then(|(limits, _)| range(limits, "-"))
    {
        // Local Bot API documents a different limit. This stays conditional.
        rules.push(FieldRule::IntegerRangeWhen {
            min,
            max,
            condition: Condition::HostedBotApi,
        });
    }

    let live_domain = || {
        let (_, clause) = clauses.split_once("must be between ")?;
        let (limits, remainder) = clause.split_once(", or 0x")?;
        let (hex, _) = remainder.split_once(" for live locations that can be edited indefinitely")?;
        let (min, max) = range(limits, " and ")?;
        let special = i64::from_str_radix(hex, 16).ok()?;
        let ephemeral_only = clauses
            .split_once(". must be ")
            .and_then(|(_, clause)| clause.split_once(" for ephemeral messages."))
            .and_then(|(literal, _)| literal.parse().ok());
        Some(FieldRule::IntegerRangeOrSpecial { min, max, special, ephemeral_only })
    };
    if let Some(rule) = live_domain() {
        rules.push(rule);
    }

    let post_prices = || {
        let (_, clause) = clauses.split_once("price in telegram stars must be between ")?;
        let (xtr, clause) = clause.split_once(", and price in nanograms must be between ")?;
        let (ton, _) = clause.split_once('.')?;
        Some([("XTR", range(xtr, " and ")?), ("TON", range(ton, " and ")?)])
    };
    if let Some(prices) = post_prices() {
        for (value, (min, max)) in prices {
            rules.push(FieldRule::IntegerRangeWhen {
                min,
                max,
                condition: Condition::StringField { name: "currency", value },
            });
        }
    }

    if clauses.starts_with(
        "the number of seconds the subscription will be active for before the next payment.",
    ) && clauses
        .contains("the currency must be set to “xtr” (telegram stars) if the parameter is used.")
    {
        rules.push(FieldRule::RequiresStringFieldValue { name: "currency", value: "XTR" });
        // The frozen 10.5 snapshot says "no exceed"; the current HTML
        // corrects it to "not exceed" without changing the amount.
        let cap = ["subscription price must not exceed ", "subscription price must no exceed "]
            .iter()
            .find_map(|phrase| clauses.split_once(phrase))
            .and_then(|(_, clause)| clause.split_once(" telegram stars."))
            .and_then(|(literal, _)| literal.parse().ok());
        if let Some(max) = cap {
            rules.push(FieldRule::RequiresSiblingSumAtMost {
                name: "prices",
                item_field: "amount",
                max,
            });
        }

    }
}

fn contextual_integer_rules(clauses: &str, rules: &mut Vec<FieldRule>) {
    fn bounds(text: &str, sep: &str) -> Option<(i64, i64)> {
        let (min, max) = text.split_once(sep)?;
        let (min, max) = (min.parse().ok()?, max.parse().ok()?);
        (min <= max).then_some((min, max))
    }

    let dice = || {
        let clause = clauses.strip_prefix("value of the dice, ")?;
        let (normal, clause) = clause.split_once(" for “🎲”, “🎯” and “🎳” base emoji, ")?;
        let (sports, clause) = clause.split_once(" for “🏀” and “⚽” base emoji, ")?;
        let slot = clause.trim_end_matches('.').strip_suffix(" for “🎰” base emoji")?;
        Some([(["🎲", "🎯", "🎳"].as_slice(), bounds(normal, "-")?),
            (["🏀", "⚽"].as_slice(), bounds(sports, "-")?),
            (["🎰"].as_slice(), bounds(slot, "-")?)])
    };
    if let Some(domains) = dice() {
        for (emojis, (min, max)) in domains {
            for &value in emojis {
                rules.push(FieldRule::IntegerRangeWhen {
                    min,
                    max,
                    condition: Condition::StringField { name: "emoji", value },
                });
            }
        }
    }

    let nanostars = || {
        let (clause, guard) = clauses.split_once("; can be negative ")?;
        let condition = match guard.trim_end_matches('.') {
            "if and only if amount is non-positive" => Condition::IntegerFieldAtMost { name: "amount", max: 0 },
            "for refunds" => Condition::RefundTransaction,
            _ => return None,
        };
        let (subject, limits) = clause.split_once("; from ")?;
        if !subject.starts_with("optional. the number of 1/1000000000 shares of telegram stars") {
            return None;
        }
        let (min, max) = bounds(limits, " to ")?;
        Some(FieldRule::SignedIntegerRange { min, max, negative_only_when: condition })
    };
    if let Some(rule) = nanostars() {
        rules.push(rule);
    }

    if let Some((min, max)) = clauses
        .strip_prefix("optional. ").unwrap_or(clauses)
        .strip_prefix("height of the widget in logical pixels; omit if the height of the widget isn't fixed. the height is clamped by the app to the range ")
        .and_then(|range| bounds(range.trim_end_matches('.'), "-"))
    {
        rules.push(FieldRule::ClientClampRange { min, max });
    }

    if let Some(tiers) = clauses.strip_prefix("number of telegram stars to pay for the telegram premium subscription; must be ") {
        let pairs = tiers.trim_end_matches('.').split(", ").map(|part| {
            let part = part.strip_prefix("and ").unwrap_or(part);
            let (stars, months) = part.strip_suffix(" months")?.split_once(" for ")?;
            Some((stars.parse::<i64>().ok()?, months.parse::<i64>().ok()?))
        }).collect::<Option<Vec<_>>>();
        if let Some(pairs) = pairs {
            for (value, months) in pairs {
                rules.push(FieldRule::IntegerEqualsWhen {
                    value,
                    condition: Condition::IntegerFieldEquals { name: "month_count", value: months },
                });
            }
        }
    }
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
