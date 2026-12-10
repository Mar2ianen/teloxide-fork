// https://github.com/rust-lang/rust-clippy/issues/7422
#![allow(clippy::nonstandard_macro_braces)]

#[cfg(feature = "macros")]
use std::{marker::PhantomData, str::FromStr};

#[cfg(feature = "macros")]
use teloxide::utils::command::BotCommands;

#[cfg(feature = "macros")]
#[derive(Debug, PartialEq)]
struct ConstMarked<const N: usize>(String, PhantomData<[u8; N]>);

#[cfg(feature = "macros")]
impl<const N: usize> FromStr for ConstMarked<N> {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let _: u8 = s.parse()?;
        Ok(Self(s.to_owned(), PhantomData))
    }
}

#[cfg(feature = "macros")]
#[derive(Debug, PartialEq)]
struct LifetimeMarked<'a>(String, PhantomData<&'a ()>);

#[cfg(feature = "macros")]
impl<'a> FromStr for LifetimeMarked<'a> {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let _: u8 = s.parse()?;
        Ok(Self(s.to_owned(), PhantomData))
    }
}

#[test]
#[cfg(feature = "macros")]
fn generic_enum_preserves_type_param_and_where_clause() {
    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum Commands<T>
    where
        T: FromStr,
        <T as FromStr>::Err: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        /// Echo a parsed value.
        Echo(T),
        /// Show help.
        Help,
    }

    assert_eq!(Commands::<i32>::parse("/echo -50", "").unwrap(), Commands::Echo(-50));
    assert_eq!(Commands::<i32>::parse("/help", "").unwrap(), Commands::Help);
    assert_eq!(
        Commands::<String>::parse("/echo hello world", "").unwrap(),
        Commands::Echo("hello world".to_owned())
    );
    assert_eq!(Commands::<i32>::bot_commands(), Commands::<String>::bot_commands());
}

#[test]
#[cfg(feature = "macros")]
fn generic_enum_preserves_const_generic() {
    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum Commands<const N: usize> {
        /// A value tagged with the const size.
        Fixed(ConstMarked<N>),
        /// Show help.
        Help,
    }

    assert_eq!(
        Commands::<2>::parse("/fixed 42", "").unwrap(),
        Commands::Fixed(ConstMarked("42".to_owned(), PhantomData))
    );
    assert_eq!(Commands::<2>::parse("/help", "").unwrap(), Commands::Help);
}

#[test]
#[cfg(feature = "macros")]
fn generic_enum_preserves_lifetime() {
    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum Commands<'a> {
        /// A lifetime-marked value.
        Marked(LifetimeMarked<'a>),
        /// Show help.
        Help,
    }

    assert_eq!(
        Commands::parse("/marked 7", "").unwrap(),
        Commands::Marked(LifetimeMarked("7".to_owned(), PhantomData))
    );
    assert_eq!(Commands::parse("/help", "").unwrap(), Commands::Help);
}

#[cfg(feature = "macros")]
#[allow(non_upper_case_globals, reason = "const parameter name is the collision case under test")]
fn custom_marked_parse<const s: usize>(
    input: String,
) -> Result<(ConstMarked<s>,), teloxide::utils::command::ParseError> {
    use teloxide::utils::command::ParseError;
    let _value: u8 = input.parse::<u8>().map_err(|e| ParseError::IncorrectFormat(Box::new(e)))?;
    Ok((ConstMarked(input, PhantomData),))
}

#[test]
#[cfg(feature = "macros")]
#[allow(non_upper_case_globals, reason = "const parameter names are the collision case under test")]
fn const_params_named_like_generated_locals_do_not_collide() {
    // Each const parameter name below matches a local binding the macro
    // expansion generates (`s`/`bot_name` are parse() parameters, `args`,
    // `arguments`, `splitted`, `res`, `command`, `header`, `words` are
    // generated locals). Hygiene must keep them distinct.
    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedS<const s: usize> {
        Fixed(ConstMarked<s>),
        Help,
    }
    assert_eq!(
        NamedS::<2>::parse("/fixed 42", "").unwrap(),
        NamedS::Fixed(ConstMarked("42".to_owned(), PhantomData))
    );

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedArgs<const args: usize> {
        Fixed(ConstMarked<args>),
        Help,
    }
    assert_eq!(
        NamedArgs::<2>::parse("/fixed 42", "").unwrap(),
        NamedArgs::Fixed(ConstMarked("42".to_owned(), PhantomData))
    );

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedBotName<const bot_name: usize> {
        Fixed(ConstMarked<bot_name>),
        Help,
    }
    assert_eq!(
        NamedBotName::<2>::parse("/fixed 7", "").unwrap(),
        NamedBotName::Fixed(ConstMarked("7".to_owned(), PhantomData))
    );

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedCommand<const command: usize> {
        Fixed(ConstMarked<command>),
        Help,
    }
    assert_eq!(
        NamedCommand::<2>::parse("/fixed 7", "").unwrap(),
        NamedCommand::Fixed(ConstMarked("7".to_owned(), PhantomData))
    );
}

#[test]
#[cfg(feature = "macros")]
#[allow(non_upper_case_globals, reason = "const parameter names are the collision case under test")]
fn const_params_named_like_parser_locals_do_not_collide() {
    // `arguments` / `res` are locals in the generated argument parsers;
    // `splitted` is the split-parser iterator local.
    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedArguments<const arguments: usize> {
        Fixed(ConstMarked<arguments>),
        Help,
    }
    assert_eq!(
        NamedArguments::<2>::parse("/fixed 42", "").unwrap(),
        NamedArguments::Fixed(ConstMarked("42".to_owned(), PhantomData))
    );

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedRes {
        #[command(parse_with = "split")]
        Pair(ConstMarked<2>, u32),
        Help,
    }
    assert_eq!(
        NamedRes::parse("/pair 42 7", "").unwrap(),
        NamedRes::Pair(ConstMarked("42".to_owned(), PhantomData), 7)
    );

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedSplitted<const splitted: usize> {
        #[command(parse_with = "split")]
        Pair(ConstMarked<splitted>, u32),
        Help,
    }
    assert_eq!(
        NamedSplitted::<2>::parse("/pair 42 7", "").unwrap(),
        NamedSplitted::Pair(ConstMarked("42".to_owned(), PhantomData), 7)
    );

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedWords<const words: usize> {
        Fixed { value: ConstMarked<words> },
        Help,
    }
    assert_eq!(
        NamedWords::<2>::parse("/fixed 42", "").unwrap(),
        NamedWords::Fixed { value: ConstMarked("42".to_owned(), PhantomData) }
    );

    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedHeader<const header: usize> {
        #[command(parse_with = custom_marked_parse)]
        Fixed(ConstMarked<header>),
        Help,
    }
    assert_eq!(
        NamedHeader::<2>::parse("/fixed 42", "").unwrap(),
        NamedHeader::Fixed(ConstMarked("42".to_owned(), PhantomData))
    );
}

#[test]
#[cfg(feature = "macros")]
fn type_param_named_string_does_not_capture_generated_code() {
    // A caller type parameter named like a prelude type must not capture
    // the generated code's qualified `::std::string::String` references
    // or break its own field parsing.
    #[derive(BotCommands, Debug, PartialEq)]
    #[command(rename_rule = "lowercase")]
    enum NamedString<String>
    where
        String: FromStr,
        <String as FromStr>::Err: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        Echo(String),
        Help,
    }

    assert_eq!(NamedString::<i32>::parse("/echo -50", "").unwrap(), NamedString::Echo(-50));
    assert_eq!(
        NamedString::<std::string::String>::parse("/echo hello", "").unwrap(),
        NamedString::Echo("hello".to_owned())
    );
}
