#![cfg(feature = "macros")]

use telorite::utils::command::{BotCommands, ParseError};

#[derive(BotCommands, Debug, PartialEq)]
#[command(rename_rule = "lowercase")]
enum Command {
    #[command(alias = "h")]
    Help,
}

#[test]
fn alias_for_another_bot_is_rejected() {
    let error = Command::parse("/h@other_bot", "this_bot").unwrap_err();
    match error {
        ParseError::WrongBotName(name) => assert_eq!(name, "other_bot"),
        other => panic!("expected WrongBotName, got {other:?}"),
    }
}

#[test]
fn alias_for_this_bot_is_accepted() {
    assert_eq!(Command::parse("/h@this_bot", "this_bot").unwrap(), Command::Help);
}

#[test]
fn equal_names_under_distinct_prefixes_stay_routable_and_aliases_deduplicate() {
    use telorite::utils::command::BotCommands;
    #[derive(BotCommands, Debug, PartialEq)]
    enum Commands {
        #[command(rename = "same", aliases = ["same", "alias", "alias"], description = "first")]
        First,
        #[command(prefix = "!", rename = "same", description = "second")]
        Second,
    }
    assert_eq!(Commands::parse("/same", "").unwrap(), Commands::First);
    assert_eq!(Commands::parse("/alias", "").unwrap(), Commands::First);
    assert_eq!(Commands::parse("!same", "").unwrap(), Commands::Second);
    assert_eq!(Commands::descriptions().to_string().matches("/alias").count(), 1);
}
