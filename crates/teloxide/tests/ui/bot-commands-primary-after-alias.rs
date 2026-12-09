use teloxide::utils::command::BotCommands;

#[derive(BotCommands)]
enum Command {
    #[command(rename = "start", alias = "stop")]
    Start,
    #[command(rename = "stop")]
    Stop,
}

fn main() {}
