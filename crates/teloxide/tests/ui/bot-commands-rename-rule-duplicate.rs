use teloxide::utils::command::BotCommands;

#[derive(BotCommands)]
#[command(rename_rule = "snake_case")]
enum Command {
    FooBar,
    #[command(rename = "foo_bar")]
    FooBarAlias,
}

fn main() {}
