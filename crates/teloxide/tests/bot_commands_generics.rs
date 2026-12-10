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
