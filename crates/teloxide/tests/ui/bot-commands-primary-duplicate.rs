use teloxide::utils::command::BotCommands;

#[derive(BotCommands)]
enum Command {
    #[command(rename = "start")]
    Start,
    #[command(rename = "start")]
    Restart,
}

fn main() {}
