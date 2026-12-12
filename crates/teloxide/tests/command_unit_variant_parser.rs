#![cfg(feature = "macros")]

//! #533: a parser configured on a unit variant must be honored —
//! custom parsers run and propagate their error, `split` enforces
//! arity 0. The default (unconfigured) parser keeps the historical
//! lenient behavior for argument-less variants.

use std::sync::atomic::{AtomicUsize, Ordering};

use teloxide::utils::command::{BotCommands, ParseError};

static CALLS: AtomicUsize = AtomicUsize::new(0);

pub fn rejecting(_s: String) -> Result<(), ParseError> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    Err(ParseError::Custom("nope".into()))
}

pub fn accepting(_s: String) -> Result<(), ParseError> {
    CALLS.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase")]
enum C {
    #[command(parse_with = rejecting)]
    RejectingUnit,
    #[command(parse_with = accepting)]
    AcceptingUnit,
    #[command(parse_with = "split")]
    SplitUnit,
    PlainUnit,
}

#[test]
fn custom_parser_on_unit_variant_is_invoked_and_error_propagated() {
    let before = CALLS.load(Ordering::SeqCst);
    assert!(matches!(
        C::parse("/rejectingunit", ""),
        Err(ParseError::Custom(msg)) if msg.to_string() == "nope"
    ));
    assert_eq!(CALLS.load(Ordering::SeqCst), before + 1, "parser must actually run");

    assert_eq!(C::parse("/acceptingunit", "").unwrap(), C::AcceptingUnit);
    assert_eq!(C::parse("/acceptingunit anything at all", "").unwrap(), C::AcceptingUnit);
}

#[test]
fn split_parser_on_unit_variant_enforces_arity_zero() {
    assert_eq!(C::parse("/splitunit", "").unwrap(), C::SplitUnit);
    let Err(ParseError::TooManyArguments { expected, .. }) = C::parse("/splitunit a b", "") else {
        panic!("expected TooManyArguments for split unit with arguments");
    };
    assert_eq!(expected, 0);
}

#[test]
fn default_parser_on_unit_variant_stays_lenient() {
    // Deliberate: no parser configured means no argument validation,
    // exactly as before #533.
    assert_eq!(C::parse("/plainunit", "").unwrap(), C::PlainUnit);
    assert_eq!(C::parse("/plainunit anything", "").unwrap(), C::PlainUnit);
}

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase", parse_with = "split")]
enum GlobalSplit {
    Help,
    Pair(i32, i32),
}

#[test]
fn enum_level_split_parser_applies_to_unit_variants() {
    // The parser resolved from the enum-level attribute must reach
    // unit variants too (#533 review): arity 0 for `help`.
    assert_eq!(GlobalSplit::parse("/help", "").unwrap(), GlobalSplit::Help);
    let Err(ParseError::TooManyArguments { expected, .. }) =
        GlobalSplit::parse("/help anything", "")
    else {
        panic!("expected TooManyArguments for unit variant with arguments");
    };
    assert_eq!(expected, 0);
    assert_eq!(GlobalSplit::parse("/pair 1 2", "").unwrap(), GlobalSplit::Pair(1, 2));
}
