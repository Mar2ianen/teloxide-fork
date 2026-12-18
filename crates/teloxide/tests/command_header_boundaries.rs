use telorite::utils::command::{parse_command, parse_command_with_prefix};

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
    use telorite::utils::command::{BotCommands, ParseError};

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

// Construct the input from independent grammar components, so expected
// outcomes do not depend on reimplementing the parser in the test.
#[test]
fn command_header_grammar_matrix() {
    let prefixes = ["", "/", "!", "бот ", "🚀", "🚀 ", "\u{2003}"];
    let names = ["go", "help_2", "помощь", "🚀"];
    let destinations = [
        ("", true),
        ("@my_bot", true),
        ("@MY_BOT", true),
        ("@", false),
        ("@other_bot", false),
        ("@my_bot@other", false),
        ("@@my_bot", false),
    ];
    // Unicode White_Space property, including non-ASCII separators.
    let whitespace = [
        '\t', '\n', '\u{000B}', '\u{000C}', '\r', ' ', '\u{0085}', '\u{00A0}', '\u{1680}',
        '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}',
        '\u{2007}', '\u{2008}', '\u{2009}', '\u{200A}', '\u{2028}', '\u{2029}', '\u{202F}',
        '\u{205F}', '\u{3000}',
    ];

    for prefix in prefixes {
        assert_eq!(parse_command_with_prefix(prefix, prefix, "my_bot"), None);
        for name in names {
            for (suffix, accepted) in destinations {
                let header = format!("{prefix}{name}{suffix}");
                assert_eq!(
                    parse_command_with_prefix(prefix, &header, "my_bot"),
                    accepted.then(|| (name, Vec::new())),
                    "{header:?}"
                );
                for separator in whitespace {
                    let text = format!("{header}{separator}one{separator}two");
                    assert_eq!(
                        parse_command_with_prefix(prefix, &text, "my_bot"),
                        accepted.then(|| (name, vec!["one", "two"])),
                        "{text:?}"
                    );
                }
            }
        }

        for separator in whitespace {
            let text = format!("{prefix}{separator}go");
            assert_eq!(
                parse_command_with_prefix(prefix, &text, "my_bot"),
                prefix.is_empty().then(|| ("go", Vec::new())),
                "{text:?}, prefix={prefix:?}"
            );
        }
    }
}

#[cfg(feature = "macros")]
#[test]
fn derived_command_header_preserves_arguments_across_destination_classes() {
    use telorite::utils::command::{BotCommands, ParseError};

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase", command_separator = "|")]
    enum Command {
        Go(String),
    }

    let destinations = [
        ("", None),
        ("@my_bot", None),
        ("@MY_BOT", None),
        ("@", Some("")),
        ("@other_bot", Some("other_bot")),
        ("@my_bot@other", Some("my_bot@other")),
        ("@@my_bot", Some("@my_bot")),
    ];

    for (suffix, rejected) in destinations {
        for args in ["", "one", "two words", "🚀", "@argument|tail", " a | b "] {
            let input = format!("/go{suffix}|{args}");
            let actual = Command::parse(&input, "my_bot");
            match rejected {
                None => assert_eq!(actual.unwrap(), Command::Go(args.to_owned()), "{input:?}"),
                Some(expected) => assert!(
                    matches!(actual, Err(ParseError::WrongBotName(ref name)) if name.as_str() == expected),
                    "{input:?}"
                ),
            }
        }
    }
}

#[test]
fn plain_header_preserves_literal_prefix_and_non_whitespace_scalars() {
    assert_eq!(
        parse_command_with_prefix("@ ", "@ go\u{200B} \u{2003}arg", ""),
        Some(("go\u{200B}", vec!["arg"])),
    );
    assert_eq!(parse_command_with_prefix("@ ", "! go", ""), None);
    assert_eq!(parse_command("/go@Qé\u{2003}arg", "qé"), Some(("go", vec!["arg"])));
    assert_eq!(parse_command("/go@QÉ", "qé"), None);
    assert_eq!(parse_command("/go@qé", "qe\u{0301}"), None);
}

#[cfg(feature = "macros")]
#[test]
fn derived_header_keeps_literal_separator_remainder_and_error_precedence() {
    use telorite::utils::command::{BotCommands, ParseError};

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(prefix = "бот ", rename_rule = "lowercase", command_separator = "::")]
    enum Command {
        #[command(alias = "advance")]
        Go(String),
    }

    assert_eq!(
        Command::parse("бот advance@Qé::: arg::tail ", "qé").unwrap(),
        Command::Go(": arg::tail ".to_owned()),
    );
    assert_eq!(Command::parse("бот go", "").unwrap(), Command::Go(String::new()));
    assert!(matches!(
        Command::parse("бот go@QÉ::arg", "qé"),
        Err(ParseError::WrongBotName(ref suffix)) if suffix == "QÉ"
    ));
    assert!(matches!(
        Command::parse("бот other@Qé::arg", "qé"),
        Err(ParseError::UnknownCommand(ref key)) if key == "бот other"
    ));
    assert!(matches!(
        Command::parse("бот other@Qé@discarded::arg", "qé"),
        Err(ParseError::WrongBotName(ref suffix)) if suffix == "Qé@discarded"
    ));

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase", command_separator = "@")]
    enum AtSeparator {
        Go(String),
    }

    // The configured separator wins before destination validation.
    assert_eq!(
        AtSeparator::parse("/go@other@tail", "").unwrap(),
        AtSeparator::Go("other@tail".to_owned()),
    );
}

#[cfg(feature = "macros")]
#[test]
fn overlapping_prefixes_accept_unique_literal_routes_and_preserve_arguments() {
    use telorite::utils::command::{BotCommands, ParseError};

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(prefix = "бот ", rename_rule = "lowercase")]
    enum Whitespace {
        #[command(alias = "advance")]
        Go(String),
        #[command(prefix = "🦀 ")]
        Halt,
    }

    assert_eq!(
        parse_command_with_prefix("бот ", "бот go аргумент", ""),
        Some(("go", vec!["аргумент"])),
    );
    for (input, rest) in [
        ("бот go", ""),
        ("бот go аргумент", "аргумент"),
        ("бот advance@MyBot  two words ", " two words "),
    ] {
        assert_eq!(Whitespace::parse(input, "mybot").unwrap(), Whitespace::Go(rest.to_owned()));
    }
    assert_eq!(Whitespace::parse("🦀 halt", "").unwrap(), Whitespace::Halt);
    for (input, suffix) in [
        ("бот go@ arg", ""),
        ("бот go@else arg", "else"),
        ("бот go@mybot@extra arg", "mybot@extra"),
    ] {
        assert!(matches!(
            Whitespace::parse(input, "mybot"),
            Err(ParseError::WrongBotName(name)) if name == suffix
        ));
    }
    assert!(matches!(
        Whitespace::parse("бот gone arg", ""),
        Err(ParseError::UnknownCommand(name)) if name == "бот"
    ));

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(prefix = "cmd::", rename_rule = "lowercase", command_separator = "::")]
    enum LiteralSeparator {
        Go(String),
        #[command(prefix = ":", rename = ":halt")]
        Halt(String),
    }

    for (input, expected) in [
        ("cmd::go::body::tail", LiteralSeparator::Go("body::tail".to_owned())),
        ("::halt@MYBOT::🦀", LiteralSeparator::Halt("🦀".to_owned())),
    ] {
        assert_eq!(LiteralSeparator::parse(input, "mybot").unwrap(), expected);
    }
}

#[cfg(feature = "macros")]
#[test]
fn overlap_neither_overrides_a_legacy_route_nor_breaks_ambiguity_by_order() {
    use telorite::utils::command::{BotCommands, ParseError};

    // Deliberately use the emitted policy item's name. The selector's
    // helper must not shadow caller-provided argument parsers.
    fn command_route_step(args: String) -> Result<(u16,), ParseError> {
        Err(ParseError::UnknownCommand(format!("custom argument: {args}")))
    }

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(prefix = "", rename_rule = "lowercase")]
    enum Legacy {
        #[command(alias = "g")]
        Go(u16),
        #[command(parse_with = command_route_step)]
        Custom(u16),
        #[command(prefix = "custom ", rename = "special")]
        CustomSpecial,
        #[command(prefix = "go ")]
        Special,
        #[command(prefix = "g ", rename = "special")]
        AliasSpecial,
        #[command(prefix = "new ")]
        Route(String),
        #[command(prefix = "new route ")]
        Longer,
    }

    assert_eq!(Legacy::parse("go 1", "").unwrap(), Legacy::Go(1));
    // A recognized legacy route keeps its argument error; a failed argument
    // parser is never an invitation to dispatch a different command.
    for input in ["go special", "g special"] {
        assert!(matches!(Legacy::parse(input, ""), Err(ParseError::IncorrectFormat(_))));
    }
    assert_eq!(Legacy::parse("g 2", "").unwrap(), Legacy::Go(2));
    // The overlap-enabled derive retains malformed legacy suffix errors for
    // both recognized and unknown keys, before selecting any argument parser.
    for (input, suffix) in [
        ("go@Else special", "Else"),
        ("g@ special", ""),
        ("unrecognized@mybot@tail more", "mybot@tail"),
    ] {
        assert!(matches!(
            Legacy::parse(input, "mybot"),
            Err(ParseError::WrongBotName(name)) if name == suffix
        ));
    }
    // An error from a custom parser can itself be UnknownCommand. The
    // legacy route was selected before that error, so there is no fallback.
    assert!(matches!(
        Legacy::parse("custom special", ""),
        Err(ParseError::UnknownCommand(name)) if name == "custom argument: special"
    ));
    assert_eq!(Legacy::parse("new route body", "").unwrap(), Legacy::Route("body".to_owned()),);
    assert!(matches!(
        Legacy::parse("new route longer", ""),
        Err(ParseError::UnknownCommand(name)) if name == "new"
    ));

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(prefix = "", rename_rule = "lowercase")]
    enum Reversed {
        #[command(prefix = "new route ")]
        Longer,
        #[command(prefix = "new ")]
        Route(String),
    }

    assert_eq!(Reversed::parse("new route body", "").unwrap(), Reversed::Route("body".to_owned()));
    assert!(matches!(
        Reversed::parse("new route longer", ""),
        Err(ParseError::UnknownCommand(name)) if name == "new"
    ));
}
