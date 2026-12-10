//! Downstream fixture for `BotCommands` expansion under a renamed
//! dependency (see Cargo.toml) plus a caller-local module named `teloxide`
//! that would shadow relative `teloxide::` paths in generated code.

mod teloxide {
    pub struct Shadow;
}

use tl::utils::command::BotCommands;

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "snake_case")]
enum Commands {
    /// Show help.
    ShowHelp,
    /// Echo words.
    Echo(String),
}

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase")]
#[command(parse_with = "split", separator = "|")]
enum DefaultCommands {
    Start(u8, String),
    Help,
}

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase")]
enum GenericCommands<T>
where
    T: std::str::FromStr,
    T::Err: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    #[doc = concat!("Build-time ", "doc.")]
    #[command(description = "Parse a value.")]
    Parse(T),
}

fn main() {
    assert_eq!(Commands::parse("/show_help", "").unwrap(), Commands::ShowHelp);
    assert_eq!(
        Commands::parse("/echo hello", "").unwrap(),
        Commands::Echo("hello".to_owned())
    );
    assert!(Commands::descriptions().to_string().contains("show_help"));
    let commands = Commands::bot_commands();
    assert_eq!(commands[0].command, "show_help");
    assert_eq!(commands[0].description, "Show help.");

    assert_eq!(
        DefaultCommands::Start(10, "hello".to_string()),
        DefaultCommands::parse("/start 10|hello", "").unwrap()
    );

    assert_eq!(
        GenericCommands::<i32>::parse("/parse -17", "").unwrap(),
        GenericCommands::Parse(-17)
    );
    assert_eq!(GenericCommands::<i32>::bot_commands()[0].description, "Parse a value.");

    let _ = teloxide::Shadow;
    println!("ok");
}
