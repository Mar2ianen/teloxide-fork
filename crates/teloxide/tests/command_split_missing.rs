#![cfg(feature = "macros")]

use teloxide::utils::command::{BotCommands, ParseError};

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase", separator = "|", parse_with = "split")]
enum Command {
    Three(u8, u8, u8),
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
