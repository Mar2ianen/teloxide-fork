use teloxide::utils::command::BotCommands;

#[derive(BotCommands)]
enum Command {
    #[command(rename = "start")]
    Start,
    #[command(rename = "stop", alias = "start")]
    Stop,
}

fn main() {}
