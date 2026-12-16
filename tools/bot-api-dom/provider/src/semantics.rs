//! Semantic facts from the same parsed documentation; no second HTML pass.

use crate::Type;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldRule {
    RequiredUnlessEphemeralReply,
    MultipartReference,
    RequiredWhen(Condition),
    ArrayLength { min: usize, max: usize },
    ArrayMaxLength { max: usize },
    /// Each immediate item is itself an array with this upper bound.
    /// This does not constrain the number of items in the outer array.
    ArrayItemsMaxLength { max: usize },
    ArrayMaxLengthWhen { max: usize, condition: Condition },
    ArrayItemsGreaterThan { value: i64 },
    ArrayItemsAtMostField { name: &'static str },
    ArrayLengthWhen { len: usize, condition: Condition },
    StrictlyIncreasing,
    /// Closed interval for a Float wire value. The documented endpoints
    /// here are whole numbers; values between them need not be integral.
    FloatRange { min: i64, max: i64 },
    /// The client clamps the input; this is not a request-validation range.
    ClientClampRange { min: i64, max: i64 },
    NonZero,
    NonNegative,
    PositiveUniqueIn { collection: &'static str },
    RequiresAbsentField { name: &'static str },
    FutureUnixTimestamp { min_seconds_ahead: i64, max_seconds_ahead: i64 },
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
    if matches!(ty, Type::Array(_)) {
        if let Some((min, max)) = documented_array_length(&clauses) {
            rules.push(FieldRule::ArrayLength { min, max });
        }
        array_maximum_rules(&clauses, &mut rules);
        if matches!(ty, Type::Array(items) if matches!(items.as_ref(), Type::Array(_))) {
            if let Some(max) = clauses
                .strip_prefix("requested profile pictures (in up to ")
                .and_then(|clause| clause.strip_suffix(" sizes each)"))
                .and_then(|value| value.parse().ok())
            {
                rules.push(FieldRule::ArrayItemsMaxLength { max });
            }
        }
    }
    if clauses.contains("must be specified in a strictly increasing order") {
        rules.push(FieldRule::StrictlyIncreasing);
    }
    if matches!(ty, Type::Integer { .. }) {
        numeric_field_rules(&clauses, &mut rules);
        contextual_integer_rules(&clauses, &mut rules);
        reviewed_integer_relations(&clauses, &mut rules);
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

fn reviewed_integer_relations(clauses: &str, rules: &mut Vec<FieldRule>) {
    if clauses.starts_with("unique identifier of the message draft; must be non-zero.") {
        rules.push(FieldRule::NonZero);
    }
    if clauses.trim_end_matches('.') == "new score, must be non-negative" {
        rules.push(FieldRule::NonNegative);
    }
    if clauses.starts_with("unique identifier of the task; must be positive and unique among all task identifiers currently present in the checklist") {
        rules.push(FieldRule::PositiveUniqueIn { collection: "checklist.tasks" });
    }
    if clauses.starts_with("amount of time in seconds the poll will be active after creation, ")
        && clauses.ends_with("can't be used together with close_date.")
    {
        rules.push(FieldRule::RequiresAbsentField { name: "close_date" });
    }
    let offsets = || {
        let (min, max) = if let Some(clause) = clauses.strip_prefix(
            "point in time (unix timestamp) when the poll will be automatically closed. must be at least ",
        ) {
            let (limits, _) = clause.split_once(" seconds in the future.")?;
            limits.split_once(" and no more than ")?
        } else {
            let clause = clauses.strip_prefix("optional. proposed send date of the post. if specified, then the date must be between ")?;
            let (min, clause) = clause.split_once(" second")?;
            let clause = clause.strip_prefix("s ").or_else(|| clause.strip_prefix(' '))?;
            let clause = clause.strip_prefix("and ")?;
            let (max, rest) = clause.split_once(" seconds (")?;
            if !rest.contains(") in the future.") {
                return None;
            }
            (min, max)
        };
        let (min_seconds_ahead, max_seconds_ahead) = (min.parse().ok()?, max.parse().ok()?);
        (0 <= min_seconds_ahead && min_seconds_ahead <= max_seconds_ahead)
            .then_some(FieldRule::FutureUnixTimestamp { min_seconds_ahead, max_seconds_ahead })
    };
    if let Some(rule) = offsets() {
        rules.push(rule);
        if clauses.ends_with("can't be used together with open_period.") {
            rules.push(FieldRule::RequiresAbsentField { name: "open_period" });
        }
    }
}

/// Extract the ranges only from reviewed list-shape clauses. No assumption
/// about element values or order is bundled with a cardinality rule.
fn documented_array_length(clauses: &str) -> Option<(usize, usize)> {
    if let Some(range) = clauses
        .strip_prefix("the emoji; ")
        .and_then(|clause| clause.strip_suffix(" regular or custom emoji"))
    {
        let (min, max) = range.split_once('-')?;
        let (min, max) = (min.parse().ok()?, max.parse().ok()?);
        return (min <= max).then_some((min, max));
    }
    let (tail, allowed): (&str, &[&str]) =
        if let Some(tail) = clauses.trim_start_matches("optional. ").strip_prefix("list of ") {
            (tail, &[
                "additional colors used in light themes; rgb format",
                "additional colors used in dark themes; rgb format",
                "tasks in the checklist",
                "emoji associated with the sticker",
                "search keywords for the sticker with total length",
                "search keywords for the sticker with a total length",
                "buttons to send",
            ])
        } else if let Some(tail) = clauses.strip_prefix(
            "a json-serialized array describing messages to be sent, must include ",
        ) {
            (tail, &["items"])
        } else {
            (clauses.strip_prefix("a json-serialized list of ")?, &[
                "identifiers of messages in the chat from_chat_id to forward.",
                "identifiers of messages in the chat from_chat_id to copy.",
                "identifiers of messages to delete.",
                "initial stickers to be added to the sticker set",
                "emoji associated with the sticker",
                "search keywords for the sticker with total length",
                "search keywords for the sticker with a total length",
                "answer options",
                "two-letter iso 3166-1 alpha-2 country codes indicating the countries",
            ])
        };
    let (range, suffix) = tail.split_once(' ')?;
    if !allowed.iter().any(|phrase| suffix.starts_with(phrase)) {
        return None;
    }
    let (min, max) = range.split_once('-')?;
    let (min, max) = (min.parse().ok()?, max.parse().ok()?);
    (min <= max).then_some((min, max))
}

fn array_maximum_rules(clauses: &str, rules: &mut Vec<FieldRule>) {
    fn limit(clause: &str, prefix: &str, suffix: &str) -> Option<usize> {
        let (number, after) = clause.strip_prefix(prefix)?.split_once(' ')?;
        (after == suffix || after.starts_with(&format!("{suffix}.")))
            .then(|| number.parse().ok())
            .flatten()
    }

    for (prefix, suffix) in [
        ("a json-serialized array describing the media to be sent; up to ", "items"),
        ("list of up to ", "winners of the giveaway"),
        ("a json-serialized list of bot commands to be set as the list of the bot's commands. at most ", "commands can be specified"),
        ("a json-serialized list of custom emoji identifiers. at most ", "custom emoji identifiers can be specified"),
    ] {
        if let Some(max) = limit(clauses, prefix, suffix) {
            rules.push(FieldRule::ArrayMaxLength { max });
        }
    }

    if let Some(max) = limit(
        clauses,
        "a json-serialized list of up to ",
        "identifiers of users who will have access to the bot in addition to its owner",
    ) {
        // An unrestricted bot ignores this list, so this is not a global cap.
        if clauses.ends_with("ignored if is_access_restricted is false.") {
            rules.push(FieldRule::ArrayMaxLengthWhen {
                max,
                condition: Condition::BooleanField { name: "is_access_restricted", value: true },
            });
        }
    }

    let tips = clauses.strip_prefix("optional. ").unwrap_or(clauses);
    if let Some(max) = ["tips", "tip"].iter().find_map(|plural| limit(
        tips,
        &format!("a json-serialized array of suggested amounts of {plural} in the smallest units of the currency (integer, not float/double). at most "),
        "suggested tip amounts can be specified",
    )) {
        rules.push(FieldRule::ArrayMaxLength { max });
        if clauses.contains("the suggested tip amounts must be positive,") {
            rules.push(FieldRule::ArrayItemsGreaterThan { value: 0 });
        }
        if ["increased", "increasing"].iter().any(|spelling| {
            clauses.contains(&format!("passed in a strictly {spelling} order"))
        }) {
            rules.push(FieldRule::StrictlyIncreasing);
        }
        if clauses.ends_with("must not exceed max_tip_amount.") {
            rules.push(FieldRule::ArrayItemsAtMostField { name: "max_tip_amount" });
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
