use teloxide_macros::BotCommands;

#[derive(BotCommands)]
enum Primary {
    #[command(rename = "start")]
    Start,
    #[command(rename = "start")] // diagnostic: command `/start` is defined more than once
    Restart,
}

#[derive(BotCommands)]
enum AliasAfterPrimary {
    #[command(rename = "open")]
    Open,
    #[command(rename = "close", alias = "open")] // diagnostic: alias `/open` conflicts with an existing command
    Close,
}

#[derive(BotCommands)]
enum PrimaryAfterAlias {
    #[command(rename = "enter", alias = "exit")]
    Enter,
    #[command(rename = "exit")] // diagnostic: command `/exit` conflicts with an existing alias
    Exit,
}

#[derive(BotCommands)]
enum HiddenAliases {
    #[command(rename = "first", alias = "jump", hide_aliases)]
    First,
    #[command(rename = "second", alias = "jump", hide)] // diagnostic: alias `/jump` is defined more than once
    Second,
}

#[derive(BotCommands)]
enum EffectivePrefix {
    #[command(rename = "prefixed")]
    Prefix,
    #[command(prefix = "", rename = "/prefixed")] // diagnostic: command `/prefixed` is defined more than once
    Literal,
}

#[derive(BotCommands)]
enum CustomPrefix {
    #[command(prefix = "!", rename = "start")]
    Start,
    #[command(prefix = "!", rename = "start")] // diagnostic: command `!start` is defined more than once
    Restart,
}

#[derive(BotCommands)]
#[command(rename_rule = "snake_case")]
enum Renamed {
    ToDo,
    #[command(rename = "to_do")] // diagnostic: command `/to_do` is defined more than once
    AlsoToDo,
}

#[derive(BotCommands)]
#[command(rename_rule = "snake_case")]
enum Inherited {
    HTTPServer,
    HttpServer, // diagnostic: command `/http_server` is defined more than once
}

fn main() {}
