//! A narrow adapter for reviewed Bot API 10.5 decimal range clauses.
//! Numbers come from the parsed HTML, not a local table of values.
//! Units and surrounding prose are matched in full: these are scalar
//! bounds, not item counts, client clamps, or deployment limits.

use crate::Diagnostic;
use serde_json::{json, Value};

#[derive(Clone, Copy)]
enum Form {
    Dash,
    BetweenAnd,
    FromTo,
    MinutesProduct,
    FontSize,
}

type Shape = (&'static str, &'static str, Form);

fn method_shape(method: &str, arg: &str) -> Option<Shape> {
    let (prefix, suffix) = match (method, arg) {
        ("sendLocation", "heading") => {
            return Some((
                "For live locations, a direction in which the user is moving, in degrees. Must be \
                 between ",
                " if specified.",
                Form::BetweenAnd,
            ))
        }
        ("editMessageLiveLocation", "heading") => {
            return Some((
                "Direction in which the user is moving, in degrees. Must be between ",
                " if specified.",
                Form::BetweenAnd,
            ))
        }
        ("sendLocation", "proximity_alert_radius") => {
            return Some((
                "For live locations, a maximum distance for proximity alerts about approaching \
                 another chat member, in meters. Must be between ",
                " if specified.",
                Form::BetweenAnd,
            ))
        }
        ("editMessageLiveLocation", "proximity_alert_radius") => {
            return Some((
                "The maximum distance for proximity alerts about approaching another chat member, \
                 in meters. Must be between ",
                " if specified.",
                Form::BetweenAnd,
            ))
        }
        ("getBusinessAccountGifts" | "getUserGifts" | "getChatGifts", "limit") => {
            ("The maximum number of gifts to be returned; ", ". Defaults to 100.")
        }
        ("getUserPersonalChatMessages", "limit") => {
            ("The maximum number of messages to return; ", "")
        }
        ("createChatInviteLink" | "editChatInviteLink", "member_limit") => (
            "The maximum number of users that can be members of the chat simultaneously after \
             joining the chat via this invite link; ",
            "",
        ),
        ("sendPaidMedia", "star_count") => {
            ("The number of Telegram Stars that must be paid to buy access to the media; ", "")
        }
        ("transferBusinessAccountStars", "star_count") => {
            ("Number of Telegram Stars to transfer; ", "")
        }
        ("sendPoll", "open_period") => (
            "Amount of time in seconds the poll will be active after creation, ",
            ". Can't be used together with close_date.",
        ),
        ("editSharedWidgetData", "cache_time") => (
            "The maximum amount of time in seconds that the public data of the widget may be \
             cached client-side; ",
            ". If omitted, then the current value is kept, which is 30 by default.",
        ),
        _ => return None,
    };
    Some((prefix, suffix, Form::Dash))
}

fn object_shape(object: &str, field: &str) -> Option<Shape> {
    let (prefix, suffix) = match (object, field) {
        ("Location", "heading") => (
            "Optional. The direction in which user is moving, in degrees; ",
            ". For active live locations only.",
        ),
        ("InlineQueryResultLocation" | "InputLocationMessageContent", "heading") => {
            return Some((
                "Optional. For live locations, a direction in which the user is moving, in \
                 degrees. Must be between ",
                " if specified.",
                Form::BetweenAnd,
            ))
        }
        ("InlineQueryResultLocation" | "InputLocationMessageContent", "proximity_alert_radius") => {
            return Some((
                "Optional. For live locations, a maximum distance for proximity alerts about \
                 approaching another chat member, in meters. Must be between ",
                " if specified.",
                Form::BetweenAnd,
            ))
        }
        ("BackgroundFillGradient", "rotation_angle") => {
            ("Clockwise rotation angle of the background fill in degrees; ", "")
        }
        ("BackgroundTypeFill" | "BackgroundTypeWallpaper", "dark_theme_dimming") => {
            ("Dimming of the background in dark themes, as a percentage; ", "")
        }
        ("BackgroundTypePattern", "intensity") => {
            ("Intensity of the pattern when it is shown above the filled background; ", "")
        }
        ("KeyboardButtonRequestUsers", "max_quantity") => {
            ("Optional. The maximum number of users to be selected; ", ". Defaults to 1.")
        }
        ("ChatInviteLink", "member_limit") => (
            "Optional. The maximum number of users that can be members of the chat simultaneously \
             after joining the chat via this invite link; ",
            "",
        ),
        ("Birthdate", "day") => ("Day of the user's birth; ", ""),
        ("Birthdate", "month") => ("Month of the user's birth; ", ""),
        ("RichBlockSectionHeading" | "InputRichBlockSectionHeading", "size") => {
            return Some(("Relative size of the text font; ", "", Form::FontSize))
        }
        ("InputRichBlockMap", "zoom") => ("Optional. Map zoom level; ", ""),
        ("InputRichBlockMap", "width") => ("Optional. Map width; ", ""),
        ("InputRichBlockMap", "height") => ("Optional. Map height; ", ""),
        ("StarTransaction", "nanostar_amount") => {
            return Some((
                "Optional. The number of 1/1000000000 shares of Telegram Stars transferred by the \
                 transaction; from ",
                "",
                Form::FromTo,
            ))
        }
        ("BusinessOpeningHoursInterval", "opening_minute") => {
            return Some((
                "The minute's sequence number in a week, starting on Monday, marking the start of \
                 the time interval during which the business is open; ",
                "",
                Form::MinutesProduct,
            ))
        }
        ("BusinessOpeningHoursInterval", "closing_minute") => {
            return Some((
                "The minute's sequence number in a week, starting on Monday, marking the end of \
                 the time interval during which the business is open; ",
                "",
                Form::MinutesProduct,
            ))
        }
        _ => return None,
    };
    Some((prefix, suffix, Form::Dash))
}

fn unsigned_decimal(s: &str) -> Option<i64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn decimal_pair(s: &str, sep: &str) -> Option<(i64, i64)> {
    let (lo, hi) = s.split_once(sep)?;
    let (lo, hi) = (unsigned_decimal(lo)?, unsigned_decimal(hi)?);
    (lo <= hi).then_some((lo, hi))
}

impl Form {
    fn bounds(self, s: &str) -> Option<(i64, i64)> {
        match self {
            Self::Dash => decimal_pair(s, "-"),
            Self::BetweenAnd => decimal_pair(s, " and "),
            Self::FromTo => decimal_pair(s, " to "),
            Self::MinutesProduct => {
                let (lo, product) = s.split_once(" - ")?;
                let [a, b, c]: [&str; 3] =
                    product.split(" * ").collect::<Vec<_>>().try_into().ok()?;
                let lo = unsigned_decimal(lo)?;
                let hi = unsigned_decimal(a)?
                    .checked_mul(unsigned_decimal(b)?)?
                    .checked_mul(unsigned_decimal(c)?)?;
                (lo <= hi).then_some((lo, hi))
            }
            Self::FontSize => {
                let (range, prose) = s.split_once(", ")?;
                let (lo, hi) = decimal_pair(range, "-")?;
                (prose == format!("{lo} is the largest, {hi} is the smallest")).then_some((lo, hi))
            }
        }
    }
}

pub(crate) fn apply_object(
    object: &str,
    name: &str,
    description: &str,
    field: &mut Value,
) -> Result<(), Diagnostic> {
    apply_shape("objects", object, name, description, object_shape(object, name), field)
}

pub(crate) fn apply(
    method: &str,
    name: &str,
    description: &str,
    arg: &mut Value,
) -> Result<(), Diagnostic> {
    apply_shape("methods", method, name, description, method_shape(method, name), arg)
}

fn apply_shape(
    section: &str,
    owner: &str,
    name: &str,
    description: &str,
    shape: Option<Shape>,
    field: &mut Value,
) -> Result<(), Diagnostic> {
    let Some((prefix, suffix, form)) = shape else {
        return Ok(());
    };
    let err = |message| {
        Diagnostic::new(
            "E_REVIEWED_INTEGER_RANGE",
            format!("/{section}/{owner}/{name}/type"),
            message,
        )
    };
    let (min, max) = description
        .strip_prefix(prefix)
        .or_else(|| {
            if (section, owner, name) == ("objects", "Location", "heading") {
                description.strip_prefix(
                    "Optional. The direction in which the user is moving, in degrees; ",
                )
            } else {
                None
            }
        })
        .and_then(|s| s.strip_suffix(suffix))
        .and_then(|s| form.bounds(s))
        .ok_or_else(|| err("reviewed scalar range clause changed; re-audit the documentation"))?;
    let ty = &mut field["type"];
    if ty["kind"] != "integer" {
        return Err(err("reviewed scalar range no longer belongs to an integer"));
    }
    for (key, value) in [("min", min), ("max", max)] {
        let bound = json!(value);
        if !ty[key].is_null() && ty[key] != bound {
            return Err(err("provider bounds disagree with the reviewed scalar range"));
        }
        ty[key] = bound;
    }
    Ok(())
}
