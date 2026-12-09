use teloxide::utils::command::BotCommands;

#[derive(BotCommands)]
enum Command {
    #[command(prefix = "!", rename = "start")]
    Start,
    #[command(prefix = "!", rename = "start")]
    Restart,
}

fn main() {}
