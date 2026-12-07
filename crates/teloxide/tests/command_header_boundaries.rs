use teloxide::utils::command::{parse_command, parse_command_with_prefix};

#[test]
fn literal_prefix_is_consumed_before_tokenizing_arguments() {
    assert_eq!(
        parse_command_with_prefix("бот ", "бот help@MY_BOT one\u{2003}two", "my_bot"),
        Some(("help", vec!["one", "two"])),
    );
    assert_eq!(parse_command_with_prefix("🚀 ", "🚀 ", ""), None);
    assert_eq!(parse_command_with_prefix("🚀", "🚀 go", ""), None);
    assert_eq!(parse_command_with_prefix("", "  help one", ""), Some(("help", vec!["one"])));
}

#[test]
fn plain_helper_rejects_empty_headers_and_malformed_destinations() {
    for invalid in ["/", "/@my_bot", "/go@", "/go@my_bot@other"] {
        assert_eq!(parse_command(invalid, "my_bot"), None, "{invalid:?}");
    }
    assert_eq!(parse_command("/go@", ""), None);
    assert_eq!(parse_command("/go@my_bot@other", "my_bot@other"), None);
    assert_eq!(parse_command("/go@MY_BOT @argument", "my_bot"), Some(("go", vec!["@argument"])));
}

#[cfg(feature = "macros")]
#[test]
fn derived_parser_rejects_malformed_destinations_without_retokenizing_args() {
    use teloxide::utils::command::{BotCommands, ParseError};

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase", command_separator = "|")]
    enum Command {
        Go(String),
    }

    for (input, bot, bad_suffix) in [
        ("/go@|args", "", ""),
        ("/go@my_bot@other|args", "my_bot", "my_bot@other"),
        ("/go@my_bot@other|args", "my_bot@other", "my_bot@other"),
    ] {
        assert!(
            matches!(Command::parse(input, bot), Err(ParseError::WrongBotName(ref name)) if name == bad_suffix),
            "{input:?}"
        );
    }

    assert_eq!(
        Command::parse("/go@MY_BOT|two words|@argument", "my_bot").unwrap(),
        Command::Go("two words|@argument".to_owned()),
    );
}
