use teloxide::utils::command::BotCommands;

#[derive(BotCommands)]
#[command(rename_rule = "snake_case")]
enum Command {
    HTTPServer,
    HttpServer,
}

fn main() {}
