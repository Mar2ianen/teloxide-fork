#![cfg(feature = "macros")]

use telorite::utils::command::{BotCommands, ParseError};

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

type TextAlias = String;
type NumberAlias = u8;

#[derive(Debug, PartialEq)]
struct EmptyAware(String);

impl std::str::FromStr for EmptyAware {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(format!("[{s}]")))
    }
}

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase", separator = "|", parse_with = "split")]
enum Compatible {
    Text(String),
    Named {
        value: String,
    },
    Alias(TextAlias),
    Custom(EmptyAware),
    CustomPair(EmptyAware, String),
    NamedNumber {
        value: NumberAlias,
    },
    One(NumberAlias),
    Pair(String, String),
    NumberPair(u8, u8),
    #[command(separator = " ")]
    Space(String, String),
    #[command(separator = "")]
    EmptySeparator(String, String),
    #[command(parse_with = "default")]
    DefaultText(String),
}

#[test]
fn split_empty_success_keeps_the_parsed_value() {
    for (input, expected) in [
        ("/text", Compatible::Text(String::new())),
        ("/text ", Compatible::Text(String::new())),
        ("/text  ", Compatible::Text(" ".into())),
        ("/text \t", Compatible::Text("\t".into())),
        ("/named", Compatible::Named { value: String::new() }),
        ("/alias", Compatible::Alias(String::new())),
        ("/custom", Compatible::Custom(EmptyAware("[]".into()))),
        ("/custom x", Compatible::Custom(EmptyAware("[x]".into()))),
        ("/emptyseparator", Compatible::EmptySeparator(String::new(), String::new())),
        ("/defaulttext", Compatible::DefaultText(String::new())),
    ] {
        assert_eq!(Compatible::parse(input, "").unwrap(), expected, "{input:?}");
    }
}

#[test]
fn split_empty_failure_counts_zero_arguments() {
    for (input, arity) in [
        ("/one", 1),
        ("/one ", 1),
        ("/namednumber", 1),
        ("/pair", 2),
        ("/numberpair", 2),
        ("/custompair", 2),
        ("/space", 2),
    ] {
        let Err(ParseError::TooFewArguments { expected, found, message }) =
            Compatible::parse(input, "")
        else {
            panic!("expected TooFewArguments for {input:?}");
        };
        assert_eq!((expected, found), (arity, 0), "{input:?}");
        assert_eq!(message, "Expected but not found arg number 1");
    }
}

#[test]
fn split_explicit_empty_fields_are_still_tokens() {
    for (input, expected) in [
        ("/pair |", Compatible::Pair(String::new(), String::new())),
        ("/pair a|", Compatible::Pair("a".into(), String::new())),
        ("/pair |b", Compatible::Pair(String::new(), "b".into())),
        ("/custompair |", Compatible::CustomPair(EmptyAware("[]".into()), String::new())),
        ("/space  ", Compatible::Space(String::new(), String::new())),
    ] {
        assert_eq!(Compatible::parse(input, "").unwrap(), expected, "{input:?}");
    }
    for input in ["/one x", "/numberpair 1|", "/numberpair |1", "/numberpair |"] {
        assert!(matches!(Compatible::parse(input, ""), Err(ParseError::IncorrectFormat(_))));
    }
    assert!(matches!(
        Compatible::parse("/numberpair 1", ""),
        Err(ParseError::TooFewArguments { expected: 2, found: 1, .. })
    ));
}

#[test]
fn split_calls_user_from_str_once_even_when_the_argument_is_empty() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    #[derive(Debug, PartialEq)]
    struct Count(usize);

    impl std::str::FromStr for Count {
        type Err = std::convert::Infallible;

        fn from_str(_: &str) -> Result<Self, Self::Err> {
            Ok(Self(CALLS.fetch_add(1, Ordering::Relaxed) + 1))
        }
    }

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase", parse_with = "split")]
    enum Counting {
        Single(Count),
        Pair(Count, Count),
    }

    assert_eq!(Counting::parse("/single", "").unwrap(), Counting::Single(Count(1)));
    assert!(matches!(
        Counting::parse("/pair", ""),
        Err(ParseError::TooFewArguments { expected: 2, found: 0, .. })
    ));
    assert_eq!(CALLS.load(Ordering::Relaxed), 2);
}

/// Emit a deterministic trace using the public derive and parser. Run this
/// same test source on both revisions with --ignored --nocapture.
#[test]
#[ignore = "prints a corpus for cross-revision comparison"]
fn split_differential_trace() {
    let names = [
        "text",
        "named",
        "alias",
        "custom",
        "custompair",
        "namednumber",
        "one",
        "pair",
        "numberpair",
        "space",
        "emptyseparator",
        "defaulttext",
    ];
    let tokens = ["", "0", "7", "255", "256", "-1", "x", "🦀", " ", "\t", "\u{a0}"];
    let mut args = std::collections::BTreeSet::from(["".to_owned()]);
    for left in tokens {
        args.insert(left.to_owned());
        for right in tokens {
            for sep in ["|", " ", "::"] {
                args.insert(format!("{left}{sep}{right}"));
            }
        }
    }
    for name in names {
        for input in std::iter::once(format!("/{name}"))
            .chain(args.iter().map(|arg| format!("/{name} {arg}")))
        {
            println!("SPLIT_CASE\t{input:?}\t{:?}", Compatible::parse(&input, ""));
        }
    }
}

#[test]
fn split_whitespace_only_failed_parse_counts_zero_arguments() {
    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase", parse_with = "split")]
    enum Command {
        Number(u8),
        Text(String),
        Unit,
    }

    for input in ["/number", "/number  ", "/number \t"] {
        assert!(
            matches!(
                Command::parse(input, ""),
                Err(ParseError::TooFewArguments { expected: 1, found: 0, .. })
            ),
            "{input:?}"
        );
    }
    assert_eq!(Command::parse("/text", "").unwrap(), Command::Text(String::new()));
    assert_eq!(Command::parse("/unit   ", "").unwrap(), Command::Unit);
}
