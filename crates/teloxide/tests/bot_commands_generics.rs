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

#[test]
#[cfg(feature = "macros")]
#[allow(non_upper_case_globals)] // Intentionally reuse the old generated bindings.
fn const_parameter_renaming_does_not_change_the_derive() {
    fn custom(input: String) -> Result<(u8,), teloxide::utils::command::ParseError> {
        input
            .parse()
            .map(|value| (value,))
            .map_err(|error| teloxide::utils::command::ParseError::IncorrectFormat(Box::new(error)))
    }

    macro_rules! rename {
        ($($name:ident),+ $(,)?) => {$({
            #[derive(BotCommands, Debug, PartialEq)]
            #[command(rename_rule = "lowercase")]
            enum Commands<const $name: usize> {
                Fixed(ConstMarked<$name>),
                #[command(parse_with = "split")]
                Pair { left: ConstMarked<$name>, right: u8 },
                #[command(parse_with = custom)]
                Number(u8),
                Help,
            }

            assert_eq!(
                Commands::<2>::parse("/fixed@BOT 42", "bot").unwrap(),
                Commands::Fixed(ConstMarked("42".to_owned(), PhantomData))
            );
            assert_eq!(
                Commands::<2>::parse("/pair 42 7", "").unwrap(),
                Commands::Pair { left: ConstMarked("42".to_owned(), PhantomData), right: 7 }
            );
            assert_eq!(Commands::<2>::parse("/number 9", "").unwrap(), Commands::Number(9));
            assert_eq!(Commands::<2>::parse("/help", "").unwrap(), Commands::Help);
            assert!(Commands::<2>::parse("/pair 42 7 11", "").is_err());
        })+};
    }

    rename!(
        s,
        args,
        arguments,
        bot_name,
        words,
        header,
        command,
        username,
        c,
        res,
        splitted,
        d,
        ParseError,
        r#args,
        __teloxide_args,
        __teloxide_args_,
        __teloxide_result,
    );
}

#[test]
#[cfg(feature = "macros")]
fn caller_type_parameters_do_not_conflict_with_generated_paths() {
    macro_rules! rename {
        ($($name:ident),+ $(,)?) => {$({
            #[derive(BotCommands, Debug, PartialEq)]
            #[command(rename_rule = "lowercase")]
            enum Commands<$name>
            where
                $name: FromStr,
                <$name as FromStr>::Err: Into<Box<dyn std::error::Error + Send + Sync>>,
            {
                Echo($name),
            }
            assert_eq!(Commands::<u8>::parse("/echo 7", "").unwrap(), Commands::Echo(7));
            assert_eq!(Commands::<u8>::bot_commands()[0].command, "echo");
        })+};
    }

    rename!(ParseError, CommandDescriptions, CommandDescription, BotCommand, Cow, String);
}
