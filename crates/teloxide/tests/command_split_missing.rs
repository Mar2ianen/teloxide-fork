#![cfg(feature = "macros")]

use teloxide::utils::command::{BotCommands, ParseError};

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase", separator = "|", parse_with = "split")]
enum Command {
    Three(u8, u8, u8),
    One(i32),
    Text(String),
    Pair(i32, i32),
    TextPair(String, String),
    Named {
        value: String,
    },
    #[command(parse_with = "default")]
    Raw(String),
}

#[test]
fn split_parser_preserves_missing_argument_diagnostics() {
    assert_eq!(Command::parse("/three 1|2|3", "").unwrap(), Command::Three(1, 2, 3));
    for (input, missing_after) in [("/three 1", 1), ("/three 1|2", 2)] {
        let Err(ParseError::TooFewArguments { expected, found, message }) =
            Command::parse(input, "")
        else {
            panic!("expected missing argument for {input}");
        };
        assert_eq!((expected, found), (3, missing_after));
        assert_eq!(message, format!("Expected but not found arg number {}", missing_after + 1));
    }
}

#[test]
fn split_parser_zero_arguments_reports_too_few_arguments() {
    // #537: zero arguments must be an arity error (found: 0), not an
    // IncorrectFormat from parsing the first field out of "" (the
    // single empty token produced by splitting an empty string).
    for (input, expected) in [("/one", 1), ("/three", 3), ("/one ", 1), ("/pair", 2), ("/pair ", 2)]
    {
        let Err(ParseError::TooFewArguments { expected: exp, found, message }) =
            Command::parse(input, "")
        else {
            panic!("expected TooFewArguments for {input}");
        };
        assert_eq!((exp, found), (expected, 0), "{input}");
        assert_eq!(message, "Expected but not found arg number 1");
    }
    // One-token cases keep their existing diagnostics.
    assert!(matches!(Command::parse("/one 5", ""), Ok(Command::One(5))));
}

#[test]
fn split_parser_zero_arguments_for_string_field_is_arity_error() {
    // Deliberate (#537): arity wins uniformly — a String field with
    // zero arguments is TooFewArguments, not Ok(Text("")).
    let Err(ParseError::TooFewArguments { expected, found, .. }) = Command::parse("/text", "")
    else {
        panic!("expected TooFewArguments for zero-argument String field");
    };
    assert_eq!((expected, found), (1, 0));
    assert_eq!(Command::parse("/text hello", "").unwrap(), Command::Text("hello".to_owned()));
}

#[test]
fn split_distinguishes_no_arguments_from_delimited_empty_fields() {
    assert_eq!(Command::parse("/text  ", "").unwrap(), Command::Text(" ".to_owned()));
    for (input, a, b) in [
        ("/textpair left|", "left", ""),
        ("/textpair |right", "", "right"),
        ("/textpair |", "", ""),
    ] {
        assert_eq!(
            Command::parse(input, "").unwrap(),
            Command::TextPair(a.to_owned(), b.to_owned()),
            "{input}"
        );
    }
    assert!(matches!(Command::parse("/pair 1|", ""), Err(ParseError::IncorrectFormat(_))));
    assert!(matches!(
        Command::parse("/pair 1", ""),
        Err(ParseError::TooFewArguments { expected: 2, found: 1, .. })
    ));
    assert!(matches!(
        Command::parse("/textpair", ""),
        Err(ParseError::TooFewArguments { expected: 2, found: 0, .. })
    ));
    assert!(matches!(
        Command::parse("/named", ""),
        Err(ParseError::TooFewArguments { expected: 1, found: 0, .. })
    ));
}

#[test]
fn default_parser_still_accepts_no_text() {
    assert_eq!(Command::parse("/raw", "").unwrap(), Command::Raw(String::new()));
}
