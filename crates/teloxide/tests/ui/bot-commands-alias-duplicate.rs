use teloxide::utils::command::BotCommands;

#[derive(BotCommands)]
enum Command {
    #[command(alias = "s")]
    Start,
    #[command(alias = "s")]
    Stop,
}

fn main() {}
