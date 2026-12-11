#![cfg(feature = "macros")]

use teloxide::utils::command::{BotCommands, ParseError};

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase", separator = "|", parse_with = "split")]
enum Command {
    Three(u8, u8, u8),
    One(i32),
    Text(String),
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
    for (input, expected) in [("/one", 1), ("/three", 3), ("/one ", 1)] {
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

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase", parse_with = "split")]
enum DefaultSeparatorCommand {
    One(i32),
}

#[test]
fn split_parser_whitespace_only_arguments_are_zero_arguments() {
    // With the default (space) split separator, trailing whitespace
    // after the command leaves a whitespace-only argument string,
    // which is still zero arguments (#537 review follow-up).
    for input in ["/one", "/one ", "/one  ", "/one   "] {
        let Err(ParseError::TooFewArguments { expected, found, .. }) =
            DefaultSeparatorCommand::parse(input, "")
        else {
            panic!("expected TooFewArguments for {input:?}");
        };
        assert_eq!((expected, found), (1, 0), "{input:?}");
    }
    assert_eq!(
        DefaultSeparatorCommand::parse("/one 5", "").unwrap(),
        DefaultSeparatorCommand::One(5)
    );
}
