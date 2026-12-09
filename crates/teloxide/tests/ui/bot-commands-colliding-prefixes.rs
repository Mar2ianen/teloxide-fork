use teloxide::utils::command::BotCommands;

#[derive(BotCommands)]
enum Command {
    #[command(rename = "start")]
    Start,
    #[command(prefix = "", rename = "/start")]
    SlashStart,
}

fn main() {}
